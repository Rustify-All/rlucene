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
use crate::core::analysis::filtering_token_filter::{
  FilteringTokenFilter, delegate_filtering_token_filter,
};
use crate::core::analysis::token_filter::TokenFilter;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Drops a token if every bit in the mask is present in its flags. Additional flags do not
/// prevent a match. A zero mask matches every token. Skipped position increments are preserved.
pub struct DropIfFlaggedFilter<T: TokenStream> {
  base: FilteringTokenFilter<T>,
  drop_flags: i32,
}

impl<T: TokenStream> DropIfFlaggedFilter<T> {
  /// Creates a filter with the given combination of flags.
  pub fn new(input: T, drop_flags: i32) -> Self {
    let mut base = FilteringTokenFilter::new(input);
    base
      .input_mut()
      .get_attribute_source_mut()
      .ensure_flags_attribute();
    Self { base, drop_flags }
  }

  #[inline]
  fn accept(att: &T::Attrs, drop_flags: i32) -> Result<bool> {
    Ok((att.get_flags()? & drop_flags) != drop_flags)
  }
}

impl<T: TokenStream> TokenStream for DropIfFlaggedFilter<T> {
  type Attrs = T::Attrs;

  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    self
      .base
      .increment_token(|att| Self::accept(att, self.drop_flags))
  }

  delegate_filtering_token_filter!(base);
}

impl<T: TokenStream> TokenFilter for DropIfFlaggedFilter<T> {}

impl<T: TokenStream> Closeable for DropIfFlaggedFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
