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
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, State};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use smallvec::SmallVec;
use std::borrow::Cow;
use std::collections::VecDeque;

pub const DEFAULT_FILLER_TOKEN: &str = "_";
pub const DEFAULT_MAX_SHINGLE_SIZE: i32 = 2;
pub const DEFAULT_MIN_SHINGLE_SIZE: i32 = 2;
pub const DEFAULT_TOKEN_TYPE: &str = "shingle";
pub const DEFAULT_TOKEN_SEPARATOR: &str = " ";

/// Combines adjacent tokens into shingles, optionally emitting the individual
/// tokens as well. Gaps are filled, but stacked tokens are not supported.
pub struct ShingleFilter<T: TokenStream> {
  pub(in super::super) base: TokenFilterBase<T>,
  input_window: VecDeque<InputWindowToken<T::Attrs>>,
  gram_size: CircularSequence,
  gram_builder: Vec<char>,
  token_type: Cow<'static, str>,
  token_separator: SmallVec<char, 1>,
  filler_token: SmallVec<char, 1>,
  output_unigrams: bool,
  output_unigrams_if_no_shingles: bool,
  max_shingle_size: i32,
  min_shingle_size: i32,
  num_filler_tokens_to_insert: i32,
  next_input_stream_token: Option<T::Attrs>,
  is_next_input_stream_token: bool,
  is_output_here: bool,
  no_shingle_output: bool,
  end_state: Option<State>,
  exhausted: bool,
}
impl<T: TokenStream> ShingleFilter<T> {
  pub fn new(input: T, min_shingle_size: i32, max_shingle_size: i32) -> Result<Self> {
    let mut filter = Self::with_defaults(input);
    filter.set_max_shingle_size(max_shingle_size)?;
    filter.set_min_shingle_size(min_shingle_size)?;
    Ok(filter)
  }
  pub fn with_max_shingle_size(input: T, max_shingle_size: i32) -> Result<Self> {
    Self::new(input, DEFAULT_MIN_SHINGLE_SIZE, max_shingle_size)
  }
  pub fn with_defaults(input: T) -> Self {
    Self::with_validated_sizes(input, DEFAULT_MIN_SHINGLE_SIZE, DEFAULT_MAX_SHINGLE_SIZE)
  }
  pub fn with_token_type<S: Into<String>>(input: T, token_type: S) -> Self {
    let mut filter = Self::with_defaults(input);
    filter.set_token_type(token_type);
    filter
  }
  pub(super) fn with_validated_sizes(
    mut input: T,
    min_shingle_size: i32,
    max_shingle_size: i32,
  ) -> Self {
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
      input_window: VecDeque::new(),
      gram_size: CircularSequence::new(true, min_shingle_size),
      gram_builder: Vec::new(),
      token_type: Cow::Borrowed(DEFAULT_TOKEN_TYPE),
      token_separator: DEFAULT_TOKEN_SEPARATOR.chars().collect(),
      filler_token: DEFAULT_FILLER_TOKEN.chars().collect(),
      output_unigrams: true,
      output_unigrams_if_no_shingles: false,
      max_shingle_size,
      min_shingle_size,
      num_filler_tokens_to_insert: 0,
      next_input_stream_token: None,
      is_next_input_stream_token: false,
      is_output_here: false,
      no_shingle_output: true,
      end_state: None,
      exhausted: false,
    }
  }
  pub fn set_token_type<S: Into<String>>(&mut self, token_type: S) {
    self.token_type = Cow::Owned(token_type.into());
  }
  pub fn set_output_unigrams(&mut self, output_unigrams: bool) {
    self.output_unigrams = output_unigrams;
    self.gram_size = CircularSequence::new(output_unigrams, self.min_shingle_size);
  }
  pub fn set_output_unigrams_if_no_shingles(&mut self, output_unigrams_if_no_shingles: bool) {
    self.output_unigrams_if_no_shingles = output_unigrams_if_no_shingles;
  }
  pub fn set_max_shingle_size(&mut self, max_shingle_size: i32) -> Result<()> {
    if max_shingle_size < 2 {
      return Err(LuceneError::illegal_argument(
        "Max shingle size must be >= 2",
      ));
    }
    self.max_shingle_size = max_shingle_size;
    Ok(())
  }
  pub fn set_min_shingle_size(&mut self, min_shingle_size: i32) -> Result<()> {
    if min_shingle_size < 2 {
      return Err(LuceneError::illegal_argument(
        "Min shingle size must be >= 2",
      ));
    }
    if min_shingle_size > self.max_shingle_size {
      return Err(LuceneError::illegal_argument(
        "Min shingle size must be <= max shingle size",
      ));
    }
    self.min_shingle_size = min_shingle_size;
    self.gram_size = CircularSequence::new(self.output_unigrams, min_shingle_size);
    Ok(())
  }
  pub fn set_token_separator(&mut self, token_separator: Option<&str>) {
    self.token_separator.clear();
    self
      .token_separator
      .extend(token_separator.unwrap_or_default().chars());
  }
  pub fn set_filler_token(&mut self, filler_token: Option<&str>) {
    self.filler_token.clear();
    self
      .filler_token
      .extend(filler_token.unwrap_or_default().chars());
  }
}
impl<T: TokenStream> TokenStream for ShingleFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    let mut token_available = false;
    let mut built_gram_size = 0;
    if self.gram_size.at_min_value()
      || self.input_window.len() < self.gram_size.get_value() as usize
    {
      self.shift_input_window()?;
      self.gram_builder.clear();
    } else {
      built_gram_size = self.gram_size.get_previous_value();
    }
    if self.input_window.len() >= self.gram_size.get_value() as usize {
      let mut is_all_filler = true;
      for (gram_num, next_token) in (1..).zip(&self.input_window) {
        if built_gram_size >= self.gram_size.get_value() {
          break;
        }
        if built_gram_size < gram_num {
          if built_gram_size > 0 {
            self.gram_builder.extend_from_slice(&self.token_separator);
          }
          let (len, term) = next_token.att_source.char_term_buffer()?;
          self.gram_builder.extend_from_slice(&term[..len]);
          built_gram_size += 1;
        }
        if is_all_filler && next_token.is_filler {
          if gram_num == self.gram_size.get_value() {
            self
              .gram_size
              .advance(self.min_shingle_size, self.max_shingle_size);
          }
        } else {
          is_all_filler = false;
        }
      }
      if !is_all_filler && built_gram_size == self.gram_size.get_value() {
        let att = self.base.get_attribute_source_mut();
        self.input_window[0].att_source.copy_attributes_to(att)?;
        att.set_position_increment(i32::from(!self.is_output_here))?;
        att.copy_buffer(&self.gram_builder, 0, self.gram_builder.len())?;
        if self.gram_size.get_value() > 1 {
          att.set_type(&self.token_type)?;
          self.no_shingle_output = false;
        }
        let next_token = &self.input_window[built_gram_size as usize - 1];
        att.set_offset(att.start_offset()?, next_token.att_source.end_offset()?)?;
        if self.output_unigrams {
          att.set_position_length(built_gram_size)?;
        } else {
          // Position length counts the positions created by smaller shingles.
          att.set_position_length((built_gram_size - self.min_shingle_size + 1).max(1))?;
        }
        self.is_output_here = true;
        self
          .gram_size
          .advance(self.min_shingle_size, self.max_shingle_size);
        token_available = true;
      }
    }
    Ok(token_available)
  }
  fn end(&mut self) -> Result<()> {
    if !self.exhausted {
      self.base.end()
    } else {
      self
        .base
        .get_attribute_source_mut()
        .restore_state(self.end_state.as_ref())
    }
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.gram_size.reset();
    self.input_window.clear();
    self.next_input_stream_token = None;
    self.is_next_input_stream_token = false;
    self.num_filler_tokens_to_insert = 0;
    self.is_output_here = false;
    self.no_shingle_output = true;
    self.exhausted = false;
    self.end_state = None;
    // Restore the minimum if the preceding input fell back to unigrams.
    if self.output_unigrams_if_no_shingles && !self.output_unigrams {
      self.gram_size.min_value = self.min_shingle_size;
    }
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

impl<T: TokenStream> ShingleFilter<T> {
  fn get_next_token(
    &mut self,
    target: Option<InputWindowToken<T::Attrs>>,
  ) -> Result<Option<InputWindowToken<T::Attrs>>> {
    if self.num_filler_tokens_to_insert > 0 {
      let next = self
        .next_input_stream_token
        .as_ref()
        .ok_or_else(|| LuceneError::illegal_state("missing filler source"))?;
      let mut new_target = InputWindowToken::new(next, target)?;
      // A filler token occupies no space.
      let start = new_target.att_source.start_offset()?;
      new_target.att_source.set_offset(start, start)?;
      new_target
        .att_source
        .copy_buffer(&self.filler_token, 0, self.filler_token.len())?;
      new_target.is_filler = true;
      self.num_filler_tokens_to_insert -= 1;
      Ok(Some(new_target))
    } else if self.is_next_input_stream_token {
      let next = self
        .next_input_stream_token
        .as_ref()
        .ok_or_else(|| LuceneError::illegal_state("missing input token"))?;
      let new_target = InputWindowToken::new(next, target)?;
      self.is_next_input_stream_token = false;
      Ok(Some(new_target))
    } else if !self.exhausted {
      if self.base.input.increment_token()? {
        let att = self.base.get_attribute_source();
        let mut new_target = InputWindowToken::new(att, target)?;
        let pos_inc = att.get_position_increment()?;
        if pos_inc > 1 {
          // Each output must contain at least one input token.
          self.num_filler_tokens_to_insert = (pos_inc - 1).min(self.max_shingle_size - 1);
          // Save the current token for the next input after the fillers.
          if let Some(next) = &mut self.next_input_stream_token {
            att.copy_attributes_to(next)?;
          } else {
            self.next_input_stream_token = Some(att.clone_attributes()?);
          }
          self.is_next_input_stream_token = true;
          let start = att.start_offset()?;
          new_target.att_source.set_offset(start, start)?;
          new_target
            .att_source
            .copy_buffer(&self.filler_token, 0, self.filler_token.len())?;
          new_target.is_filler = true;
          self.num_filler_tokens_to_insert -= 1;
        }
        Ok(Some(new_target))
      } else {
        self.exhausted = true;
        self.base.input.end()?;
        let att = self.base.get_attribute_source();
        self.end_state = att.capture_state()?;
        self.num_filler_tokens_to_insert =
          att.get_position_increment()?.min(self.max_shingle_size - 1);
        if self.num_filler_tokens_to_insert > 0 {
          // The real token after the last gap has already been emitted.
          // Reuse its attributes as the source of the trailing fillers.
          let next = if let Some(next) = &mut self.next_input_stream_token {
            next
          } else {
            self.next_input_stream_token.insert(att.clone_attributes()?)
          };
          next.clear_attributes()?;
          let end = att.end_offset()?;
          next.set_offset(end, end)?;
          // Recurse just once to read the first trailing filler.
          return self.get_next_token(target);
        }
        Ok(None)
      }
    } else {
      Ok(None)
    }
  }
  fn shift_input_window(&mut self) -> Result<()> {
    // Recycle the first token as the last slot in the window.
    let mut first_token = self.input_window.pop_front();
    while self.input_window.len() < self.max_shingle_size as usize {
      let Some(next_token) = self.get_next_token(first_token.take())? else {
        break;
      };
      self.input_window.push_back(next_token);
    }
    if self.output_unigrams_if_no_shingles
      && self.no_shingle_output
      && self.gram_size.min_value > 1
      && self.input_window.len() < self.min_shingle_size as usize
    {
      self.gram_size.min_value = 1;
    }
    self.gram_size.reset();
    self.is_output_here = false;
    Ok(())
  }
}
impl<T: TokenStream> TokenFilter for ShingleFilter<T> {}
impl<T: TokenStream> Closeable for ShingleFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

struct CircularSequence {
  value: i32,
  previous_value: i32,
  min_value: i32,
}
impl CircularSequence {
  fn new(output_unigrams: bool, min_shingle_size: i32) -> Self {
    let min_value = if output_unigrams { 1 } else { min_shingle_size };
    Self {
      value: min_value,
      previous_value: min_value,
      min_value,
    }
  }
  fn get_value(&self) -> i32 {
    self.value
  }
  fn advance(&mut self, min_shingle_size: i32, max_shingle_size: i32) {
    self.previous_value = self.value;
    if self.value == 1 {
      self.value = min_shingle_size;
    } else if self.value == max_shingle_size {
      self.reset();
    } else {
      self.value += 1;
    }
  }
  fn reset(&mut self) {
    self.value = self.min_value;
    self.previous_value = self.value;
  }
  fn at_min_value(&self) -> bool {
    self.value == self.min_value
  }
  fn get_previous_value(&self) -> i32 {
    self.previous_value
  }
}
struct InputWindowToken<A> {
  att_source: A,
  is_filler: bool,
}
impl<A: TokenStreamAttributes> InputWindowToken<A> {
  fn new(source: &A, target: Option<Self>) -> Result<Self> {
    if let Some(mut token) = target {
      source.copy_attributes_to(&mut token.att_source)?;
      token.is_filler = false;
      Ok(token)
    } else {
      Ok(Self {
        att_source: source.clone_attributes()?,
        is_filler: false,
      })
    }
  }
}
