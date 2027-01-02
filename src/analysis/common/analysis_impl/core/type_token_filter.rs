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
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashSet;
use std::sync::Arc;

/// Keeps or rejects tokens by their type attribute. Rejected tokens contribute their position
/// increments to the next accepted token or to the final position. A rejected synonym with a zero
/// increment leaves no gap.
pub struct TypeTokenFilter<T: TokenStream> {
  base: FilteringTokenFilter<T>,
  stop_types: Arc<HashSet<String>>,
  use_white_list: bool,
}

impl<T: TokenStream> TypeTokenFilter<T> {
  /// Filters the types in `stop_types` out of `input` by default. Set `use_white_list` to keep
  /// only those types instead.
  pub fn with_white_list<S: Into<Arc<HashSet<String>>>>(
    input: T,
    stop_types: S,
    use_white_list: bool,
  ) -> Self {
    let mut base = FilteringTokenFilter::new(input);
    base
      .input_mut()
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::Type]);
    Self {
      base,
      stop_types: stop_types.into(),
      use_white_list,
    }
  }

  /// Rejects all tokens whose type is listed in `stop_types`.
  pub fn new<S: Into<Arc<HashSet<String>>>>(input: T, stop_types: S) -> Self {
    Self::with_white_list(input, stop_types, false)
  }

  #[inline]
  fn accept(att: &T::Attrs, stop_types: &HashSet<String>, use_white_list: bool) -> Result<bool> {
    // Membership accepts a token in whitelist mode and rejects it in blocklist mode.
    Ok(use_white_list == stop_types.contains(att.type_()?))
  }
}

impl<T: TokenStream> TokenStream for TypeTokenFilter<T> {
  type Attrs = T::Attrs;

  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    self
      .base
      .increment_token(|att| Self::accept(att, &self.stop_types, self.use_white_list))
  }

  delegate_filtering_token_filter!(base);
}

impl<T: TokenStream> TokenFilter for TypeTokenFilter<T> {}

impl<T: TokenStream> Closeable for TypeTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
