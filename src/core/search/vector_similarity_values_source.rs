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
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::double_values::DoubleValues;
use crate::core::search::double_values_source::DoubleValuesSource;
use crate::core::search::vector_scorer::VectorScorer;
use crate::core::util::error::lucene_error::Result;

/// Provides similarity scores between a query vector and the document's
/// [`KnnFloatVectorField`](crate::core::document::knn_float_vector_field::KnnFloatVectorField)
/// or [`KnnByteVectorField`](crate::core::document::knn_byte_vector_field::KnnByteVectorField).
pub(crate) trait VectorSimilarityValuesSource: DoubleValuesSource {
  type Scorer<LR: LeafReader>: VectorScorer;

  fn get_values<LR: LeafReader>(
    source: &Self,
    ctx: &LeafReaderContext<LR>,
    _scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Option<VectorSimilarityValues<Self::Scorer<LR>>>> {
    let scorer = source.get_scorer(ctx)?;
    Ok(scorer.map(|scorer| VectorSimilarityValues { scorer }))
  }

  fn get_scorer<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Scorer<LR>>>;
}

/// The scorer doubles as a forward-only document iterator. Reuse the current
/// position for an equal ID and report no value for an earlier ID. Widen its
/// similarity score from `f32` to `f64` independently of the query score.
pub(crate) struct VectorSimilarityValues<S> {
  scorer: S,
}

impl<S: VectorScorer> DoubleValues for VectorSimilarityValues<S> {
  #[inline]
  fn double_value(&mut self, _scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    Ok(f64::from(self.scorer.score()?))
  }

  #[inline]
  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    let iterator = &mut self.scorer;
    let current = iterator.doc_id();
    Ok(doc >= current && (current == doc || iterator.advance(doc)? == doc))
  }
}
