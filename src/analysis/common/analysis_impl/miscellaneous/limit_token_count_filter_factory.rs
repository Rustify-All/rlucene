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
use super::limit_token_count_filter::{LimitTokenCountFilter, check_limit};

use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

/// Creates [`LimitTokenCountFilter`] streams.
#[derive(Debug)]
pub struct LimitTokenCountFilterFactory {
  pub base: AbstractAnalysisFactory,
  max_token_count: i32,
  consume_all_tokens: bool,
}

impl LimitTokenCountFilterFactory {
  pub const NAME: &'static str = "limitTokenCount";
  pub const MAX_TOKEN_COUNT_KEY: &'static str = "maxTokenCount";
  pub const CONSUME_ALL_TOKENS_KEY: &'static str = "consumeAllTokens";
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let max_token_count = AbstractAnalysisFactory::require_int(args, Self::MAX_TOKEN_COUNT_KEY)?;
    let consume_all_tokens =
      AbstractAnalysisFactory::get_boolean(args, Self::CONSUME_ALL_TOKENS_KEY, false);
    AbstractAnalysisFactory::reject_unknown(args)?;
    // Validate before the infallible create call.
    check_limit(max_token_count)?;
    Ok(Self {
      base,
      max_token_count,
      consume_all_tokens,
    })
  }

  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenFilterFactory for LimitTokenCountFilterFactory {
  type Stream<T: TokenStream> = LimitTokenCountFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    LimitTokenCountFilter::with_limit(input, self.max_token_count, self.consume_all_tokens)
  }

  fn normalize<T: TokenStream>(&self, input: T) -> Self::Normalized<T> {
    input
  }
}
