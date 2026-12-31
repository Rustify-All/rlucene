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
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};

pub(super) fn check_limit(max_token_position: i32) -> Result<()> {
  if max_token_position < 1 {
    return Err(LuceneError::illegal_argument(
      "maxTokenPosition must be greater than zero",
    ));
  }
  Ok(())
}

/// Keeps every token at or before the maximum position, including stacked tokens.
pub struct LimitTokenPositionFilter<T> {
  base: TokenFilterBase<T>,
  max_token_position: i32,
  consume_all_tokens: bool,
  token_position: i32,
  exhausted: bool,
}
impl<T: TokenStream> LimitTokenPositionFilter<T> {
  pub fn new(input: T, max_token_position: i32) -> Result<Self> {
    Self::with_consume_all_tokens(input, max_token_position, false)
  }

  /// If requested, drain the input after reaching the limit so that end offsets reflect the full text.
  pub fn with_consume_all_tokens(
    input: T,
    max_token_position: i32,
    consume_all_tokens: bool,
  ) -> Result<Self> {
    check_limit(max_token_position)?;
    Ok(Self::with_limit(
      input,
      max_token_position,
      consume_all_tokens,
    ))
  }

  pub(super) fn with_limit(
    mut input: T,
    max_token_position: i32,
    consume_all_tokens: bool,
  ) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::PositionIncrement]);
    Self {
      base: TokenFilterBase::new(input),
      max_token_position,
      consume_all_tokens,
      token_position: 0,
      exhausted: false,
    }
  }
}
impl<T: TokenStream> TokenStream for LimitTokenPositionFilter<T> {
  type Attrs = T::Attrs;
  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    if self.exhausted {
      return Ok(false);
    }
    if self.base.input.increment_token()? {
      self.token_position = self
        .token_position
        .wrapping_add(self.get_attribute_source().get_position_increment()?);
      if self.token_position <= self.max_token_position {
        return Ok(true);
      }
      while self.consume_all_tokens && self.base.input.increment_token()? {}
    }
    self.exhausted = true;
    Ok(false)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.token_position = 0;
    self.exhausted = false;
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
impl<T: TokenStream> TokenFilter for LimitTokenPositionFilter<T> {}
impl<T: TokenStream> Closeable for LimitTokenPositionFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
