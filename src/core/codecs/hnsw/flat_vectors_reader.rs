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
use crate::core::codecs::hnsw::flat_vectors_scorer::FlatVectorsScorer;
use crate::core::codecs::knn_vectors_reader::KnnVectorsReader;
use crate::core::index::vector_similarity_function::VectorSimilarity;
use crate::core::search::knn_collector::KnnCollector;
use crate::core::util::accountable::Accountable;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::hnsw::random_vector_scorer::RandomVectorScorer;

/// Provides access to flat vector values and scorers. A caller can score
/// every vector for a small field or use a separate index such as HNSW
/// to select the ordinals to score.
///
/// The default search methods leave the collector unchanged. They do not
/// initiate a scan of the stored vectors.
pub trait FlatVectorsReader: KnnVectorsReader + Accountable {
  type FlatVectorsScorer: FlatVectorsScorer;

  /// Returns the [`FlatVectorsScorer`] for this reader.
  fn get_flat_vector_scorer(&self) -> &Self::FlatVectorsScorer;

  fn search_f32<B, K, TV>(
    &self,
    _field: &str,
    _target: TV,
    _knn_collector: &mut K,
    _accept_docs: Option<B>,
  ) -> Result<()>
  where
    TV: Into<Vec<f32>>,
    B: Bits,
    K: KnnCollector,
  {
    // Leave candidate selection to the search implementation that uses this reader.
    Ok(())
  }

  fn search_u8<B, K, TV>(
    &self,
    _field: &str,
    _target: TV,
    _knn_collector: &mut K,
    _accept_docs: Option<B>,
  ) -> Result<()>
  where
    TV: Into<Vec<u8>>,
    B: Bits,
    K: KnnCollector,
  {
    // Leave candidate selection to the search implementation that uses this reader.
    Ok(())
  }

  type RandomVectorScorerF32<Sim: VectorSimilarity>: RandomVectorScorer;
  /// Creates a scorer for floating-point vectors in `field`. It compares
  /// the supplied `target` with a vector selected by ordinal using `similarity`.
  /// The target must have the field's dimension. Opening the values or
  /// constructing the scorer may fail.
  fn get_random_vector_scorer_f32<TV, Sim: VectorSimilarity>(
    &self,
    field: &str,
    target: TV,
    similarity: Sim,
  ) -> Result<Self::RandomVectorScorerF32<Sim>>
  where
    TV: Into<Vec<f32>>;

  type RandomVectorScorerU8<Sim: VectorSimilarity>: RandomVectorScorer;
  /// Creates a scorer for byte vectors in `field`. It compares
  /// the supplied `target` with a vector selected by ordinal using `similarity`.
  /// The target must have the field's dimension. Opening the values or
  /// constructing the scorer may fail.
  fn get_random_vector_scorer_u8<TV, Sim: VectorSimilarity>(
    &self,
    field: &str,
    target: TV,
    similarity: Sim,
  ) -> Result<Self::RandomVectorScorerU8<Sim>>
  where
    TV: Into<Vec<u8>>;

  /// Returns a reader optimized for merging. Use it only on the thread that requested it.
  /// The default returns `Ok(None)`, so the caller keeps using the original reader.
  fn get_merge_instance(&self) -> Result<Option<Self>>
  where
    Self: Sized,
  {
    Ok(None)
  }
}
