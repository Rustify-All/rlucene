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
use super::word_delimiter_filter::{
  CATENATE_ALL, CATENATE_NUMBERS, CATENATE_WORDS, GENERATE_NUMBER_PARTS, GENERATE_WORD_PARTS,
  PRESERVE_ORIGINAL, SPLIT_ON_CASE_CHANGE, SPLIT_ON_NUMERICS, STEM_ENGLISH_POSSESSIVE,
  WordDelimiterFilter,
};
use super::word_delimiter_iterator::DEFAULT_WORD_DELIM_TABLE;
use super::word_delimiter_iterator::{
  ALPHA, ALPHANUM, DIGIT, LOWER, SUBWORD_DELIM, UPPER, WordDelimiterIterator,
};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;

/// Creates the legacy [`WordDelimiterFilter`]. Use the graph factory for new chains that need to
/// preserve alternative paths.
///
/// The integer options `generateWordParts`, `generateNumberParts`, `splitOnCaseChange`,
/// `splitOnNumerics` and `stemEnglishPossessive` default to 1. The options `catenateWords`,
/// `catenateNumbers`, `catenateAll` and `preserveOriginal` default to 0. Any nonzero value
/// enables an option.
pub struct WordDelimiterFilterFactory<R = ()> {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  word_files: Option<String>,
  types: Option<String>,
  flags: i32,
  resources: R,
}
/// Character mappings and protected words shared by streams from the same factory.
pub struct WordDelimiterResources {
  pub(super) type_table: Arc<[u8]>,
  pub(super) protected_words: Option<Arc<CharArraySet>>,
}
impl WordDelimiterFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "wordDelimiter";
  /// Comma-separated files containing words to pass through unchanged. Lookup is case-sensitive.
  pub const PROTECTED_TOKENS: &'static str = "protected";
  /// Files assigning character types with rules such as `- => ALPHA`.
  pub const TYPES: &'static str = "types";

  /// Parses the flags and records the optional `protected` and `types` resources.
  /// [`ResourceLoaderAware::inform`] loads them before the first stream is built.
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
    let word_files = args.remove(Self::PROTECTED_TOKENS);
    let types = args.remove(Self::TYPES);

    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      word_files,
      types,
      flags,
      resources: (),
    })
  }
  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl ResourceLoaderAware for WordDelimiterFilterFactory {
  type Loaded = WordDelimiterFilterFactory<WordDelimiterResources>;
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
    Ok(WordDelimiterFilterFactory {
      base: self.base,
      word_files: self.word_files,
      types: self.types,
      flags: self.flags,
      resources: WordDelimiterResources {
        type_table,
        protected_words,
      },
    })
  }
}
impl TokenFilterFactory for WordDelimiterFilterFactory<WordDelimiterResources> {
  type Stream<T: TokenStream> = WordDelimiterFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    WordDelimiterFilter::with_table(
      input,
      self.resources.type_table.clone(),
      self.flags,
      self.resources.protected_words.clone(),
    )
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
impl WordDelimiterFilterFactory {
  /// Builds a shared type table from one or more rules. The left side must decode to one UTF-16
  /// unit. Valid names are `LOWER`, `UPPER`, `ALPHA`, `DIGIT`, `ALPHANUM` and `SUBWORD_DELIM`.
  pub(super) fn parse_types(rules: &[String]) -> Result<Arc<[u8]>> {
    let mut type_map = BTreeMap::new();
    for rule in rules {
      // Split at the last arrow to match the greedy left-hand side in Lucene's mapping syntax.
      let (left, right) = rule
        .rsplit_once("=>")
        .ok_or_else(|| LuceneError::illegal_argument(format!("Invalid Mapping Rule : [{rule}]")))?;
      let lhs = Self::parse_string(left.trim_matches(|c| c <= ' '))?;
      let rhs = Self::parse_type(right.trim_matches(|c| c <= ' '));
      if lhs.len() != 1 {
        return Err(LuceneError::illegal_argument(format!(
          "Invalid Mapping Rule : [{rule}]. Only a single character is allowed."
        )));
      }
      let rhs = rhs.ok_or_else(|| {
        LuceneError::illegal_argument(format!("Invalid Mapping Rule : [{rule}]. Illegal type."))
      })?;
      // If a character is assigned more than once, the last mapping wins.
      type_map.insert(lhs[0], rhs);
    }
    let (&last, _) = type_map
      .last_key_value()
      .ok_or_else(|| LuceneError::no_such_element("empty type mapping"))?;
    // Cover at least Latin-1 and extend through the highest mapped unit. Fill gaps from Unicode
    // categories before applying the supplied overrides.
    let length = (usize::from(last) + 1).max(DEFAULT_WORD_DELIM_TABLE.len());
    let mut types: Vec<_> = (0..length)
      .map(|i| char::from_u32(i as u32).map_or(ALPHANUM, WordDelimiterIterator::get_type))
      .collect();
    for (key, value) in type_map {
      types[key as usize] = value;
    }
    Ok(types.into())
  }
  fn parse_type(s: &str) -> Option<u8> {
    match s {
      "LOWER" => Some(LOWER),
      "UPPER" => Some(UPPER),
      "ALPHA" => Some(ALPHA),
      "DIGIT" => Some(DIGIT),
      "ALPHANUM" => Some(ALPHANUM),
      "SUBWORD_DELIM" => Some(SUBWORD_DELIM),
      _ => None,
    }
  }
  // Use the same escapes as character mappings, including four-digit Unicode escapes.
  fn parse_string(s: &str) -> Result<Box<[u16]>> {
    crate::analysis::common::analysis_impl::util::parse_escaped_chars(s)
  }
}
