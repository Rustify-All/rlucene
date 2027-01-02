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
use super::LengthRange;
use crate::core::analysis::filtering_token_filter::{
  FilteringTokenFilter, delegate_filtering_token_filter,
};
use crate::core::analysis::token_filter::TokenFilter;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Keeps terms whose Unicode code point count falls within the inclusive bounds. A supplementary
/// character counts once. Combining marks count separately from their base character.
pub struct CodepointCountFilter<T: TokenStream> {
  base: FilteringTokenFilter<T>,
  range: LengthRange,
}

impl<T: TokenStream> CodepointCountFilter<T> {
  /// Creates a filter with inclusive bounds. A negative minimum or reversed range is invalid.
  pub fn new(input: T, min: i32, max: i32) -> Result<Self> {
    Ok(Self::with_range(input, LengthRange::new(min, max)?))
  }

  pub(super) fn with_range(input: T, range: LengthRange) -> Self {
    let mut base = FilteringTokenFilter::new(input);
    base
      .input_mut()
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self { base, range }
  }

  #[inline]
  fn accept(att: &T::Attrs, range: LengthRange) -> Result<bool> {
    let LengthRange { min, max } = range;
    // The term buffer already stores one Rust char per Unicode scalar.
    let len = att.length()?;
    Ok(len >= min && len <= max)
  }
}

impl<T: TokenStream> TokenStream for CodepointCountFilter<T> {
  type Attrs = T::Attrs;

  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    self
      .base
      .increment_token(|att| Self::accept(att, self.range))
  }

  delegate_filtering_token_filter!(base);
}

impl<T: TokenStream> TokenFilter for CodepointCountFilter<T> {}

impl<T: TokenStream> Closeable for CodepointCountFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
