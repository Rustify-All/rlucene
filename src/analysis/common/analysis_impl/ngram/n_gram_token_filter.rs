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
use super::GramRange;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, State};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

pub const DEFAULT_PRESERVE_ORIGINAL: bool = false;

/// Emits overlapping grams ordered by start within the input token and then by increasing length.
/// With sizes 1 through 3, `abc` yields `a`, `ab`, `abc`, `b`, `bc` and `c`. They share the
/// token’s position, offsets, position length and other attributes.
///
/// For highlighting individual grams, use `NGramTokenizer` to obtain separate offsets and
/// customize its token-character predicate if needed.
pub struct NGramTokenFilter<T> {
  base: TokenFilterBase<T>,
  grams: GramRange,
  preserve_original: bool,
  cur_term_length: usize,
  cur_gram_size: usize,
  cur_pos: usize,
  cur_pos_incr: i32,
  // The captured attributes already own the original term.
  state: Option<State>,
}

impl<T: TokenStream> NGramTokenFilter<T> {
  /// Sizes count Unicode code points, including supplementary characters. Require `1 <= min_gram
  /// <= max_gram`. Set `preserve_original` to emit short tokens unchanged and append long
  /// originals after their grams. A token within the range already appears as its own longest
  /// gram. Wide ranges on long tokens can generate quadratically many terms.
  pub fn new(input: T, min_gram: i32, max_gram: i32, preserve_original: bool) -> Result<Self> {
    Ok(Self::with_range(
      input,
      GramRange::new(min_gram, max_gram)?,
      preserve_original,
    ))
  }

  /// Emits only grams of exactly the specified size.
  pub fn with_gram_size(input: T, gram_size: i32) -> Result<Self> {
    Self::new(input, gram_size, gram_size, DEFAULT_PRESERVE_ORIGINAL)
  }

  pub(super) fn with_range(mut input: T, grams: GramRange, preserve_original: bool) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::PositionIncrement]);
    Self {
      base: TokenFilterBase::new(input),
      grams,
      preserve_original,
      cur_term_length: 0,
      cur_gram_size: 0,
      cur_pos: 0,
      cur_pos_incr: 0,
      state: None,
    }
  }
}

impl<T: TokenStream> TokenStream for NGramTokenFilter<T> {
  type Attrs = T::Attrs;

  fn increment_token(&mut self) -> Result<bool> {
    loop {
      if self.state.is_none() {
        if !self.base.input.increment_token()? {
          return Ok(false);
        }
        let att = self.base.get_attribute_source_mut();
        self.state = att.capture_state()?;
        // Each char in the term buffer is one code point, including supplementary characters.
        self.cur_term_length = att.length()?;
        self.cur_pos_incr = self
          .cur_pos_incr
          .wrapping_add(att.get_position_increment()?);
        self.cur_pos = 0;
        if self.preserve_original && self.cur_term_length < self.grams.min {
          // Keep a token shorter than minGram.
          att.set_position_increment(self.cur_pos_incr)?;
          self.cur_pos_incr = 0;
          self.state = None;
          return Ok(true);
        }
        self.cur_gram_size = self.grams.min;
      }

      // Advance the starting position when the next size exceeds either the configured maximum or
      // the remaining suffix.
      if self.cur_gram_size > self.grams.max
        || self.cur_pos + self.cur_gram_size > self.cur_term_length
      {
        self.cur_pos += 1;
        self.cur_gram_size = self.grams.min;
      }
      if self.cur_pos + self.cur_gram_size <= self.cur_term_length {
        let att = self.base.get_attribute_source_mut();
        // Recover the input attributes for every slice. Only the first gram consumes the
        // accumulated position increment.
        att.restore_state(self.state.as_ref())?;
        let start = self.cur_pos;
        let end = start + self.cur_gram_size;
        // Move the selected characters to the front of the term buffer when the gram starts
        // inside the original term.
        if start != 0 {
          att.buffer_mut()?.copy_within(start..end, 0);
        }
        att.set_length(self.cur_gram_size)?;
        att.set_position_increment(self.cur_pos_incr)?;
        self.cur_pos_incr = 0;
        self.cur_gram_size += 1;
        return Ok(true);
      } else if self.preserve_original && self.cur_term_length > self.grams.max {
        // Keep a token longer than maxGram after emitting all its grams.
        let att = self.base.get_attribute_source_mut();
        att.restore_state(self.state.as_ref())?;
        att.set_position_increment(0)?;
        self.state = None;
        return Ok(true);
      }

      // Done with this input token, get the next token on the next iteration.
      self.state = None;
    }
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.state = None;
    self.cur_pos_incr = 0;
    Ok(())
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()?;
    self
      .base
      .get_attribute_source_mut()
      .set_position_increment(self.cur_pos_incr)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
}

impl<T: TokenStream> TokenFilter for NGramTokenFilter<T> {}
impl<T: TokenStream> Closeable for NGramTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
