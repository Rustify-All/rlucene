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

/// Emits successively longer prefixes, optionally skipping initial levels. With the default slash
/// separator, `/something/something/else` produces `/something`, `/something/something` and
/// `/something/something/else`.
pub struct PathHierarchyTokenizer {
  base: TokenizerBase,
  delimiter: char,
  replacement: char,
  skip: usize,
  start_position: i32,
  skipped: usize,
  end_delimiter: bool,
  result_token: Vec<char>,
  chars_read: i32,
}

impl PathHierarchyTokenizer {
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
      start_position: 0,
      skipped: 0,
      end_delimiter: false,
      result_token: Vec::with_capacity(capacity),
      chars_read: 0,
    })
  }
}

impl TokenStream for PathHierarchyTokenizer {
  type Attrs = Attributes;
  fn increment_token(&mut self) -> Result<bool> {
    let input = &mut self.base.input;
    let att = &mut self.base.token_stream_base.att;
    att.clear_attributes()?;
    // Keep the accumulated prefix separate from the term that downstream filters can change.
    att.set_position_increment(1)?;
    let mut added = false;
    // The separator that ended the previous prefix becomes part of the next one.
    if self.end_delimiter {
      self.result_token.push(self.replacement);
      self.end_delimiter = false;
      added = true;
    }
    loop {
      let c = input.read()?;
      if c < 0 {
        if self.skipped <= self.skip {
          return Ok(false);
        }
        break;
      }
      let c = char::from_u32(c as u32)
        .ok_or_else(|| LuceneError::illegal_state("Reader returned an invalid character"))?;
      let units = c.len_utf16() as i32;
      self.chars_read += units;
      if !added {
        added = true;
        self.skipped += 1;
        if self.skipped > self.skip {
          self.result_token.push(if c == self.delimiter {
            self.replacement
          } else {
            c
          });
        } else {
          self.start_position += units;
        }
      } else if c == self.delimiter {
        if self.skipped > self.skip {
          self.end_delimiter = true;
          break;
        }
        self.skipped += 1;
        if self.skipped > self.skip {
          self.result_token.push(self.replacement);
        } else {
          self.start_position += units;
        }
      } else if self.skipped > self.skip {
        self.result_token.push(c);
      } else {
        self.start_position += units;
      }
    }
    // Exclude the deferred delimiter from this token’s end offset, using its original UTF-16
    // width.
    let end = if self.end_delimiter {
      self.chars_read - self.delimiter.len_utf16() as i32
    } else {
      self.chars_read
    };
    att.copy_buffer(&self.result_token, 0, self.result_token.len())?;
    att.set_offset(
      input.correct_offset(self.start_position),
      input.correct_offset(end),
    )?;
    Ok(added)
  }
  fn end(&mut self) -> Result<()> {
    self.base.end()?;
    // Set both final offsets to the corrected end of all input, including skipped levels.
    let final_offset = self.correct_offset(self.chars_read);
    self
      .base
      .get_attribute_source_mut()
      .set_offset(final_offset, final_offset)
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.result_token.clear();
    self.chars_read = 0;
    self.end_delimiter = false;
    self.skipped = 0;
    self.start_position = 0;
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

impl Tokenizer for PathHierarchyTokenizer {
  fn get_tokenizer_base_mut(&mut self) -> &mut TokenizerBase {
    &mut self.base
  }
  fn get_tokenizer_base(&self) -> &TokenizerBase {
    &self.base
  }
}
impl Closeable for PathHierarchyTokenizer {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
