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
use super::edge_n_gram_tokenizer::{
  DEFAULT_MAX_GRAM_SIZE, DEFAULT_MIN_GRAM_SIZE, EdgeNGramTokenizer,
};
use super::n_gram_tokenizer::NGramTokenizer;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

/// Creates [`EdgeNGramTokenizer`] streams. Both `minGramSize` and `maxGramSize` default to 1,
/// producing the first character of the input.
#[derive(Debug)]
pub struct EdgeNGramTokenizerFactory {
  pub base: AbstractAnalysisFactory,
  max_gram_size: i32,
  min_gram_size: i32,
}

impl EdgeNGramTokenizerFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "edgeNGram";

  /// Parses the inclusive gram bounds. The tokenizer validates them when the stream is created.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let min_gram_size =
      AbstractAnalysisFactory::get_int(args, "minGramSize", DEFAULT_MIN_GRAM_SIZE)?;
    let max_gram_size =
      AbstractAnalysisFactory::get_int(args, "maxGramSize", DEFAULT_MAX_GRAM_SIZE)?;
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      max_gram_size,
      min_gram_size,
    })
  }

  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenizerFactory for EdgeNGramTokenizerFactory {
  type Stream = NGramTokenizer<EdgeNGramTokenizer>;

  fn create_with_att(&self, att: Attributes) -> Result<Self::Stream> {
    EdgeNGramTokenizer::with_att(att, self.min_gram_size, self.max_gram_size)
  }
}
