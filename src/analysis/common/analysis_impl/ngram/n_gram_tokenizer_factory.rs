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
use super::n_gram_tokenizer::{DEFAULT_MAX_NGRAM_SIZE, DEFAULT_MIN_NGRAM_SIZE, NGramTokenizer};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

/// Creates [`NGramTokenizer`] streams. The default `minGramSize=1` and `maxGramSize=2` generate
/// unigrams and bigrams.
#[derive(Debug)]
pub struct NGramTokenizerFactory {
  pub base: AbstractAnalysisFactory,
  max_gram_size: i32,
  min_gram_size: i32,
}

impl NGramTokenizerFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "nGram";

  /// Parses the inclusive gram bounds and rejects unused arguments.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let min_gram_size =
      AbstractAnalysisFactory::get_int(args, "minGramSize", DEFAULT_MIN_NGRAM_SIZE)?;
    let max_gram_size =
      AbstractAnalysisFactory::get_int(args, "maxGramSize", DEFAULT_MAX_NGRAM_SIZE)?;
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

impl TokenizerFactory for NGramTokenizerFactory {
  type Stream = NGramTokenizer;

  /// Builds the tokenizer with the supplied attributes. The reader is attached later.
  fn create_with_att(&self, att: Attributes) -> Result<Self::Stream> {
    NGramTokenizer::with_att(att, self.min_gram_size, self.max_gram_size)
  }
}
