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
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::State;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Rejoins words split by end-of-line hyphenation in extracted text. For example, adjacent tokens
/// `inter-` and `national` become `international`. Any trailing ASCII hyphen starts a join, even
/// if the source contained no line break.
///
/// Use at index time after a tokenizer that preserves trailing hyphens and before any filter that
/// splits words at punctuation.
pub struct HyphenatedWordsFilter<T> {
  base: TokenFilterBase<T>,
  hyphenated: Vec<char>,
  saved_state: Option<State>,
  exhausted: bool,
  last_end_offset: i32,
}
impl<T: TokenStream> HyphenatedWordsFilter<T> {
  /// Wraps the input and collects fragments in a reusable term buffer.
  pub fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::Offset]);
    Self {
      base: TokenFilterBase::new(input),
      hyphenated: Vec::new(),
      saved_state: None,
      exhausted: false,
      last_end_offset: 0,
    }
  }
  // Restore the first fragment's attributes and extend its offsets through the last fragment.
  fn unhyphenate(&mut self) -> Result<()> {
    let att = self.base.get_attribute_source_mut();
    att.restore_state(self.saved_state.as_ref())?;
    self.saved_state = None;
    att.copy_buffer(&self.hyphenated, 0, self.hyphenated.len())?;
    att.set_offset(att.start_offset()?, self.last_end_offset)?;
    self.hyphenated.clear();
    Ok(())
  }
}
impl<T: TokenStream> TokenStream for HyphenatedWordsFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    while !self.exhausted && self.base.input.increment_token()? {
      let att = self.base.get_attribute_source();
      let (length, term) = att.char_term_buffer()?;
      self.last_end_offset = att.end_offset()?;
      if length > 0 && term[length - 1] == '-' {
        // Capture the state of the first token only.
        if self.saved_state.is_none() {
          self.saved_state = att.capture_state()?;
        }
        self.hyphenated.extend_from_slice(&term[..length - 1]);
      } else if self.saved_state.is_none() {
        // No preceding fragment is waiting for this token.
        return Ok(true);
      } else {
        // A fragment without a trailing hyphen completes the word.
        self.hyphenated.extend_from_slice(&term[..length]);
        self.unhyphenate()?;
        return Ok(true);
      }
    }
    self.exhausted = true;
    if self.saved_state.is_some() {
      // The input ended before a closing fragment arrived. Restore just the last hyphen for
      // compatibility.
      self.hyphenated.push('-');
      self.unhyphenate()?;
      return Ok(true);
    }
    Ok(false)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.hyphenated.clear();
    self.saved_state = None;
    self.exhausted = false;
    self.last_end_offset = 0;
    Ok(())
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
impl<T: TokenStream> TokenFilter for HyphenatedWordsFilter<T> {}
impl<T: TokenStream> Closeable for HyphenatedWordsFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
