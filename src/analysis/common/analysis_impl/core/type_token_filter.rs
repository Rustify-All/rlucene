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
  FilteringTokenFilter, FilteringTokenFilterBase,
};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashSet;
use std::sync::Arc;

/// Keeps or rejects tokens according to their type, preserving position gaps.
pub struct TypeTokenFilter {
  stop_types: Arc<HashSet<String>>,
  use_white_list: bool,
}

impl TypeTokenFilter {
  /// Filters the types in `stop_types` out of `input` by default. Set `use_white_list` to keep
  /// only those types instead.
  pub fn with_white_list<T: TokenStream, S: Into<Arc<HashSet<String>>>>(
    input: T,
    stop_types: S,
    use_white_list: bool,
  ) -> FilteringTokenFilter<T, Self> {
    let mut filter = FilteringTokenFilter::new(
      input,
      Self {
        stop_types: stop_types.into(),
        use_white_list,
      },
    );
    filter
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::Type]);
    filter
  }

  /// Rejects all tokens whose type is listed in `stop_types`.
  pub fn new<T: TokenStream, S: Into<Arc<HashSet<String>>>>(
    input: T,
    stop_types: S,
  ) -> FilteringTokenFilter<T, Self> {
    Self::with_white_list(input, stop_types, false)
  }
}

impl FilteringTokenFilterBase for TypeTokenFilter {
  fn accept<A: TokenStreamAttributes>(&self, att: &A) -> Result<bool> {
    // Membership accepts a token in whitelist mode and rejects it in blocklist mode.
    Ok(self.use_white_list == self.stop_types.contains(att.type_()?))
  }
}
