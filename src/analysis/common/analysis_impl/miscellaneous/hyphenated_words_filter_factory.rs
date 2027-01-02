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
use super::hyphenated_words_filter::HyphenatedWordsFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

/// Creates a [`HyphenatedWordsFilter`] for joining word fragments at index time. Single-term
/// normalization preserves its input.
#[derive(Debug)]
pub struct HyphenatedWordsFilterFactory {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
}
impl HyphenatedWordsFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "hyphenatedWords";

  /// Consumes the common analysis settings and rejects unknown parameters.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;

    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self { base })
  }
  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl TokenFilterFactory for HyphenatedWordsFilterFactory {
  type Stream<T: TokenStream> = HyphenatedWordsFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    HyphenatedWordsFilter::new(input)
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
