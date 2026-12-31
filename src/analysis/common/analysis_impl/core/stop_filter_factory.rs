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
use super::stop_filter::StopFilter;
use crate::analysis::common::analysis_impl::en::abstract_words_file_filter_factory::AbstractWordsFileFilterFactory;
use crate::analysis::common::analysis_impl::en::english_analyzer::ENGLISH_STOP_WORDS_SET;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::filtering_token_filter::FilteringTokenFilter;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use std::collections::HashMap;
use std::sync::Arc;

/// Creates stop filters after [`ResourceLoaderAware::inform`] loads the word set. For example,
/// set `words` to `stopwords.txt` and `ignoreCase` to `true` after a whitespace tokenizer. By
/// default matching is case-sensitive. Omitting `words` selects the English stop set and
/// disallows `format`.
///
/// The default `wordset` format reads one entry per line, preserving internal whitespace and
/// skipping blank lines and lines that start with `#`. The `snowball` format splits a line into
/// words and ignores text after `|`.
///
/// Normalization leaves the input stream unchanged.
pub struct StopFilterFactory<W = ()> {
  /// Common arguments and stop word configuration.
  pub base: AbstractWordsFileFilterFactory<W>,
}

impl StopFilterFactory {
  /// Service name.
  pub const NAME: &'static str = "stop";

  /// Parses the arguments without opening any resources.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    Ok(Self {
      base: AbstractWordsFileFilterFactory::new(args)?,
    })
  }

  /// The argument-free service loader constructor is unsupported.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }

  // Copy the default English words into a set with the requested comparison mode.
  fn create_default_words(ignore_case: bool) -> CharArraySet {
    let mut words = CharArraySet::new(ignore_case);
    for word in ENGLISH_STOP_WORDS_SET.iter() {
      words.add(word);
    }
    words
  }
}

impl ResourceLoaderAware for StopFilterFactory {
  type Loaded = StopFilterFactory<Arc<CharArraySet>>;
  fn inform<L: ResourceLoader + ?Sized>(self, loader: &L) -> Result<Self::Loaded> {
    Ok(StopFilterFactory {
      base: self.base.inform(loader, Self::create_default_words)?,
    })
  }
}

impl<W> StopFilterFactory<W> {
  /// Whether stop words are matched ignoring case.
  pub fn is_ignore_case(&self) -> bool {
    self.base.is_ignore_case()
  }
}

impl StopFilterFactory<Arc<CharArraySet>> {
  /// The stop words shared by streams created by this factory.
  pub fn get_stop_words(&self) -> &CharArraySet {
    self.base.get_words()
  }
}

impl TokenFilterFactory for StopFilterFactory<Arc<CharArraySet>> {
  type Stream<T: TokenStream> = FilteringTokenFilter<T, StopFilter>;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    StopFilter::new(input, Arc::clone(self.base.get_words()))
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
