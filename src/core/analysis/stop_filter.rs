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
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::filtering_token_filter::{
  FilteringTokenFilter, FilteringTokenFilterBase,
};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;

/// Removes stop words from a token stream.
pub struct StopFilter {
  // StandardAnalyzer passes None for an empty stop set. Its predicate
  // can accept the token without a set lookup.
  stop_words: Option<Arc<CharArraySet>>,
}
impl StopFilter {
  /// Builds a case-sensitive stop set from an array or collection of strings.
  /// An analyzer can construct the set once and cache it for [`Self::new`].
  /// Equivalent to [`Self::make_stop_set_with_ignore_case`] with `false`.
  pub fn make_stop_set<I>(stop_words: I) -> Arc<CharArraySet>
  where
    I: IntoIterator,
    I::Item: AsRef<str>,
  {
    Self::make_stop_set_with_ignore_case(stop_words, false)
  }

  /// Returns a set containing the supplied stop words. When `ignore_case`
  /// is true, the set lowercases each word before storing it.
  pub fn make_stop_set_with_ignore_case<I>(stop_words: I, ignore_case: bool) -> Arc<CharArraySet>
  where
    I: IntoIterator,
    I::Item: AsRef<str>,
  {
    let mut stop_set = CharArraySet::new(ignore_case);
    stop_set.add_all(stop_words);
    Arc::new(stop_set)
  }

  /// Filters `input` by removing every word in the supplied `CharArraySet`.
  /// See [`Self::make_stop_set`] for constructing a reusable stop set.
  pub fn new<T, S>(input: T, stop_words: S) -> FilteringTokenFilter<T, StopFilter>
  where
    T: TokenStream,
    S: Into<Arc<CharArraySet>>,
  {
    Self::with_stop_words(input, Some(stop_words.into()))
  }

  pub(crate) fn with_empty_stop_words<T>(input: T) -> FilteringTokenFilter<T, StopFilter>
  where
    T: TokenStream,
  {
    Self::with_stop_words(input, None)
  }

  fn with_stop_words<T: TokenStream>(
    input: T,
    stop_words: Option<Arc<CharArraySet>>,
  ) -> FilteringTokenFilter<T, Self> {
    let mut filter = FilteringTokenFilter::new(input, Self { stop_words });
    filter
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    filter
  }
}

impl FilteringTokenFilterBase for StopFilter {
  /// Keeps the current input token if its term is absent from the stop set.
  fn accept<A: TokenStreamAttributes>(&self, att: &A) -> Result<bool> {
    let (length, buffer) = att.char_term_buffer()?;
    debug_assert!(length <= i32::MAX as usize);
    let token = &buffer[..length];
    Ok(
      self
        .stop_words
        .as_ref()
        .is_none_or(|stop_words| !stop_words.contains_key(token, 0, length)),
    )
  }
}
