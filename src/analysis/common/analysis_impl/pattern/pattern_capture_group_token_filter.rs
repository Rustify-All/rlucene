/*
 * Licensed to the Apache Software Foundation (ASF) under one or more
 * contributor license agreements.  See the NOTICE file distributed with
 * this work for additional information regarding copyright ownership.
 * The ASF licenses this file to You under the Apache License, Version 2.0
 * (the "License"); you may not use this file except in compliance with
 * the License.  You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
use crate::core::analysis::pattern::Pattern;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, State};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::ops::Range;

// Captures borrow the input. Retain only their ranges across increment_token calls.
struct Matcher {
  pattern: Pattern,
  from: usize,
  groups: Vec<Range<usize>>,
  // -1 needs find(), 0 is exhausted, and capture groups are numbered from 1.
  current_group: isize,
}

impl Matcher {
  fn new(pattern: Pattern) -> Self {
    let groups = vec![0..0; pattern.group_count()];
    Self {
      pattern,
      from: 0,
      groups,
      current_group: -1,
    }
  }

  fn reset(&mut self) {
    self.from = 0;
    self.current_group = -1;
  }

  fn find(&mut self, text: &str) -> Result<bool> {
    let Some((_, captures)) = self.pattern.captures(text, &mut self.from)? else {
      return Ok(false);
    };
    for (range, group) in self.groups.iter_mut().zip(captures.iter().skip(1)) {
      *range = group.map_or(0..0, |g| g.range());
    }
    Ok(true)
  }

  fn group_bounds(&self) -> (usize, usize) {
    let group = &self.groups[self.current_group as usize - 1];
    (group.start, group.end)
  }
}

/// Emits nonempty capturing groups at the original position. Each pattern can match repeatedly.
/// For example, `(...)` extracts `abc`, `def` and `ghi` from `abcdefghi`. Nested groups such as
/// `(https?://([a-zA-Z0-9._-]+))` can extract both `http://www.foo.com` and `www.foo.com` from
/// `http://www.foo.com/index`.
///
/// Use separate patterns for overlapping parts of a term, such as lowercase words and capitalized
/// words in a camel-case identifier. The filter compares the next available group from each
/// pattern and emits the one starting earliest.
pub struct PatternCaptureGroupTokenFilter<T> {
  base: TokenFilterBase<T>,
  state: Option<State>,
  matchers: Vec<Matcher>,
  spare: String,
  preserve_original: bool,
  current_matcher: Option<usize>,
}

impl<T: TokenStream> PatternCaptureGroupTokenFilter<T> {
  /// If `preserve_original` is true, emit the input first and skip captures covering the entire
  /// term. Otherwise the first capture replaces the term. Terms with no usable captures pass
  /// through either way.
  pub fn new<P: IntoIterator<Item = Pattern>>(
    mut input: T,
    preserve_original: bool,
    patterns: P,
  ) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::PositionIncrement]);
    Self {
      base: TokenFilterBase::new(input),
      state: None,
      matchers: patterns.into_iter().map(Matcher::new).collect(),
      spare: String::new(),
      preserve_original,
      current_matcher: None,
    }
  }

  fn next_capture(&mut self) -> Result<Option<usize>> {
    let mut min_offset = usize::MAX;
    self.current_matcher = None;
    let mut i = 0;
    while i < self.matchers.len() {
      let matcher = &mut self.matchers[i];
      if matcher.current_group == -1 {
        matcher.current_group = if matcher.find(&self.spare)? { 1 } else { 0 };
      }
      if matcher.current_group != 0 {
        let group_count = matcher.groups.len() as isize;
        while matcher.current_group <= group_count {
          let (start, end) = matcher.group_bounds();
          // An unmatched optional group also has an empty range.
          if start == end || self.preserve_original && start == 0 && self.spare.len() == end {
            matcher.current_group += 1;
            continue;
          }
          // Keep the earlier pattern on ties. Advance only the chosen matcher after emission.
          if start < min_offset {
            min_offset = start;
            self.current_matcher = Some(i);
          }
          break;
        }
        if matcher.current_group == group_count + 1 {
          matcher.current_group = -1;
          // Retry the same matcher for its next match.
          continue;
        }
      }
      i += 1;
    }
    Ok(self.current_matcher)
  }
}

impl<T: TokenStream> TokenStream for PatternCaptureGroupTokenFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if self.current_matcher.is_some()
      && let Some(index) = self.next_capture()?
    {
      debug_assert!(self.state.is_some());
      let att = self.base.input.get_attribute_source_mut();
      // Each additional capture inherits the original attributes but stays at the same position.
      att.clear_attributes()?;
      att.restore_state(self.state.as_ref())?;
      let matcher = &mut self.matchers[index];
      let (start, end) = matcher.group_bounds();

      att.set_position_increment(0)?;
      att.set_empty()?.append_str(Some(&self.spare[start..end]))?;
      matcher.current_group += 1;
      return Ok(true);
    }

    if !self.base.input.increment_token()? {
      return Ok(false);
    }

    let att = self.base.input.get_attribute_source();
    let (len, buffer) = att.char_term_buffer()?;
    self.spare.clear();
    self.spare.extend(&buffer[..len]);
    self.state = att.capture_state()?;

    for matcher in &mut self.matchers {
      matcher.reset();
    }

    if self.preserve_original {
      self.current_matcher = Some(0);
    } else if let Some(index) = self.next_capture()? {
      let matcher = &mut self.matchers[index];
      let (start, end) = matcher.group_bounds();
      let att = self.base.input.get_attribute_source_mut();

      // If we start at 0 we can simply set the length and save the copy.
      if start == 0 {
        // Regex offsets are bytes. Only ASCII has one byte per term character.
        let length = if self.spare.len() == len {
          end
        } else {
          self.spare[..end].chars().count()
        };
        att.set_length(length)?;
      } else {
        att.set_empty()?.append_str(Some(&self.spare[start..end]))?;
      }
      matcher.current_group += 1;
    }
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.state = None;
    self.current_matcher = None;
    Ok(())
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.input.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.input.get_attribute_source_mut()
  }
}

impl<T: TokenStream> TokenFilter for PatternCaptureGroupTokenFilter<T> {}
impl<T: TokenStream> Closeable for PatternCaptureGroupTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
