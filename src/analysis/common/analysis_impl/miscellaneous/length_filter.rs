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
  FilteringTokenFilter, FilteringTokenFilterBase,
};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::error::lucene_error::Result;

/// Keeps tokens whose length in UTF-16 code units is within the inclusive range.
pub struct LengthFilter {
  range: LengthRange,
}

impl LengthFilter {
  pub fn new<T: TokenStream>(
    input: T,
    min: i32,
    max: i32,
  ) -> Result<FilteringTokenFilter<T, Self>> {
    Ok(Self::with_range(input, LengthRange::new(min, max)?))
  }
  pub(super) fn with_range<T: TokenStream>(
    input: T,
    range: LengthRange,
  ) -> FilteringTokenFilter<T, Self> {
    let mut filter = FilteringTokenFilter::new(input, Self { range });
    filter
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    filter
  }
}

impl FilteringTokenFilterBase for LengthFilter {
  #[inline]
  fn accept<A: TokenStreamAttributes>(&self, att: &A) -> Result<bool> {
    let LengthRange { min, max } = self.range;
    // Each scalar occupies one or two UTF-16 code units.
    let count = att.length()?;
    if count >= min && count <= max / 2 {
      return Ok(true);
    }
    if count > max || count < min.div_ceil(2) {
      return Ok(false);
    }
    let len: usize = att.buffer()?[..count].iter().map(|c| c.len_utf16()).sum();
    Ok(len >= min && len <= max)
  }
}
