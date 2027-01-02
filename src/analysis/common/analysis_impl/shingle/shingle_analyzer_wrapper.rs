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
use super::shingle_filter::{
  DEFAULT_FILLER_TOKEN, DEFAULT_MAX_SHINGLE_SIZE, DEFAULT_MIN_SHINGLE_SIZE,
  DEFAULT_TOKEN_SEPARATOR, ShingleFilter,
};
use crate::core::analysis::analyzer::{
  Analyzer, AnalyzerEnum, AnalyzerStoredValue, TokenStreamComponents,
};
use crate::core::analysis::analyzer_wrapper::AnalyzerWrapper;
use crate::core::analysis::standard::standard_analyzer::StandardAnalyzer;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Applies a shingle filter to the analysis chain produced by the delegate.
pub struct ShingleAnalyzerWrapper<A = StandardAnalyzer> {
  delegate: A,
  max_shingle_size: i32,
  min_shingle_size: i32,
  token_separator: String,
  output_unigrams: bool,
  output_unigrams_if_no_shingles: bool,
  filler_token: Option<String>,
  stored_value: AnalyzerStoredValue,
}
impl<A: Analyzer> ShingleAnalyzerWrapper<A> {
  pub fn new(delegate: A) -> Result<Self> {
    Self::with_max_shingle_size(delegate, DEFAULT_MAX_SHINGLE_SIZE)
  }
  pub fn with_max_shingle_size(delegate: A, max_shingle_size: i32) -> Result<Self> {
    Self::with_sizes(delegate, DEFAULT_MIN_SHINGLE_SIZE, max_shingle_size)
  }
  pub fn with_sizes(delegate: A, min_shingle_size: i32, max_shingle_size: i32) -> Result<Self> {
    Self::with_options(
      delegate,
      min_shingle_size,
      max_shingle_size,
      Some(DEFAULT_TOKEN_SEPARATOR),
      true,
      false,
      Some(DEFAULT_FILLER_TOKEN),
    )
  }
  pub fn with_options(
    delegate: A,
    min_shingle_size: i32,
    max_shingle_size: i32,
    token_separator: Option<&str>,
    output_unigrams: bool,
    output_unigrams_if_no_shingles: bool,
    filler_token: Option<&str>,
  ) -> Result<Self> {
    let stored_value = AnalyzerStoredValue::with_reuse_strategy(delegate.get_reuse_strategy());
    if max_shingle_size < 2 {
      return Err(LuceneError::illegal_argument(
        "Max shingle size must be >= 2",
      ));
    }
    if min_shingle_size < 2 {
      return Err(LuceneError::illegal_argument(
        "Min shingle size must be >= 2",
      ));
    }
    if min_shingle_size > max_shingle_size {
      return Err(LuceneError::illegal_argument(
        "Min shingle size must be <= max shingle size",
      ));
    }
    Ok(Self {
      delegate,
      max_shingle_size,
      min_shingle_size,
      token_separator: token_separator.unwrap_or_default().to_owned(),
      output_unigrams,
      output_unigrams_if_no_shingles,
      filler_token: filler_token.map(str::to_owned),
      stored_value,
    })
  }
}
impl ShingleAnalyzerWrapper<StandardAnalyzer> {
  pub fn with_defaults() -> Result<Self> {
    Self::with_standard_analyzer(DEFAULT_MIN_SHINGLE_SIZE, DEFAULT_MAX_SHINGLE_SIZE)
  }
  pub fn with_standard_analyzer(min_shingle_size: i32, max_shingle_size: i32) -> Result<Self> {
    Self::with_sizes(StandardAnalyzer::new(), min_shingle_size, max_shingle_size)
  }
}
impl<A> ShingleAnalyzerWrapper<A> {
  pub fn get_max_shingle_size(&self) -> i32 {
    self.max_shingle_size
  }
  pub fn get_min_shingle_size(&self) -> i32 {
    self.min_shingle_size
  }
  pub fn get_token_separator(&self) -> &str {
    &self.token_separator
  }
  pub fn is_output_unigrams(&self) -> bool {
    self.output_unigrams
  }
  pub fn is_output_unigrams_if_no_shingles(&self) -> bool {
    self.output_unigrams_if_no_shingles
  }
  pub fn get_filler_token(&self) -> Option<&str> {
    self.filler_token.as_deref()
  }
}
impl<A: Analyzer> AnalyzerWrapper for ShingleAnalyzerWrapper<A> {
  type Wrapped = A;
  fn get_wrapped_analyzer(&self, _field_name: &str) -> &A {
    &self.delegate
  }
  fn wrap_components(
    &self,
    _field_name: &str,
    components: TokenStreamComponents,
  ) -> Result<TokenStreamComponents> {
    components.wrap(|input| {
      // The wrapper already validated the fixed bounds in its constructor.
      let mut filter =
        ShingleFilter::with_validated_sizes(input, self.min_shingle_size, self.max_shingle_size);
      filter.set_token_separator(Some(&self.token_separator));
      filter.set_output_unigrams(self.output_unigrams);
      filter.set_output_unigrams_if_no_shingles(self.output_unigrams_if_no_shingles);
      filter.set_filler_token(self.filler_token.as_deref());
      filter
    })
  }
}
impl<A: Analyzer> Analyzer for ShingleAnalyzerWrapper<A> {
  crate::impl_analyzer_wrapper!();
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
impl<A> Closeable for ShingleAnalyzerWrapper<A> {
  fn close(&mut self) -> Result<()> {
    self.stored_value.close()
  }
}
impl<A: Analyzer + 'static> From<ShingleAnalyzerWrapper<A>> for AnalyzerEnum {
  fn from(wrapper: ShingleAnalyzerWrapper<A>) -> Self {
    Self::Custom(Box::new(wrapper))
  }
}
