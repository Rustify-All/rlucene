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
use super::fingerprint_filter::FingerprintFilter;
use super::fingerprint_filter::{DEFAULT_MAX_OUTPUT_TOKEN_SIZE, DEFAULT_SEPARATOR};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;
/// Creates a [`FingerprintFilter`] with optional `maxOutputTokenSize` and `separator` settings.
/// The defaults allow 1,024 units and join terms with a space.
#[derive(Debug)]
pub struct FingerprintFilterFactory {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  max_output_token_size: i32,
  separator: char,
}
impl FingerprintFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "fingerprint";
  /// Maximum size of the complete fingerprint.
  pub const MAX_OUTPUT_TOKEN_SIZE_KEY: &'static str = "maxOutputTokenSize";
  /// Character placed between sorted terms.
  pub const SEPARATOR_KEY: &'static str = "separator";
  /// Reads the size limit and a separator that fits in one UTF-16 code unit.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let max_output_token_size = AbstractAnalysisFactory::get_int(
      args,
      Self::MAX_OUTPUT_TOKEN_SIZE_KEY,
      DEFAULT_MAX_OUTPUT_TOKEN_SIZE,
    )?;
    let separator =
      AbstractAnalysisFactory::get_char(args, Self::SEPARATOR_KEY, DEFAULT_SEPARATOR)?;
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      max_output_token_size,
      separator,
    })
  }
  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl TokenFilterFactory for FingerprintFilterFactory {
  type Stream<T: TokenStream> = FingerprintFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    FingerprintFilter::with_options(input, self.max_output_token_size, self.separator)
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
