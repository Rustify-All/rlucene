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
use super::stemmer_override_filter::{Builder, StemmerOverrideFilter, StemmerOverrideMap};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use std::collections::HashMap;

/// Loads tab-separated input and replacement terms from the files in `dictionary`. Earlier
/// entries take precedence when keys repeat. Set `ignoreCase=true` to compare keys using simple
/// lowercase mappings. Replacements keep their spelling.
pub struct StemmerOverrideFilterFactory<D = ()> {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  dictionary: D,
  dictionary_files: Option<String>,
  ignore_case: bool,
}

impl StemmerOverrideFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "stemmerOverride";

  /// Records dictionary names and the optional `ignoreCase` setting, which defaults to `false`.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let dictionary_files = args.remove("dictionary");
    let ignore_case = AbstractAnalysisFactory::get_boolean(args, "ignoreCase", false);
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      dictionary: (),
      dictionary_files,
      ignore_case,
    })
  }

  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl ResourceLoaderAware for StemmerOverrideFilterFactory {
  type Loaded = StemmerOverrideFilterFactory<Option<StemmerOverrideMap>>;

  fn inform<L: ResourceLoader + ?Sized>(self, loader: &L) -> Result<Self::Loaded> {
    let mut dictionary = None;
    if let Some(names) = &self.dictionary_files {
      let files = AbstractAnalysisFactory::split_file_names(names);
      if !files.is_empty() {
        let mut builder = Builder::with_ignore_case(self.ignore_case);
        for file in files {
          for line in AbstractAnalysisFactory::get_lines(loader, file.trim_matches(|ch| ch <= ' '))?
          {
            // Only the first tab separates the fields. Keep any later tabs in the replacement.
            let (input, output) = line.split_once('\t').ok_or_else(|| {
              LuceneError::illegal_argument(format!("Missing tab in stemmer override: {line}"))
            })?;
            builder.add(input, output);
          }
        }
        dictionary = Some(builder.build()?);
      }
    }
    Ok(self.with_dictionary(dictionary))
  }
}

impl<D> StemmerOverrideFilterFactory<D> {
  fn with_dictionary<M>(self, dictionary: M) -> StemmerOverrideFilterFactory<M> {
    StemmerOverrideFilterFactory {
      base: self.base,
      dictionary,
      dictionary_files: self.dictionary_files,
      ignore_case: self.ignore_case,
    }
  }

  /// Whether the dictionary uses case-insensitive keys.
  pub fn is_ignore_case(&self) -> bool {
    self.ignore_case
  }
}

/// No dictionary files were supplied.
pub struct NoDictionary;

impl StemmerOverrideFilterFactory<Option<StemmerOverrideMap>> {
  /// Only a missing dictionary bypasses the filter. An empty file still creates one.
  pub fn with_factory<R, F, P>(mut self, filter: F, pass_through: P) -> R
  where
    F: FnOnce(StemmerOverrideFilterFactory<StemmerOverrideMap>) -> R,
    P: FnOnce(StemmerOverrideFilterFactory<NoDictionary>) -> R,
  {
    if let Some(dictionary) = self.dictionary.take() {
      filter(self.with_dictionary(dictionary))
    } else {
      pass_through(self.with_dictionary(NoDictionary))
    }
  }
}

impl TokenFilterFactory for StemmerOverrideFilterFactory<StemmerOverrideMap> {
  type Stream<T: TokenStream> = StemmerOverrideFilter<T>;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    StemmerOverrideFilter::new(input, self.dictionary.clone())
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}

impl TokenFilterFactory for StemmerOverrideFilterFactory<NoDictionary> {
  type Stream<T: TokenStream> = T;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    input
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
