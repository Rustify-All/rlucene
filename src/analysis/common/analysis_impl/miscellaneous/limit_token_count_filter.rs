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
use crate::core::analysis::token_stream::TokenStream;

use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};

pub(super) fn check_limit(max_token_count: i32) -> Result<()> {
  if max_token_count < 1 {
    return Err(LuceneError::illegal_argument(
      "maxTokenCount must be greater than zero",
    ));
  }
  Ok(())
}

/// Emits at most the requested number of tokens.
pub struct LimitTokenCountFilter<T> {
  base: TokenFilterBase<T>,
  max_token_count: i32,
  consume_all_tokens: bool,
  token_count: i32,
  exhausted: bool,
}
impl<T: TokenStream> LimitTokenCountFilter<T> {
  pub fn new(input: T, max_token_count: i32) -> Result<Self> {
    Self::with_consume_all_tokens(input, max_token_count, false)
  }

  /// If requested, drain the input after reaching the limit so that end offsets reflect the full text.
  pub fn with_consume_all_tokens(
    input: T,
    max_token_count: i32,
    consume_all_tokens: bool,
  ) -> Result<Self> {
    check_limit(max_token_count)?;
    Ok(Self::with_limit(input, max_token_count, consume_all_tokens))
  }

  pub(super) fn with_limit(input: T, max_token_count: i32, consume_all_tokens: bool) -> Self {
    Self {
      base: TokenFilterBase::new(input),
      max_token_count,
      consume_all_tokens,
      token_count: 0,
      exhausted: false,
    }
  }
}
impl<T: TokenStream> TokenStream for LimitTokenCountFilter<T> {
  type Attrs = T::Attrs;
  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    if self.exhausted {
      return Ok(false);
    }
    if self.token_count < self.max_token_count {
      if self.base.input.increment_token()? {
        self.token_count += 1;
        return Ok(true);
      }
      self.exhausted = true;
      return Ok(false);
    }
    while self.consume_all_tokens && self.base.input.increment_token()? {}
    Ok(false)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.token_count = 0;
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
impl<T: TokenStream> TokenFilter for LimitTokenCountFilter<T> {}
impl<T: TokenStream> Closeable for LimitTokenCountFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
