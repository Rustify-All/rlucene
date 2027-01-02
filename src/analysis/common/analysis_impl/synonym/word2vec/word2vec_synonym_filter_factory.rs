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
use super::word2vec_synonym_filter::Word2VecSynonymFilter;
use super::word2vec_synonym_provider::Word2VecSynonymProvider;
use super::word2vec_synonym_provider_factory::{
  Word2VecSupportedFormats, Word2VecSynonymProviderFactory,
};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::format_java_float;
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use std::collections::HashMap;
use std::sync::Arc;

/// Loads a Word2Vec model for [`Word2VecSynonymFilter`]. Call [`ResourceLoaderAware::inform`] to
/// obtain a factory with a shared provider. Until then, creating a stream returns the input
/// unchanged. Normalization always passes the input through.
#[derive(Debug)]
pub struct Word2VecSynonymFilterFactory<P = ()> {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  max_synonyms_per_term: usize,
  min_accepted_similarity: f32,
  format: Word2VecSupportedFormats,
  word2vec_model_file_name: String,
  synonym_provider: P,
}

impl Word2VecSynonymFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "Word2VecSynonym";
  /// Default number of synonyms requested per input term.
  pub const DEFAULT_MAX_SYNONYMS_PER_TERM: i32 = 5;
  /// Minimum accepted neighbor score when no threshold is configured.
  pub const DEFAULT_MIN_ACCEPTED_SIMILARITY: f32 = 0.8;

  /// Requires a `model` resource name. The supported `format` is `dl4j` (default). Set
  /// `maxSynonymsPerTerm` to a positive integer and `minAcceptedSimilarity` to a score greater
  /// than zero and at most one.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let max_synonyms_per_term = AbstractAnalysisFactory::get_int(
      args,
      "maxSynonymsPerTerm",
      Self::DEFAULT_MAX_SYNONYMS_PER_TERM,
    )?;
    let min_accepted_similarity = AbstractAnalysisFactory::get_float(
      args,
      "minAcceptedSimilarity",
      Self::DEFAULT_MIN_ACCEPTED_SIMILARITY,
    )?;
    let word2vec_model_file_name = AbstractAnalysisFactory::require(args, "model")?;
    let model_format = args
      .remove("format")
      .as_deref()
      .unwrap_or("dl4j")
      .to_uppercase();
    if model_format != "DL4J" {
      return Err(LuceneError::illegal_argument(format!(
        "Model format '{model_format}' not supported"
      )));
    }
    let format = Word2VecSupportedFormats::DL4J;
    AbstractAnalysisFactory::reject_unknown(args)?;
    if min_accepted_similarity <= 0.0 || min_accepted_similarity > 1.0 {
      return Err(LuceneError::illegal_argument(format!(
        "minAcceptedSimilarity must be in the range (0, 1]. Found: {}",
        format_java_float(min_accepted_similarity)
      )));
    }
    if max_synonyms_per_term <= 0 {
      return Err(LuceneError::illegal_argument(format!(
        "maxSynonymsPerTerm must be a positive integer greater than 0. Found: {max_synonyms_per_term}"
      )));
    }
    Ok(Self {
      base,
      max_synonyms_per_term: max_synonyms_per_term as usize,
      min_accepted_similarity,
      format,
      word2vec_model_file_name,
      synonym_provider: (),
    })
  }

  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl Word2VecSynonymFilterFactory<Arc<Word2VecSynonymProvider>> {
  /// Borrows the provider shared by streams created from this loaded factory.
  pub fn get_synonym_provider(&self) -> &Arc<Word2VecSynonymProvider> {
    &self.synonym_provider
  }
}

// The unloaded factory has no provider to search. Its stream type is the input type.
impl TokenFilterFactory for Word2VecSynonymFilterFactory {
  type Stream<T: TokenStream> = T;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, input: T) -> T {
    input
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}

impl TokenFilterFactory for Word2VecSynonymFilterFactory<Arc<Word2VecSynonymProvider>> {
  type Stream<T: TokenStream> = Word2VecSynonymFilter<T>;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    Word2VecSynonymFilter::new(
      input,
      self.synonym_provider.clone(),
      self.max_synonyms_per_term,
      self.min_accepted_similarity,
    )
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}

impl ResourceLoaderAware for Word2VecSynonymFilterFactory {
  type Loaded = Word2VecSynonymFilterFactory<Arc<Word2VecSynonymProvider>>;

  fn inform<L: ResourceLoader + ?Sized>(self, loader: &L) -> Result<Self::Loaded> {
    let synonym_provider = Word2VecSynonymProviderFactory::get_synonym_provider(
      loader,
      &self.word2vec_model_file_name,
      self.format,
    )?;
    Ok(Word2VecSynonymFilterFactory {
      base: self.base,
      max_synonyms_per_term: self.max_synonyms_per_term,
      min_accepted_similarity: self.min_accepted_similarity,
      format: self.format,
      word2vec_model_file_name: self.word2vec_model_file_name,
      synonym_provider,
    })
  }
}
