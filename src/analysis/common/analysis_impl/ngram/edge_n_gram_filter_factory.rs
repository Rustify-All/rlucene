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
use super::GramRange;
use super::edge_n_gram_token_filter::{DEFAULT_PRESERVE_ORIGINAL, EdgeNGramTokenFilter};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

/// Creates [`EdgeNGramTokenFilter`] streams. For example, apply `minGramSize=1`, `maxGramSize=2`
/// and `preserveOriginal=true` after a whitespace tokenizer to retain longer words alongside
/// their grams. Normalization passes through unchanged.
#[derive(Debug)]
pub struct EdgeNGramFilterFactory {
  pub base: AbstractAnalysisFactory,
  grams: GramRange,
  preserve_original: bool,
}

impl EdgeNGramFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "edgeNGram";

  /// Requires both gram sizes, with `1 <= minGramSize <= maxGramSize`. The optional
  /// `preserveOriginal` defaults to false.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let min = AbstractAnalysisFactory::require_int(args, "minGramSize")?;
    let max = AbstractAnalysisFactory::require_int(args, "maxGramSize")?;
    let preserve_original =
      AbstractAnalysisFactory::get_boolean(args, "preserveOriginal", DEFAULT_PRESERVE_ORIGINAL);
    AbstractAnalysisFactory::reject_unknown(args)?;
    // TokenFilterFactory::create is infallible. Validate after parsing all options.
    Ok(Self {
      base,
      grams: GramRange::new(min, max)?,
      preserve_original,
    })
  }

  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenFilterFactory for EdgeNGramFilterFactory {
  type Stream<T: TokenStream> = EdgeNGramTokenFilter<T>;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    EdgeNGramTokenFilter::with_range(input, self.grams, self.preserve_original)
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
