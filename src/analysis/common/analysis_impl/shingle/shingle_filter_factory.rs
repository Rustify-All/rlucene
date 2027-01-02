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
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::collections::HashMap;

/// Factory for a variable-size shingle filter.
pub struct ShingleFilterFactory {
  pub base: AbstractAnalysisFactory,
  min_shingle_size: i32,
  max_shingle_size: i32,
  output_unigrams: bool,
  output_unigrams_if_no_shingles: bool,
  token_separator: String,
  filler_token: String,
}
impl ShingleFilterFactory {
  pub const NAME: &'static str = "shingle";
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let max_shingle_size =
      AbstractAnalysisFactory::get_int(args, "maxShingleSize", DEFAULT_MAX_SHINGLE_SIZE)?;
    if max_shingle_size < 2 {
      return Err(LuceneError::illegal_argument(format!(
        "Invalid maxShingleSize ({max_shingle_size}) - must be at least 2"
      )));
    }
    let min_shingle_size =
      AbstractAnalysisFactory::get_int(args, "minShingleSize", DEFAULT_MIN_SHINGLE_SIZE)?;
    if min_shingle_size < 2 {
      return Err(LuceneError::illegal_argument(format!(
        "Invalid minShingleSize ({min_shingle_size}) - must be at least 2"
      )));
    }
    if min_shingle_size > max_shingle_size {
      return Err(LuceneError::illegal_argument(format!(
        "Invalid minShingleSize ({min_shingle_size}) - must be no greater than maxShingleSize ({max_shingle_size})"
      )));
    }
    let output_unigrams = AbstractAnalysisFactory::get_boolean(args, "outputUnigrams", true);
    let output_unigrams_if_no_shingles =
      AbstractAnalysisFactory::get_boolean(args, "outputUnigramsIfNoShingles", false);
    let token_separator = args
      .remove("tokenSeparator")
      .unwrap_or_else(|| DEFAULT_TOKEN_SEPARATOR.to_owned());
    let filler_token = args
      .remove("fillerToken")
      .unwrap_or_else(|| DEFAULT_FILLER_TOKEN.to_owned());
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      min_shingle_size,
      max_shingle_size,
      output_unigrams,
      output_unigrams_if_no_shingles,
      token_separator,
      filler_token,
    })
  }
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl TokenFilterFactory for ShingleFilterFactory {
  type Stream<T: TokenStream> = ShingleFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    let mut filter =
      ShingleFilter::with_validated_sizes(input, self.min_shingle_size, self.max_shingle_size);
    filter.set_output_unigrams(self.output_unigrams);
    filter.set_output_unigrams_if_no_shingles(self.output_unigrams_if_no_shingles);
    filter.set_token_separator(Some(&self.token_separator));
    filter.set_filler_token(Some(&self.filler_token));
    filter
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
