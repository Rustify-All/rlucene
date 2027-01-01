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
use super::capitalization_filter::{
  CapitalizationFilter, CapitalizationOptions, DEFAULT_MAX_TOKEN_LENGTH, DEFAULT_MAX_WORD_COUNT,
};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;
use std::sync::Arc;

/// Creates [`CapitalizationFilter`] streams.
pub struct CapitalizationFilterFactory {
  pub base: AbstractAnalysisFactory,
  options: CapitalizationOptions,
}
impl CapitalizationFilterFactory {
  pub const NAME: &'static str = "capitalization";
  pub const KEEP: &'static str = "keep";
  pub const KEEP_IGNORE_CASE: &'static str = "keepIgnoreCase";
  pub const OK_PREFIX: &'static str = "okPrefix";
  pub const MIN_WORD_LENGTH: &'static str = "minWordLength";
  pub const MAX_WORD_COUNT: &'static str = "maxWordCount";
  pub const MAX_TOKEN_LENGTH: &'static str = "maxTokenLength";
  pub const ONLY_FIRST_WORD: &'static str = "onlyFirstWord";
  pub const FORCE_FIRST_LETTER: &'static str = "forceFirstLetter";
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let ignore_case = AbstractAnalysisFactory::get_boolean(args, Self::KEEP_IGNORE_CASE, false);
    let keep = AbstractAnalysisFactory::get_set(args, Self::KEEP).map(|words| {
      let mut set = CharArraySet::new(ignore_case);
      set.add_all(words);
      Arc::new(set)
    });
    let ok_prefix = AbstractAnalysisFactory::get_set(args, Self::OK_PREFIX)
      .into_iter()
      .flatten()
      .map(|word| word.chars().collect())
      .collect();
    let options = CapitalizationOptions {
      keep,
      ok_prefix,
      min_word_length: AbstractAnalysisFactory::get_int(args, Self::MIN_WORD_LENGTH, 0)?,
      max_word_count: AbstractAnalysisFactory::get_int(
        args,
        Self::MAX_WORD_COUNT,
        DEFAULT_MAX_WORD_COUNT,
      )?,
      max_token_length: AbstractAnalysisFactory::get_int(
        args,
        Self::MAX_TOKEN_LENGTH,
        DEFAULT_MAX_TOKEN_LENGTH,
      )?,
      only_first_word: AbstractAnalysisFactory::get_boolean(args, Self::ONLY_FIRST_WORD, true),
      force_first_letter: AbstractAnalysisFactory::get_boolean(
        args,
        Self::FORCE_FIRST_LETTER,
        true,
      ),
    };
    AbstractAnalysisFactory::reject_unknown(args)?;
    options.validate()?;
    Ok(Self { base, options })
  }
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl TokenFilterFactory for CapitalizationFilterFactory {
  type Stream<T: TokenStream> = CapitalizationFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    CapitalizationFilter::with_validated_options(input, self.options.clone())
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
