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
use std::collections::HashSet;
/// Default size limit for the joined text, including separators.
pub const DEFAULT_MAX_OUTPUT_TOKEN_SIZE: i32 = 1024;
/// Default character between distinct terms.
pub const DEFAULT_SEPARATOR: char = ' ';
/// Produces a fingerprint by sorting the distinct terms in UTF-16 order and joining them with a
/// separator. Reordering or repeating input terms leaves the fingerprint unchanged, which makes
/// it useful for grouping similar records.
///
/// An empty stream or a fingerprint beyond the size limit produces no token. Otherwise the result
/// has type `fingerprint` and spans offset zero through the final input offset.
pub struct FingerprintFilter<T> {
  base: TokenFilterBase<T>,
  max_output_token_size: i32,
  final_state: Option<State>,
  separator: char,
  input_ended: bool,
}
impl<T: TokenStream> FingerprintFilter<T> {
  /// Joins the terms with spaces, with a default size limit of 1,024.
  pub fn new(input: T) -> Self {
    Self::with_options(input, DEFAULT_MAX_OUTPUT_TOKEN_SIZE, DEFAULT_SEPARATOR)
  }
  /// Sets the size budget and separator. The budget counts UTF-16 units in each distinct term
  /// plus one per separator.
  pub fn with_options(mut input: T, max_output_token_size: i32, separator: char) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::CharTerm,
        AttributeKey::Offset,
        AttributeKey::PositionIncrement,
        AttributeKey::PositionLength,
        AttributeKey::Type,
      ]);
    Self {
      base: TokenFilterBase::new(input),
      max_output_token_size,
      separator,
      final_state: None,
      input_ended: false,
    }
  }
  /// Consumes and ends the input before emitting at most one token.
  fn build_single_output_token(&mut self) -> Result<bool> {
    let mut unique_terms = HashSet::<Vec<char>>::with_capacity(8);
    let mut output_token_size = 0_i64;
    while self.base.input.increment_token()? {
      // Consume the entire stream even if the result is already too large.
      if output_token_size > i64::from(self.max_output_token_size) {
        continue;
      }
      let (length, term) = self.base.get_attribute_source().char_term_buffer()?;
      let term = &term[..length];
      if !unique_terms.contains(term) {
        // Charge for a separator only between distinct terms. Copy the text before the stream
        // reuses its buffer.
        if !unique_terms.is_empty() {
          output_token_size += 1;
        }
        unique_terms.insert(term.to_vec());
        output_token_size += term.iter().map(|c| c.len_utf16() as i64).sum::<i64>();
      }
    }
    // The final input offset includes trailing whitespace and any skipped tokens.
    self.base.input.end()?;
    self.input_ended = true;
    let att = self.base.get_attribute_source_mut();
    att.set_offset(0, att.end_offset()?)?;
    att.set_position_length(1)?;
    att.set_position_increment(1)?;
    att.set_type("fingerprint")?;
    att.set_empty()?;
    if unique_terms.is_empty() || output_token_size > i64::from(self.max_output_token_size) {
      return Ok(false);
    }
    // A single distinct term needs neither sorting nor a separator.
    if unique_terms.len() == 1
      && let Some(term) = unique_terms.iter().next()
    {
      att.copy_buffer(term, 0, term.len())?;
      return Ok(true);
    }
    // Java compares UTF-16 units. Supplementary scalars sort before U+E000..U+FFFF.
    let mut items: Vec<_> = unique_terms.into_iter().collect();
    let key = |&ch: &char| ((0xe000..=0xffff).contains(&(ch as u32)), ch);
    items.sort_unstable_by(|a, b| a.iter().map(key).cmp(b.iter().map(key)));
    let buffer = att.resize_buffer(output_token_size as usize)?;
    let mut length = 0;
    for term in items {
      if length > 0 {
        buffer[length] = self.separator;
        length += 1;
      }
      buffer[length..length + term.len()].copy_from_slice(&term);
      length += term.len();
    }
    att.set_length(length)?;
    Ok(true)
  }
}
impl<T: TokenStream> TokenStream for FingerprintFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if self.input_ended {
      return Ok(false);
    }
    let result = self.build_single_output_token()?;
    // Keep the final attributes for `end` even when an empty or oversized result emitted nothing.
    self.final_state = self.base.get_attribute_source().capture_state()?;
    Ok(result)
  }

  fn end(&mut self) -> Result<()> {
    // If collection was interrupted, the input may still need its end hook.
    if !self.input_ended {
      self.base.input.end()?;
      self.input_ended = true;
    }
    if let Some(state) = self.final_state.as_ref() {
      self
        .base
        .get_attribute_source_mut()
        .restore_state(Some(state))?;
    }
    Ok(())
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.input_ended = false;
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
impl<T: TokenStream> TokenFilter for FingerprintFilter<T> {}
impl<T: TokenStream> Closeable for FingerprintFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
