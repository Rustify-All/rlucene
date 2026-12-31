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

pub(super) fn check_limit(max_start_offset: i32) -> Result<()> {
  if max_start_offset < 0 {
    return Err(LuceneError::illegal_argument(
      "maxStartOffset must be >= zero",
    ));
  }
  Ok(())
}

/// Stops at the first token starting beyond the inclusive offset limit.
pub struct LimitTokenOffsetFilter<T> {
  base: TokenFilterBase<T>,
  max_start_offset: i32,
  consume_all_tokens: bool,
}
impl<T: TokenStream> LimitTokenOffsetFilter<T> {
  pub fn new(input: T, max_start_offset: i32) -> Result<Self> {
    Self::with_consume_all_tokens(input, max_start_offset, false)
  }

  /// If requested, drain the input after reaching the limit so that end offsets reflect the full text.
  pub fn with_consume_all_tokens(
    input: T,
    max_start_offset: i32,
    consume_all_tokens: bool,
  ) -> Result<Self> {
    check_limit(max_start_offset)?;
    Ok(Self::with_limit(
      input,
      max_start_offset,
      consume_all_tokens,
    ))
  }

  pub(super) fn with_limit(mut input: T, max_start_offset: i32, consume_all_tokens: bool) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::Offset]);
    Self {
      base: TokenFilterBase::new(input),
      max_start_offset,
      consume_all_tokens,
    }
  }
}
impl<T: TokenStream> TokenStream for LimitTokenOffsetFilter<T> {
  type Attrs = T::Attrs;
  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    if self.get_attribute_source().start_offset()? <= self.max_start_offset {
      return Ok(true);
    }
    if self.consume_all_tokens {
      while self.base.input.increment_token()? {}
    }
    Ok(false)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()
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
impl<T: TokenStream> TokenFilter for LimitTokenOffsetFilter<T> {}
impl<T: TokenStream> Closeable for LimitTokenOffsetFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
