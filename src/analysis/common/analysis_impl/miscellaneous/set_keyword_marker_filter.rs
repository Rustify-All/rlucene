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
use super::keyword_marker_filter::KeywordMarkerFilter;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::filtering_token_filter::delegate_filtering_token_filter;
use crate::core::analysis::token_filter::TokenFilter;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;

/// Marks terms contained in the supplied set as keywords.
pub struct SetKeywordMarkerFilter<T> {
  base: KeywordMarkerFilter<T>,
  keyword_set: Arc<CharArraySet>,
}

impl<T: TokenStream> SetKeywordMarkerFilter<T> {
  /// Shares the supplied set for keyword lookup. A miss preserves a keyword flag set by an
  /// earlier filter.
  pub fn new<S: Into<Arc<CharArraySet>>>(input: T, keyword_set: S) -> Self {
    let mut base = KeywordMarkerFilter::new(input);
    base
      .input_mut()
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      base,
      keyword_set: keyword_set.into(),
    }
  }

  #[inline]
  fn is_keyword(att: &T::Attrs, keyword_set: &CharArraySet) -> Result<bool> {
    let (length, buffer) = att.char_term_buffer()?;
    Ok(keyword_set.contains_key(buffer, 0, length))
  }
}

impl<T: TokenStream> TokenStream for SetKeywordMarkerFilter<T> {
  type Attrs = T::Attrs;

  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    self
      .base
      .increment_token(|att| Self::is_keyword(att, &self.keyword_set))
  }

  delegate_filtering_token_filter!(base);
}

impl<T: TokenStream> TokenFilter for SetKeywordMarkerFilter<T> {}

impl<T: TokenStream> Closeable for SetKeywordMarkerFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
