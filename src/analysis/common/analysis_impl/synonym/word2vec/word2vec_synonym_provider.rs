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
use super::term_and_boost::TermAndBoost;
use super::word2vec_model::Word2VecModel;
use crate::core::codecs::hnsw::default_flat_vector_scorer::DefaultFlatVectorScorer;
use crate::core::codecs::hnsw::flat_vectors_scorer::FlatVectorsScorer;
use crate::core::index::BytesRef;
use crate::core::index::knn_vector_values::KnnVectorValues;
use crate::core::index::vector_similarity_function::DotProductSimilarity;
use crate::core::search::knn_collector::KnnCollector;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::hnsw::hnsw_graph_builder::{
  DEFAULT_BEAM_WIDTH, DEFAULT_MAX_CONN, create_with_graph_size, rand_seed,
};
use crate::core::util::hnsw::hnsw_graph_searcher::search_with_top_k;
use crate::core::util::hnsw::on_heap_hnsw_graph::OnHeapHnswGraph;

const SIMILARITY_FUNCTION: DotProductSimilarity = DotProductSimilarity;

/// Searches the normalized Word2Vec dictionary for approximate nearest neighbors using HNSW. The
/// score is the scaled dot product, `max(0, (1 + dot) / 2)`. The similarity threshold applies to
/// this score.
pub struct Word2VecSynonymProvider {
  word2vec_model: Word2VecModel,
  hnsw_graph: OnHeapHnswGraph,
}

impl Word2VecSynonymProvider {
  /// Builds a graph over the model ordinals. Scorers borrow the same vector data through shared
  /// copies of the model.
  pub fn new(model: Word2VecModel) -> Result<Self> {
    let scorer_supplier =
      DefaultFlatVectorScorer.get_float_scorer_supplier(SIMILARITY_FUNCTION, model.copy()?)?;
    let size =
      i32::try_from(model.size()).map_err(|e| LuceneError::illegal_argument(e.to_string()))?;
    let builder = create_with_graph_size(
      scorer_supplier,
      DEFAULT_MAX_CONN,
      DEFAULT_BEAM_WIDTH,
      rand_seed(),
      size,
    )?;
    let hnsw_graph = builder.build_owned(model.size())?;
    Ok(Self {
      word2vec_model: model,
      hnsw_graph,
    })
  }

  /// Looks up a term by its exact bytes and returns neighbors scoring at least
  /// `min_accepted_similarity` in search result order. An unknown term gives an empty vector.
  /// Passing `None` for the term returns an error.
  pub fn get_synonyms<'a, T: Into<Option<&'a BytesRef<Vec<u8>>>>>(
    &self,
    term: T,
    max_synonyms_per_term: usize,
    min_accepted_similarity: f32,
  ) -> Result<Vec<TermAndBoost>> {
    let term = term
      .into()
      .ok_or_else(|| LuceneError::illegal_argument("Term must not be null"))?;
    let mut result = Vec::new();
    if let Some(query) = self.word2vec_model.vector_value_by_term(term)? {
      let scorer = DefaultFlatVectorScorer.get_random_vector_scorer_f32(
        SIMILARITY_FUNCTION,
        self.word2vec_model.copy()?,
        query,
      )?;
      // Request one extra hit because the query term itself can occupy a place in the nearest
      // neighbors.
      let top_k = max_synonyms_per_term
        .checked_add(1)
        .ok_or_else(|| LuceneError::illegal_argument("too many synonyms"))?;
      let mut synonyms = search_with_top_k(
        &scorer,
        top_k,
        &self.hnsw_graph,
        None::<&FixedBitSet>,
        i32::MAX as usize,
      )?;
      let top_docs = synonyms.top_docs()?;
      for hit in top_docs.score_docs {
        let similarity = hit.score;
        let id = hit.doc;
        let synonym = self.word2vec_model.term_value(id as usize)?;
        // Exclude the query by spelling even if another term has the same vector and score.
        if !synonym.bytes_equals(term) && similarity >= min_accepted_similarity {
          result.push(TermAndBoost::new(synonym, similarity));
        }
      }
    }
    Ok(result)
  }
}
