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
use super::classic_filter::ClassicFilter;
use crate::core::analysis::{
  abstract_analysis_factory::AbstractAnalysisFactory, token_filter_factory::TokenFilterFactory,
  token_stream::TokenStream,
};
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

/// Creates a [`ClassicFilter`] to normalize possessives and acronyms after classic tokenization.
/// Single-term normalization passes the input through unchanged.
#[derive(Debug)]
pub struct ClassicFilterFactory {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
}
impl ClassicFilterFactory {
  /// Service name used in analysis configurations.
  pub const NAME: &'static str = "classic";
  /// Consumes the common analysis settings and rejects any remaining parameters.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self { base })
  }
  /// Returns an error. Use [`Self::new`] with an empty map for the defaults.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl TokenFilterFactory for ClassicFilterFactory {
  type Stream<T: TokenStream> = ClassicFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    ClassicFilter::new(input)
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
