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
use super::truncate_token_filter::TruncateTokenFilter;

use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::collections::HashMap;

/// Creates [`TruncateTokenFilter`] streams.
#[derive(Debug)]
pub struct TruncateTokenFilterFactory {
  pub base: AbstractAnalysisFactory,
  prefix_length: usize,
}

impl TruncateTokenFilterFactory {
  pub const NAME: &'static str = "truncate";
  pub const PREFIX_LENGTH_KEY: &'static str = "prefixLength";
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let prefix_length = AbstractAnalysisFactory::get_int(args, Self::PREFIX_LENGTH_KEY, 5)?;
    if prefix_length < 1 {
      return Err(LuceneError::illegal_argument(format!(
        "{} parameter must be a positive number: {prefix_length}",
        Self::PREFIX_LENGTH_KEY
      )));
    }
    if !args.is_empty() {
      let unknown = args
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(", ");
      return Err(LuceneError::illegal_argument(format!(
        "Unknown parameter(s): {{{unknown}}}"
      )));
    }
    Ok(Self {
      base,
      prefix_length: prefix_length as usize,
    })
  }

  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenFilterFactory for TruncateTokenFilterFactory {
  type Stream<T: TokenStream> = TruncateTokenFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    TruncateTokenFilter::with_length(input, self.prefix_length)
  }

  fn normalize<T: TokenStream>(&self, input: T) -> Self::Normalized<T> {
    input
  }
}
