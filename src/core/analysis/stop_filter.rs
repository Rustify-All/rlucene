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
use crate::core::analysis::dummy::dummy_token_stream::DummyTokenStream;
use crate::core::analysis::filtering_token_filter::{
  FilteringTokenFilter, delegate_filtering_token_filter,
};
use crate::core::analysis::token_filter::TokenFilter;
#[cfg(not(test))]
use crate::core::analysis::token_stream::ConcreteTokenStream;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::ops::Deref;
use std::sync::Arc;

/// Removes terms found in the stop set and preserves their position increments. The set controls
/// case sensitivity. Cached streams share the set and the packed indexing stream borrows it for
/// the duration of the visit.
pub struct StopFilter<T: TokenStream = DummyTokenStream, W = Arc<CharArraySet>> {
  pub(crate) base: FilteringTokenFilter<T>,
  // StandardAnalyzer uses None to avoid an empty set lookup.
  stop_words: Option<W>,
}

impl<T: TokenStream> StopFilter<T> {
  /// Filters out every word in the supplied set.
  pub fn new<S: Into<Arc<CharArraySet>>>(input: T, stop_words: S) -> Self {
    Self::with_stop_words(input, Some(stop_words.into()))
  }

  /// Keeps the same filter chain for analyzers without stop words and bypasses set lookups.
  pub(crate) fn with_empty_stop_words(input: T) -> Self {
    Self::with_stop_words(input, None)
  }

  /// Borrows the input and stop set separately so the packed stream can advance without cloning
  /// the set.
  #[cfg(not(test))]
  pub(crate) fn borrow_input(&mut self) -> (&mut T, Option<&CharArraySet>) {
    (self.base.input_mut(), self.stop_words.as_deref())
  }
}

impl<T: TokenStream, W: Deref<Target = CharArraySet>> StopFilter<T, W> {
  pub(crate) fn with_stop_words(input: T, stop_words: Option<W>) -> Self {
    let mut base = FilteringTokenFilter::new(input);
    base
      .input_mut()
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self { base, stop_words }
  }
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
}

impl<T: TokenStream, W> StopFilter<T, W> {
  /// Keeps the current input token if its term is absent from the stop set.
  #[inline]
  fn accept(att: &T::Attrs, stop_words: Option<&CharArraySet>) -> Result<bool> {
    let (length, buffer) = att.char_term_buffer()?;
    debug_assert!(length <= i32::MAX as usize);
    let token = &buffer[..length];
    Ok(stop_words.is_none_or(|words| !words.contains_key(token, 0, length)))
  }
}

impl<T: TokenStream, W: Deref<Target = CharArraySet>> TokenStream for StopFilter<T, W> {
  type Attrs = T::Attrs;

  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    let stop_words = self.stop_words.as_deref();
    self
      .base
      .increment_token(|att| Self::accept(att, stop_words))
  }

  delegate_filtering_token_filter!(base);
}

impl<T: TokenStream, W: Deref<Target = CharArraySet>> TokenFilter for StopFilter<T, W> {}

#[cfg(not(test))]
impl<T: ConcreteTokenStream, W: Deref<Target = CharArraySet>> ConcreteTokenStream
  for StopFilter<T, W>
{
}

impl<T: TokenStream, W> Closeable for StopFilter<T, W> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
