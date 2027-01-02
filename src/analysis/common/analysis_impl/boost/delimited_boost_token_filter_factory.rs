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
use super::delimited_boost_token_filter::DelimitedBoostTokenFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

/// Creates a [`DelimitedBoostTokenFilter`]. The default separator is `|`. Query-term
/// normalization passes the input through unchanged.
#[derive(Debug)]
pub struct DelimitedBoostTokenFilterFactory {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  delimiter: char,
}
impl DelimitedBoostTokenFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "delimitedBoost";
  /// Name of the delimiter setting.
  pub const DELIMITER_ATTR: &'static str = "delimiter";
  /// Separator used when `delimiter` is omitted.
  pub const DEFAULT_DELIMITER: char = '|';
  /// Reads the optional single-character `delimiter` and rejects unknown parameters.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let delimiter =
      AbstractAnalysisFactory::get_char(args, Self::DELIMITER_ATTR, Self::DEFAULT_DELIMITER)?;
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self { base, delimiter })
  }
  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl TokenFilterFactory for DelimitedBoostTokenFilterFactory {
  type Stream<T: TokenStream> = DelimitedBoostTokenFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    DelimitedBoostTokenFilter::new(input, self.delimiter)
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
