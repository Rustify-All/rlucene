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
use super::synonym_graph_filter::SynonymGraphFilter;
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

/// Builds a graph synonym filter after the configured rule files have been loaded.
#[derive(Debug)]
pub struct SynonymGraphFilterFactory<M = ()> {
  pub base: AbstractAnalysisFactory,
  config: SynonymConfig,
  map: M,
}

impl SynonymGraphFilterFactory {
  pub const NAME: &'static str = "synonymGraph";

  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let config = SynonymConfig::new(&base, args)?;
    Ok(Self {
      base,
      config,
      map: (),
    })
  }

  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenFilterFactory for SynonymGraphFilterFactory<Arc<SynonymMap>> {
  type Stream<T: TokenStream> = TokenStreamEnum2<T, SynonymGraphFilter<T>>;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, mut input: T) -> Self::Stream<T> {
    // With no rules, pass through the original stream and its attributes.
    let Some(fst) = self.map.fst.as_ref() else {
      return TokenStreamEnum2::A(input);
    };
    SynonymGraphFilter::<T>::init_attributes(&mut input);
    TokenStreamEnum2::B(SynonymGraphFilter::from_fst(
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

impl ResourceLoaderAware for SynonymGraphFilterFactory {
  type Loaded = SynonymGraphFilterFactory<Arc<SynonymMap>>;
  fn inform<L: ResourceLoader + ?Sized>(mut self, loader: &L) -> Result<Self::Loaded> {
    let map = self.config.inform(loader)?;
    Ok(self.loaded(map))
  }
}

impl SynonymGraphFilterFactory {
  /// Supplies a concrete rule analyzer in place of Java class loading.
  pub fn inform_with_analyzer<L: ResourceLoader + ?Sized, A: Analyzer>(
    self,
    loader: &L,
    analyzer: A,
  ) -> Result<<Self as ResourceLoaderAware>::Loaded> {
    let map = self.config.read_with_analyzer(loader, analyzer)?;
    Ok(self.loaded(map))
  }

  /// The constructor receives the unprefixed tokenizer arguments and can load its own resources.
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

  /// Loads all configured files into a caller-supplied parser in order.
  pub fn load_synonyms<L: ResourceLoader + ?Sized, P: Parser>(
    self,
    loader: &L,
    parser: P,
  ) -> Result<<Self as ResourceLoaderAware>::Loaded> {
    let map = self.config.load_synonyms(loader, parser)?;
    Ok(self.loaded(map))
  }

  fn loaded(self, map: SynonymMap) -> SynonymGraphFilterFactory<Arc<SynonymMap>> {
    SynonymGraphFilterFactory {
      base: self.base,
      config: self.config,
      map: Arc::new(map),
    }
  }
}
