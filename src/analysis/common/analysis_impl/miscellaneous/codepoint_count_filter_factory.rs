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
use super::LengthRange;
use super::codepoint_count_filter::CodepointCountFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::filtering_token_filter::FilteringTokenFilter;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

/// Creates [`CodepointCountFilter`] streams.
#[derive(Debug)]
pub struct CodepointCountFilterFactory {
  pub base: AbstractAnalysisFactory,
  range: LengthRange,
}

impl CodepointCountFilterFactory {
  pub const NAME: &'static str = "codepointCount";
  pub const MIN_KEY: &'static str = "min";
  pub const MAX_KEY: &'static str = "max";
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let min = AbstractAnalysisFactory::require_int(args, Self::MIN_KEY)?;
    let max = AbstractAnalysisFactory::require_int(args, Self::MAX_KEY)?;
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      range: LengthRange::new(min, max)?,
    })
  }

  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenFilterFactory for CodepointCountFilterFactory {
  type Stream<T: TokenStream> = FilteringTokenFilter<T, CodepointCountFilter>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    CodepointCountFilter::with_range(input, self.range)
  }

  fn normalize<T: TokenStream>(&self, input: T) -> Self::Normalized<T> {
    input
  }
}
