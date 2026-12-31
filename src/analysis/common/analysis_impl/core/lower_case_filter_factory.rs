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
use super::lower_case_filter::LowerCaseFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::collections::HashMap;

/// Creates a [`LowerCaseFilter`] for analysis and normalization. For example, put it after a
/// whitespace tokenizer to lowercase token text.
#[derive(Debug)]
pub struct LowerCaseFilterFactory {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
}

impl LowerCaseFilterFactory {
  /// Service name.
  pub const NAME: &'static str = "lowercase";

  /// Consumes common options and rejects any remaining parameters.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    if !args.is_empty() {
      let unknown = args
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(", ");
      return Err(LuceneError::illegal_argument(format!(
        "Unknown parameters: {{{unknown}}}"
      )));
    }
    Ok(Self { base })
  }

  /// The argument-free service loader constructor is unsupported.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenFilterFactory for LowerCaseFilterFactory {
  type Stream<T: TokenStream> = LowerCaseFilter<T>;
  type Normalized<T: TokenStream> = LowerCaseFilter<T>;

  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    LowerCaseFilter::new(input)
  }

  fn normalize<T: TokenStream>(&self, input: T) -> Self::Normalized<T> {
    self.create(input)
  }
}
