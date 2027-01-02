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
use super::pattern_keyword_marker_filter::{self, PatternKeywordMarkerFilter};
use super::set_keyword_marker_filter::SetKeywordMarkerFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::pattern::Pattern;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use std::collections::HashMap;
use std::sync::Arc;

/// Protects terms from downstream stemming using a full-term pattern, a word set, or both. If
/// both are configured, matching either one sets the keyword flag. With neither configured the
/// stream passes through unchanged.
pub struct KeywordMarkerFilterFactory<W = ()> {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  word_files: Option<String>,
  string_pattern: Option<String>,
  ignore_case: bool,
  markers: W,
}

/// Compiled resources shared across streams.
pub struct Markers {
  pattern: Option<Pattern>,
  protected_words: Option<Arc<CharArraySet>>,
}

impl KeywordMarkerFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "keywordMarker";
  /// Comma-separated list of files containing protected terms.
  pub const PROTECTED_TOKENS: &'static str = "protected";
  /// Regular expression matched against the entire term.
  pub const PATTERN: &'static str = "pattern";

  /// Records `protected` resource names, a `pattern` and the optional `ignoreCase` flag. Loading
  /// the files and compiling the pattern are deferred to [`ResourceLoaderAware::inform`].
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let word_files = args.remove(Self::PROTECTED_TOKENS);
    let string_pattern = args.remove(Self::PATTERN);
    let ignore_case = AbstractAnalysisFactory::get_boolean(args, "ignoreCase", false);
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      word_files,
      string_pattern,
      ignore_case,
      markers: (),
    })
  }

  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl ResourceLoaderAware for KeywordMarkerFilterFactory {
  type Loaded = KeywordMarkerFilterFactory<Markers>;

  fn inform<L: ResourceLoader + ?Sized>(self, loader: &L) -> Result<Self::Loaded> {
    let protected_words = if let Some(files) = &self.word_files {
      AbstractAnalysisFactory::get_word_set(loader, files, self.ignore_case)?.map(Arc::new)
    } else {
      None
    };
    let pattern = self
      .string_pattern
      .as_deref()
      .map(|p| pattern_keyword_marker_filter::compile(p, self.ignore_case))
      .transpose()?;
    Ok(self.with_markers(Markers {
      pattern,
      protected_words,
    }))
  }
}

impl<W> KeywordMarkerFilterFactory<W> {
  fn with_markers<M>(self, markers: M) -> KeywordMarkerFilterFactory<M> {
    KeywordMarkerFilterFactory {
      base: self.base,
      word_files: self.word_files,
      string_pattern: self.string_pattern,
      ignore_case: self.ignore_case,
      markers,
    }
  }

  /// Whether the pattern and word set use case-insensitive matching. Defaults to `false`.
  pub fn is_ignore_case(&self) -> bool {
    self.ignore_case
  }
}

/// No pattern or word set was configured.
pub struct NoMarkers;

impl KeywordMarkerFilterFactory<Markers> {
  /// Selects one concrete factory when building the chain. When both resources are present,
  /// the set filter consumes the pattern filter's output, including already marked terms.
  pub fn with_factory<R, P, S, B, N>(mut self, pattern: P, words: S, both: B, neither: N) -> R
  where
    P: FnOnce(KeywordMarkerFilterFactory<Pattern>) -> R,
    S: FnOnce(KeywordMarkerFilterFactory<Arc<CharArraySet>>) -> R,
    B: FnOnce(KeywordMarkerFilterFactory<(Pattern, Arc<CharArraySet>)>) -> R,
    N: FnOnce(KeywordMarkerFilterFactory<NoMarkers>) -> R,
  {
    if let Some(p) = self.markers.pattern.take() {
      if let Some(set) = self.markers.protected_words.take() {
        return both(self.with_markers((p, set)));
      }
      return pattern(self.with_markers(p));
    }
    if let Some(set) = self.markers.protected_words.take() {
      return words(self.with_markers(set));
    }
    neither(self.with_markers(NoMarkers))
  }
}

impl TokenFilterFactory for KeywordMarkerFilterFactory<Pattern> {
  type Stream<T: TokenStream> = PatternKeywordMarkerFilter<T>;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    PatternKeywordMarkerFilter::with_pattern(input, self.markers.clone())
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}

impl TokenFilterFactory for KeywordMarkerFilterFactory<Arc<CharArraySet>> {
  type Stream<T: TokenStream> = SetKeywordMarkerFilter<T>;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    SetKeywordMarkerFilter::new(input, Arc::clone(&self.markers))
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}

impl TokenFilterFactory for KeywordMarkerFilterFactory<(Pattern, Arc<CharArraySet>)> {
  type Stream<T: TokenStream> = SetKeywordMarkerFilter<PatternKeywordMarkerFilter<T>>;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    let (pattern, words) = &self.markers;
    let input = PatternKeywordMarkerFilter::with_pattern(input, pattern.clone());
    SetKeywordMarkerFilter::new(input, Arc::clone(words))
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}

impl TokenFilterFactory for KeywordMarkerFilterFactory<NoMarkers> {
  type Stream<T: TokenStream> = T;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    input
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
