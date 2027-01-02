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
use super::keep_word_filter::KeepWordFilter;
use crate::analysis::common::analysis_impl::en::abstract_words_file_filter_factory::AbstractWordsFileFilterFactory;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use std::collections::HashMap;
use std::sync::Arc;

/// Loads `words` from a comma-separated list of resources. The default `wordset` format reads one
/// entry per line. Use `format=snowball` for whitespace-separated words and `ignoreCase=true` for
/// case-insensitive lookup.
///
/// With no word files the input passes through. Supplying an empty file creates an empty set and
/// rejects every token.
pub struct KeepWordFilterFactory<W = ()> {
  /// Word file settings and the loaded word set, if present.
  pub base: AbstractWordsFileFilterFactory<W>,
}

impl KeepWordFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "keepWord";

  /// Parses the word list settings. Resource loading and factory selection happen later.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    Ok(Self {
      base: AbstractWordsFileFilterFactory::new(args)?,
    })
  }

  /// The argument-free service loader constructor is unsupported.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }

  fn create_default_words(_: bool) -> Option<CharArraySet> {
    None
  }
}

impl ResourceLoaderAware for KeepWordFilterFactory {
  type Loaded = KeepWordFilterFactory<Option<Arc<CharArraySet>>>;

  fn inform<L: ResourceLoader + ?Sized>(self, loader: &L) -> Result<Self::Loaded> {
    let words = self.base.load_words(loader, Self::create_default_words)?;
    Ok(KeepWordFilterFactory {
      base: self.base.with_words(words.map(Arc::new)),
    })
  }
}

impl<W> KeepWordFilterFactory<W> {
  /// Whether words are matched ignoring case.
  pub fn is_ignore_case(&self) -> bool {
    self.base.is_ignore_case()
  }
}

impl KeepWordFilterFactory<Option<Arc<CharArraySet>>> {
  /// Returns `None` if no word file names were supplied.
  pub fn get_words(&self) -> Option<&Arc<CharArraySet>> {
    self.base.words.as_ref()
  }

  /// Selects the concrete factory once, before building the analysis chain.
  /// The selected factory returns `KeepWordFilter<T>` for any supplied list,
  /// including an empty one. Without a list it returns the original `T`.
  pub fn with_factory<R, K, P>(mut self, keep: K, pass_through: P) -> R
  where
    K: FnOnce(KeepWordFilterFactory<Arc<CharArraySet>>) -> R,
    P: FnOnce(KeepWordFilterFactory<NoWords>) -> R,
  {
    if let Some(words) = self.base.words.take() {
      keep(KeepWordFilterFactory {
        base: self.base.with_words(words),
      })
    } else {
      pass_through(KeepWordFilterFactory {
        base: self.base.with_words(NoWords),
      })
    }
  }
}

/// Marks a loaded factory with no word list.
pub struct NoWords;

impl TokenFilterFactory for KeepWordFilterFactory<NoWords> {
  type Stream<T: TokenStream> = T;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, input: T) -> T {
    input
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}

impl TokenFilterFactory for KeepWordFilterFactory<Arc<CharArraySet>> {
  type Stream<T: TokenStream> = KeepWordFilter<T>;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    KeepWordFilter::new(input, Arc::clone(self.base.get_words()))
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
