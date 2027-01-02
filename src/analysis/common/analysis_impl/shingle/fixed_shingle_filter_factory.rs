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
use super::fixed_shingle_filter::{FixedShingleFilter, check_shingle_size};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::graph_token_filter::GraphTokenFilter;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use smallvec::SmallVec;
use std::collections::HashMap;

/// Factory for [`FixedShingleFilter`]. The default is a two-token shingle.
pub struct FixedShingleFilterFactory {
  pub base: AbstractAnalysisFactory,
  shingle_size: i32,
  token_separator: SmallVec<char, 1>,
  filler_token: SmallVec<char, 1>,
}
impl FixedShingleFilterFactory {
  pub const NAME: &'static str = "fixedShingle";
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let shingle_size = AbstractAnalysisFactory::get_int(args, "shingleSize", 2)?;
    let token_separator = args.remove("tokenSeparator");
    let filler_token = args.remove("fillerToken");
    // TokenFilterFactory::create is infallible, so validate at configuration time.
    check_shingle_size(shingle_size)?;
    Ok(Self {
      base,
      shingle_size,
      token_separator: token_separator.as_deref().unwrap_or(" ").chars().collect(),
      filler_token: filler_token.as_deref().unwrap_or("_").chars().collect(),
    })
  }
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl TokenFilterFactory for FixedShingleFilterFactory {
  type Stream<T: TokenStream> = FixedShingleFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    FixedShingleFilter::with_validated_options(
      GraphTokenFilter::new(input),
      self.shingle_size,
      self.token_separator.clone(),
      self.filler_token.clone(),
    )
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
