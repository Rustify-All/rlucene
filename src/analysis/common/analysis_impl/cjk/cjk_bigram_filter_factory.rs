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
use super::cjk_bigram_filter::{CJKBigramFilter, HAN, HANGUL, HIRAGANA, KATAKANA};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::{token_filter_factory::TokenFilterFactory, token_stream::TokenStream};
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

#[derive(Debug)]
pub struct CJKBigramFilterFactory {
  pub base: AbstractAnalysisFactory,
  flags: i32,
  output_unigrams: bool,
}

impl CJKBigramFilterFactory {
  pub const NAME: &'static str = "cjkBigram";
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let mut flags = 0;
    if AbstractAnalysisFactory::get_boolean(args, "han", true) {
      flags |= HAN;
    }
    if AbstractAnalysisFactory::get_boolean(args, "hiragana", true) {
      flags |= HIRAGANA;
    }
    if AbstractAnalysisFactory::get_boolean(args, "katakana", true) {
      flags |= KATAKANA;
    }
    if AbstractAnalysisFactory::get_boolean(args, "hangul", true) {
      flags |= HANGUL;
    }
    let output_unigrams = AbstractAnalysisFactory::get_boolean(args, "outputUnigrams", false);
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      flags,
      output_unigrams,
    })
  }

  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenFilterFactory for CJKBigramFilterFactory {
  type Stream<T: TokenStream> = CJKBigramFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    CJKBigramFilter::with_options(input, self.flags, self.output_unigrams)
  }

  fn normalize<T: TokenStream>(&self, input: T) -> Self::Normalized<T> {
    input
  }
}
