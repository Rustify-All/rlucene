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
use super::common_grams_filter::{CommonGramsFilter, GRAM_TYPE};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, State};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Selects the gram in preference to the unigram at each query position.
pub struct CommonGramsQueryFilter<T> {
  base: TokenFilterBase<CommonGramsFilter<T>>,
  previous: Option<State>,
  previous_was_gram: bool,
  exhausted: bool,
}
impl<T: TokenStream> CommonGramsQueryFilter<T> {
  pub fn new(mut input: CommonGramsFilter<T>) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::Type,
        AttributeKey::PositionIncrement,
        AttributeKey::PositionLength,
      ]);
    Self {
      base: TokenFilterBase::new(input),
      previous: None,
      previous_was_gram: false,
      exhausted: false,
    }
  }
}
impl<T: TokenStream> TokenStream for CommonGramsQueryFilter<T> {
  type Attrs = T::Attrs;
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.previous = None;
    self.previous_was_gram = false;
    self.exhausted = false;
    Ok(())
  }
  fn increment_token(&mut self) -> Result<bool> {
    while !self.exhausted && self.base.input.increment_token()? {
      let current = self.base.get_attribute_source().capture_state()?;
      if self.previous.is_some() && !self.is_gram_type()? {
        let att = self.base.get_attribute_source_mut();
        att.restore_state(self.previous.as_ref())?;
        self.previous = current;
        // The only property of the emitted type needed at end of stream.
        self.previous_was_gram = att.type_()? == GRAM_TYPE;
        if self.previous_was_gram {
          att.set_position_increment(1)?;
          att.set_position_length(1)?;
        }
        return Ok(true);
      }
      self.previous = current;
    }
    self.exhausted = true;
    // A final unigram is redundant if the last gram already included it.
    if self.previous.is_none() || self.previous_was_gram {
      return Ok(false);
    }
    self
      .base
      .get_attribute_source_mut()
      .restore_state(self.previous.as_ref())?;
    self.previous = None;
    if self.is_gram_type()? {
      let att = self.base.get_attribute_source_mut();
      att.set_position_increment(1)?;
      att.set_position_length(1)?;
    }
    Ok(true)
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
impl<T: TokenStream> TokenFilter for CommonGramsQueryFilter<T> {}
impl<T: TokenStream> Closeable for CommonGramsQueryFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
impl<T: TokenStream> CommonGramsQueryFilter<T> {
  pub fn is_gram_type(&self) -> Result<bool> {
    Ok(self.base.get_attribute_source().type_()? == GRAM_TYPE)
  }
}
