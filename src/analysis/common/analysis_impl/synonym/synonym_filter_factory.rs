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
use super::synonym_config::SynonymConfig;
use super::synonym_filter::SynonymFilter;
use super::synonym_map::{Parser, SynonymMap};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamEnum2};
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use std::collections::HashMap;
use std::sync::Arc;

/// Creates a [`SynonymFilter`] for the legacy position-based expansion. For rules that produce
/// paths of different lengths, use
/// [`SynonymGraphFilterFactory`](super::synonym_graph_filter_factory::SynonymGraphFilterFactory)
/// to preserve the path boundaries.
///
/// Load the configured `synonyms` resources with [`ResourceLoaderAware::inform`] before creating
/// streams. The loaded factory shares its map across streams. An empty map passes the input
/// through. Single-term normalization always leaves the input unchanged.
#[derive(Debug)]
pub struct SynonymFilterFactory<M = ()> {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  config: SynonymConfig,
  map: M,
}

impl SynonymFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "synonym";

  /// Reads a comma-separated `synonyms` file list. The built-in formats are `solr` (default) and
  /// `wordnet`. Equivalent entries expand by default. Set `expand=false` to map them to a
  /// canonical entry.
  ///
  /// The default rule tokenizer splits on whitespace. Configure at most one of `tokenizerFactory`
  /// and `analyzer`. With `ignoreCase=true`, lookup lowercases input characters. An explicit
  /// analyzer must produce matching lowercase keys.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let config = SynonymConfig::new(&base, args)?;
    Ok(Self {
      base,
      config,
      map: (),
    })
  }

  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenFilterFactory for SynonymFilterFactory<Arc<SynonymMap>> {
  type Stream<T: TokenStream> = TokenStreamEnum2<T, SynonymFilter<T>>;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, mut input: T) -> Self::Stream<T> {
    // With no rules, pass through the original stream and its attributes.
    let Some(fst) = self.map.fst.as_ref() else {
      return TokenStreamEnum2::A(input);
    };
    SynonymFilter::<T>::init_attributes(&mut input);
    TokenStreamEnum2::B(SynonymFilter::from_fst(
      input,
      self.map.clone(),
      self.config.ignore_case,
      fst.clone(),
    ))
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}

impl ResourceLoaderAware for SynonymFilterFactory {
  type Loaded = SynonymFilterFactory<Arc<SynonymMap>>;
  fn inform<L: ResourceLoader + ?Sized>(mut self, loader: &L) -> Result<Self::Loaded> {
    let map = self.config.inform(loader)?;
    Ok(self.loaded(map))
  }
}

impl SynonymFilterFactory {
  /// Analyzes the rules with the supplied analyzer, including its own case handling. The analyzer
  /// is closed after loading.
  pub fn inform_with_analyzer<L: ResourceLoader + ?Sized, A: Analyzer>(
    self,
    loader: &L,
    analyzer: A,
  ) -> Result<<Self as ResourceLoaderAware>::Loaded> {
    let map = self.config.read_with_analyzer(loader, analyzer)?;
    Ok(self.loaded(map))
  }

  /// Builds a tokenizer for the rules. With `tokenizerFactory` configured, the constructor
  /// receives the match version and remaining options with the `tokenizerFactory.` prefix
  /// removed.
  pub fn inform_with_tokenizer_factory<L, F, C>(
    mut self,
    loader: &L,
    constructor: C,
  ) -> Result<<Self as ResourceLoaderAware>::Loaded>
  where
    L: ResourceLoader + ?Sized,
    C: FnOnce(&mut HashMap<String, String>) -> Result<F>,
    F: TokenizerFactory + Send + Sync,
    F::Stream: Send + Sync + 'static,
  {
    let factory = constructor(&mut self.config.tok_args)?;
    let map = self
      .config
      .read_with_tokenizer(loader, || factory.create())?;
    Ok(self.loaded(map))
  }

  /// Parses the configured files in order using one caller-supplied parser, then shares the
  /// resulting map across streams.
  pub fn load_synonyms<L: ResourceLoader + ?Sized, P: Parser>(
    self,
    loader: &L,
    parser: P,
  ) -> Result<<Self as ResourceLoaderAware>::Loaded> {
    let map = self.config.load_synonyms(loader, parser)?;
    Ok(self.loaded(map))
  }

  fn loaded(self, map: SynonymMap) -> SynonymFilterFactory<Arc<SynonymMap>> {
    SynonymFilterFactory {
      base: self.base,
      config: self.config,
      map: Arc::new(map),
    }
  }
}
