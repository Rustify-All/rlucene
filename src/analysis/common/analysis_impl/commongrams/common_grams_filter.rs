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
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, State};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;
pub const GRAM_TYPE: &str = "gram";
const SEPARATOR: char = '_';

/// Adds a two-token gram at the first token's position when either of
/// two adjacent terms is a common word. Both original terms are retained.
pub struct CommonGramsFilter<T> {
  base: TokenFilterBase<T>,
  common_words: Option<Arc<CharArraySet>>,
  buffer: Vec<char>,
  last_start_offset: i32,
  last_was_common: bool,
  saved_state: Option<State>,
}
impl<T: TokenStream> CommonGramsFilter<T> {
  pub fn new<W: Into<Option<Arc<CharArraySet>>>>(mut input: T, common_words: W) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::CharTerm,
        AttributeKey::Offset,
        AttributeKey::Type,
        AttributeKey::PositionIncrement,
        AttributeKey::PositionLength,
      ]);
    Self {
      base: TokenFilterBase::new(input),
      common_words: common_words.into(),
      buffer: Vec::new(),
      last_start_offset: 0,
      last_was_common: false,
      saved_state: None,
    }
  }
}
impl<T: TokenStream> TokenStream for CommonGramsFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if self.saved_state.is_some() {
      self
        .base
        .get_attribute_source_mut()
        .restore_state(self.saved_state.as_ref())?;
      self.saved_state = None;
      // If the first term was uncommon, the second already matched when we built the gram.
      let is_common = !self.last_was_common || self.is_common()?;
      self.save_term_buffer(is_common)?;
      return Ok(true);
    } else if !self.base.input.increment_token()? {
      return Ok(false);
    }
    // Keep the short circuit and reuse the lookup when saving an ordinary term.
    let is_common = !self.last_was_common && self.is_common()?;
    if self.last_was_common || (is_common && !self.buffer.is_empty()) {
      self.saved_state = self.base.get_attribute_source().capture_state()?;
      self.gram_token()?;
      return Ok(true);
    }
    self.save_term_buffer(is_common)?;
    Ok(true)
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.last_was_common = false;
    self.saved_state = None;
    self.buffer.clear();
    Ok(())
  }
  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
}
impl<T: TokenStream> TokenFilter for CommonGramsFilter<T> {}
impl<T: TokenStream> Closeable for CommonGramsFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
impl<T: TokenStream> CommonGramsFilter<T> {
  fn is_common(&self) -> Result<bool> {
    let Some(words) = &self.common_words else {
      return Ok(false);
    };
    let (length, term) = self.base.get_attribute_source().char_term_buffer()?;
    Ok(words.contains_key(term, 0, length))
  }
  fn save_term_buffer(&mut self, is_common: bool) -> Result<()> {
    self.buffer.clear();
    let att = self.base.get_attribute_source();
    let (length, term) = att.char_term_buffer()?;
    self.buffer.extend_from_slice(&term[..length]);
    self.buffer.push(SEPARATOR);
    self.last_start_offset = att.start_offset()?;
    self.last_was_common = is_common;
    Ok(())
  }
  fn gram_token(&mut self) -> Result<()> {
    let att = self.base.get_attribute_source_mut();
    let (length, term) = att.char_term_buffer()?;
    self.buffer.extend_from_slice(&term[..length]);
    let end_offset = att.end_offset()?;
    att.clear_attributes()?;
    att.copy_buffer(&self.buffer, 0, self.buffer.len())?;
    att.set_position_increment(0)?;
    // The gram spans two positions in the indexing graph.
    att.set_position_length(2)?;
    att.set_offset(self.last_start_offset, end_offset)?;
    att.set_type(GRAM_TYPE)?;
    self.buffer.clear();
    Ok(())
  }
}
