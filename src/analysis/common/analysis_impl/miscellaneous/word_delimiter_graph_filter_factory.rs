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
use super::word_delimiter_filter_factory::{WordDelimiterFilterFactory, WordDelimiterResources};
use super::word_delimiter_graph_filter::{
  CATENATE_ALL, CATENATE_NUMBERS, CATENATE_WORDS, GENERATE_NUMBER_PARTS, GENERATE_WORD_PARTS,
  IGNORE_KEYWORDS, PRESERVE_ORIGINAL, SPLIT_ON_CASE_CHANGE, SPLIT_ON_NUMERICS,
  STEM_ENGLISH_POSSESSIVE, WordDelimiterGraphFilter,
};
use super::word_delimiter_iterator::DEFAULT_WORD_DELIM_TABLE;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use std::collections::HashMap;
use std::sync::Arc;

/// Creates [`WordDelimiterGraphFilter`] streams after resolving optional protected word and type files.
pub struct WordDelimiterGraphFilterFactory<R = ()> {
  pub base: AbstractAnalysisFactory,
  word_files: Option<String>,
  types: Option<String>,
  flags: i32,
  resources: R,
  adjust_offsets: bool,
}

impl WordDelimiterGraphFilterFactory {
  pub const NAME: &'static str = "wordDelimiterGraph";
  pub const PROTECTED_TOKENS: &'static str = "protected";
  pub const TYPES: &'static str = "types";
  pub const OFFSETS: &'static str = "adjustOffsets";
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let mut flags = 0;
    if AbstractAnalysisFactory::get_int(args, "generateWordParts", 1)? != 0 {
      flags |= GENERATE_WORD_PARTS;
    }
    if AbstractAnalysisFactory::get_int(args, "generateNumberParts", 1)? != 0 {
      flags |= GENERATE_NUMBER_PARTS;
    }
    if AbstractAnalysisFactory::get_int(args, "catenateWords", 0)? != 0 {
      flags |= CATENATE_WORDS;
    }
    if AbstractAnalysisFactory::get_int(args, "catenateNumbers", 0)? != 0 {
      flags |= CATENATE_NUMBERS;
    }
    if AbstractAnalysisFactory::get_int(args, "catenateAll", 0)? != 0 {
      flags |= CATENATE_ALL;
    }
    if AbstractAnalysisFactory::get_int(args, "splitOnCaseChange", 1)? != 0 {
      flags |= SPLIT_ON_CASE_CHANGE;
    }
    if AbstractAnalysisFactory::get_int(args, "splitOnNumerics", 1)? != 0 {
      flags |= SPLIT_ON_NUMERICS;
    }
    if AbstractAnalysisFactory::get_int(args, "preserveOriginal", 0)? != 0 {
      flags |= PRESERVE_ORIGINAL;
    }
    if AbstractAnalysisFactory::get_int(args, "stemEnglishPossessive", 1)? != 0 {
      flags |= STEM_ENGLISH_POSSESSIVE;
    }
    if AbstractAnalysisFactory::get_int(args, "ignoreKeywords", 0)? != 0 {
      flags |= IGNORE_KEYWORDS;
    }
    let word_files = args.remove(Self::PROTECTED_TOKENS);
    let types = args.remove(Self::TYPES);
    let adjust_offsets = AbstractAnalysisFactory::get_boolean(args, Self::OFFSETS, true);
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      word_files,
      types,
      flags,
      resources: (),
      adjust_offsets,
    })
  }
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl ResourceLoaderAware for WordDelimiterGraphFilterFactory {
  type Loaded = WordDelimiterGraphFilterFactory<WordDelimiterResources>;
  fn inform<L: ResourceLoader + ?Sized>(self, loader: &L) -> Result<Self::Loaded> {
    let protected_words = if let Some(files) = &self.word_files {
      AbstractAnalysisFactory::get_word_set(loader, files, false)?.map(Arc::new)
    } else {
      None
    };
    let type_table = if let Some(types) = &self.types {
      let files = AbstractAnalysisFactory::split_file_names(types);
      let mut rules = Vec::new();
      for file in files {
        rules.extend(AbstractAnalysisFactory::get_lines(
          loader,
          file.trim_matches(|c| c <= ' '),
        )?);
      }
      WordDelimiterFilterFactory::parse_types(&rules)?
    } else {
      DEFAULT_WORD_DELIM_TABLE.clone()
    };
    Ok(WordDelimiterGraphFilterFactory {
      base: self.base,
      word_files: self.word_files,
      types: self.types,
      flags: self.flags,
      resources: WordDelimiterResources {
        type_table,
        protected_words,
      },
      adjust_offsets: self.adjust_offsets,
    })
  }
}
impl TokenFilterFactory for WordDelimiterGraphFilterFactory<WordDelimiterResources> {
  type Stream<T: TokenStream> = WordDelimiterGraphFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    WordDelimiterGraphFilter::with_validated_options(
      input,
      self.adjust_offsets,
      self.resources.type_table.clone(),
      self.flags,
      self.resources.protected_words.clone(),
    )
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
