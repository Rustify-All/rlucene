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
use crate::core::analysis::reader::{Reader, ReaderEnum};
use crate::core::analysis::token_stream::{TokenStream, default_attribute};
use crate::core::analysis::tokenizer::{Tokenizer, TokenizerBase};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Splits the input on matches for a negative group (normally `-1`), or emits a selected group
/// from each match. Neither mode produces empty tokens.
///
/// For the pattern `'([^']+)'` and input `aaa 'bbb' 'ccc'`, group 0 returns the complete matches
/// `'bbb'` and `'ccc'`. Group 1 returns `bbb` and `ccc` without the quotes.
pub struct PatternTokenizer {
  base: TokenizerBase,
  text: String,
  index: usize,
  group: i32,
  pattern: Pattern,
  from: usize,
  byte_offset: usize,
  utf16_offset: i32,
}

impl PatternTokenizer {
  /// Creates a tokenizer with default attributes. A positive group must exist in the pattern.
  pub fn new(pattern: Pattern, group: i32) -> Result<Self> {
    Self::with_att(default_attribute()?, pattern, group)
  }

  /// Uses the supplied attributes with the same group selection as `new`.
  pub fn with_att(mut att: Attributes, pattern: Pattern, group: i32) -> Result<Self> {
    att.ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::Offset]);
    if group >= 0 && group as usize > pattern.group_count() {
      return Err(LuceneError::illegal_argument(format!(
        "invalid group specified: pattern only has: {} capturing groups",
        pattern.group_count()
      )));
    }
    Ok(Self {
      base: TokenizerBase::new(att),
      text: String::new(),
      index: 0,
      group,
      pattern,
      from: 0,
      byte_offset: 0,
      utf16_offset: 0,
    })
  }

  // Match offsets are UTF-8 byte indices. Advance once over intervening text,
  // allowing captures in look-around expressions to overlap.
  fn offset(&mut self, index: usize) -> i32 {
    if index < self.byte_offset {
      self.utf16_offset -= self.text[index..self.byte_offset].encode_utf16().count() as i32;
    } else {
      self.utf16_offset += self.text[self.byte_offset..index].encode_utf16().count() as i32;
    }
    self.byte_offset = index;
    self.correct_offset(self.utf16_offset)
  }

  fn emit(&mut self, start: usize, end: usize) -> Result<()> {
    let left = self.offset(start);
    let right = self.offset(end);
    let att = self.base.get_attribute_source_mut();
    att.set_empty()?.append_str(Some(&self.text[start..end]))?;
    att.set_offset(left, right)
  }
}

impl TokenStream for PatternTokenizer {
  type Attrs = Attributes;
  fn increment_token(&mut self) -> Result<bool> {
    if self.index >= self.text.len() {
      return Ok(false);
    }
    self.base.get_attribute_source_mut().clear_attributes()?;
    if self.group >= 0 {
      // Skip absent optional groups and zero-width captures.
      while let Some((_, groups)) = self.pattern.captures(&self.text, &mut self.from)? {
        let Some(capture) = groups.get(self.group as usize) else {
          continue;
        };
        self.index = capture.start();
        let end = capture.end();
        if self.index == end {
          continue;
        }
        self.emit(self.index, end)?;
        return Ok(true);
      }
      // Mark the search exhausted so another call cannot restart it.
      self.index = usize::MAX;
      return Ok(false);
    }
    // In split mode, delimiters are consumed even when there is no intervening text.
    while let Some(found) = self.pattern.find(&self.text, &mut self.from)? {
      let end = found.end();
      if found.start() > self.index {
        self.emit(self.index, found.start())?;
        self.index = end;
        return Ok(true);
      }
      self.index = end;
    }
    if self.index == self.text.len() {
      self.index = usize::MAX;
      return Ok(false);
    }
    // Emit the final nonempty suffix after the last delimiter.
    self.emit(self.index, self.text.len())?;
    self.index = usize::MAX;
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()?;
    let offset = self.offset(self.text.len());
    self
      .base
      .get_attribute_source_mut()
      .set_offset(offset, offset)
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.fill_buffer()?;
    self.from = 0;
    self.index = 0;
    Ok(())
  }

  fn get_attribute_source(&self) -> &Attributes {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.get_attribute_source_mut()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
}

impl Tokenizer for PatternTokenizer {
  fn get_tokenizer_base_mut(&mut self) -> &mut TokenizerBase {
    &mut self.base
  }

  fn get_tokenizer_base(&self) -> &TokenizerBase {
    &self.base
  }
}

impl Closeable for PatternTokenizer {
  fn close(&mut self) -> Result<()> {
    let result = self.base.close();
    self.text = String::new();
    self.byte_offset = 0;
    self.utf16_offset = 0;
    result
  }
}

impl PatternTokenizer {
  // Read the complete input so the matcher can examine text across buffer boundaries.
  fn fill_buffer(&mut self) -> Result<()> {
    self.text.clear();
    // end() may run after a partial read fails. The cursor belongs to this text.
    self.byte_offset = 0;
    self.utf16_offset = 0;
    let mut buffer = ['\0'; 8192];
    loop {
      let len = self.base.input.read_buf(&mut buffer)?;
      if len <= 0 {
        break;
      }
      self.text.extend(&buffer[..len as usize]);
    }
    Ok(())
  }
}
