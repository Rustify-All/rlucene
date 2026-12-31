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
use crate::core::analysis::reader::{Reader, ReaderEnum};
use crate::core::analysis::token_stream::{TokenStream, default_attribute};
use crate::core::analysis::tokenizer::{Tokenizer, TokenizerBase};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};

const DEFAULT_BUFFER_SIZE: i32 = 1024;
/// Default path separator.
pub const DEFAULT_DELIMITER: char = '/';
/// Include all path levels by default.
pub const DEFAULT_SKIP: i32 = 0;

// Slicing requires scalar indices, while Lucene offsets count UTF-16 units.
#[derive(Clone, Copy, Default)]
struct Position {
  index: usize,
  offset: i32,
}

/// Emits successively shorter suffixes, optionally skipping trailing levels. With a dot
/// separator, `www.site.co.uk` produces `www.site.co.uk`, `site.co.uk`, `co.uk` and `uk`.
pub struct ReversePathHierarchyTokenizer {
  base: TokenizerBase,
  delimiter: char,
  replacement: char,
  skip: usize,
  end_position: Position,
  final_offset: i32,
  skipped: usize,
  result_token: Vec<char>,
  delimiter_positions: Vec<Position>,
}

impl ReversePathHierarchyTokenizer {
  /// Tokenizes slash-separated paths.
  pub fn new() -> Result<Self> {
    Self::with_skip(DEFAULT_SKIP)
  }
  /// Skips the specified number of path levels.
  pub fn with_skip(skip: i32) -> Result<Self> {
    Self::with_buffer_size(
      DEFAULT_BUFFER_SIZE,
      DEFAULT_DELIMITER,
      DEFAULT_DELIMITER,
      skip,
    )
  }
  /// Sets the initial buffer size and the path separator.
  pub fn with_buffer_and_delimiter(buffer_size: i32, delimiter: char) -> Result<Self> {
    Self::with_buffer_size(buffer_size, delimiter, delimiter, DEFAULT_SKIP)
  }
  /// Replaces each delimiter in emitted terms.
  pub fn with_replacement(delimiter: char, replacement: char) -> Result<Self> {
    Self::with_options(delimiter, replacement, DEFAULT_SKIP)
  }
  /// Sets the initial capacity and normalizes separators.
  pub fn with_buffer_and_replacement(
    buffer_size: i32,
    delimiter: char,
    replacement: char,
  ) -> Result<Self> {
    Self::with_buffer_size(buffer_size, delimiter, replacement, DEFAULT_SKIP)
  }
  /// Skips trailing levels without changing the separator.
  pub fn with_delimiter_and_skip(delimiter: char, skip: i32) -> Result<Self> {
    Self::with_options(delimiter, delimiter, skip)
  }
  /// Sets the separator, its replacement and the number of levels to skip.
  pub fn with_options(delimiter: char, replacement: char, skip: i32) -> Result<Self> {
    Self::with_buffer_size(DEFAULT_BUFFER_SIZE, delimiter, replacement, skip)
  }
  /// Uses the supplied attributes with the default buffer size.
  pub fn with_att(att: Attributes, delimiter: char, replacement: char, skip: i32) -> Result<Self> {
    Self::with_att_and_buffer_size(att, DEFAULT_BUFFER_SIZE, delimiter, replacement, skip)
  }
  /// Sets the initial capacity without limiting the maximum path length.
  pub fn with_buffer_size(
    buffer_size: i32,
    delimiter: char,
    replacement: char,
    skip: i32,
  ) -> Result<Self> {
    Self::with_att_and_buffer_size(
      default_attribute()?,
      buffer_size,
      delimiter,
      replacement,
      skip,
    )
  }
  /// Uses the supplied attributes and initial buffer size.
  pub fn with_att_and_buffer_size(
    mut att: Attributes,
    buffer_size: i32,
    delimiter: char,
    replacement: char,
    skip: i32,
  ) -> Result<Self> {
    att.ensure_packed_token_attributes(&[
      AttributeKey::CharTerm,
      AttributeKey::Offset,
      AttributeKey::PositionIncrement,
    ]);
    if buffer_size < 0 {
      return Err(LuceneError::illegal_argument(
        "bufferSize cannot be negative",
      ));
    }
    if skip < 0 {
      return Err(LuceneError::illegal_argument("skip cannot be negative"));
    }
    let capacity = buffer_size as usize;
    att.resize_buffer(capacity)?;
    Ok(Self {
      base: TokenizerBase::new(att),
      delimiter,
      replacement,
      skip: skip as usize,
      end_position: Position::default(),
      final_offset: 0,
      skipped: 0,
      result_token: Vec::with_capacity(capacity),
      delimiter_positions: Vec::with_capacity(capacity / 10),
    })
  }
}

impl TokenStream for ReversePathHierarchyTokenizer {
  type Attrs = Attributes;
  fn increment_token(&mut self) -> Result<bool> {
    let input = &mut self.base.input;
    let att = &mut self.base.token_stream_base.att;
    att.clear_attributes()?;
    // Read the complete path once and remember the position immediately after each separator.
    if self.delimiter_positions.is_empty() {
      let mut offset = 0;
      self.delimiter_positions.push(Position::default());
      loop {
        let c = input.read()?;
        if c < 0 {
          break;
        }
        let c = char::from_u32(c as u32)
          .ok_or_else(|| LuceneError::illegal_state("Reader returned an invalid character"))?;
        offset += c.len_utf16() as i32;
        if c == self.delimiter {
          self.delimiter_positions.push(Position {
            index: self.result_token.len() + 1,
            offset,
          });
          self.result_token.push(self.replacement);
        } else {
          self.result_token.push(c);
        }
      }
      // Add the input end only if a trailing separator has not already recorded it.
      if self
        .delimiter_positions
        .last()
        .is_some_and(|p| p.offset < offset)
      {
        self.delimiter_positions.push(Position {
          index: self.result_token.len(),
          offset,
        });
      }
      // Select a common end for all suffixes. If too many levels are skipped, the bounds check
      // below emits no token and the end position is unused.
      if let Some(idx) = self.delimiter_positions.len().checked_sub(1 + self.skip) {
        self.end_position = self.delimiter_positions[idx];
      }
      // Keep the corrected end of the original input for end(), even when trailing levels are
      // skipped.
      self.final_offset = input.correct_offset(offset);
    }
    att.set_position_increment(1)?;
    if self.skipped + self.skip + 1 < self.delimiter_positions.len() {
      let start = self.delimiter_positions[self.skipped];
      att.copy_buffer(
        &self.result_token,
        start.index,
        self.end_position.index - start.index,
      )?;
      att.set_offset(
        input.correct_offset(start.offset),
        input.correct_offset(self.end_position.offset),
      )?;
      self.skipped += 1;
      return Ok(true);
    }
    Ok(false)
  }
  fn end(&mut self) -> Result<()> {
    self.base.end()?;
    let final_offset = self.final_offset;
    self
      .base
      .get_attribute_source_mut()
      .set_offset(final_offset, final_offset)
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.result_token.clear();
    self.final_offset = 0;
    self.end_position = Position::default();
    self.skipped = 0;
    self.delimiter_positions.clear();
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

impl Tokenizer for ReversePathHierarchyTokenizer {
  fn get_tokenizer_base_mut(&mut self) -> &mut TokenizerBase {
    &mut self.base
  }
  fn get_tokenizer_base(&self) -> &TokenizerBase {
    &self.base
  }
}
impl Closeable for ReversePathHierarchyTokenizer {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
