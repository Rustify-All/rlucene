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
use crate::core::index::field_invert_state::FieldInvertState;
use crate::core::search::collection_statistics::CollectionStatistics;
use crate::core::search::explanation::Explanation;
use crate::core::search::similarities_impl::classic_similarity::idf_explain;
use crate::core::search::similarities_impl::similarities::{BoxSimScorer, Similarity};
use crate::core::search::similarities_impl::tf_idf_similarity::{
  TFIDFSimilarity, TFIDFSimilarityBase, TFIDFSubEnum,
};
use crate::core::search::term_statistics::TermStatistics;
use crate::core::util::error::lucene_error::Result;
use std::fmt::{Display, Formatter};
use std::sync::Arc;

// Share the same searcher type for custom test similarities. The selected
// similarity still constructs the scorer and computes norms for each field.
pub(crate) type SearchSimilarity = Box<dyn Similarity<SimScorer = BoxSimScorer>>;

pub(crate) fn search_similarity<S: Similarity>(similarity: S) -> Arc<SearchSimilarity> {
  Arc::new(Box::new(BoxedScorerSimilarity(similarity)))
}

struct BoxedScorerSimilarity<S>(S);

impl<S: Similarity> Display for BoxedScorerSimilarity<S> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    self.0.fmt(f)
  }
}

impl<S: Similarity> Similarity for BoxedScorerSimilarity<S> {
  fn as_tfidf(&self, field: &str) -> Option<TFIDFSimilarity> {
    self.0.as_tfidf(field)
  }

  /// Returns whether the wrapped similarity discounts overlapping tokens
  /// when computing field length.
  fn get_discount_overlaps(&self) -> bool {
    self.0.get_discount_overlaps()
  }

  /// Delegates index-time field normalization to the wrapped similarity,
  /// preserving its norm encoding. A change to that encoding requires reindexing.
  fn compute_norm(&self, state: &FieldInvertState) -> Result<i64> {
    self.0.compute_norm(state)
  }

  /// Type-erased scorer holding the wrapped implementation's query statistics.
  type SimScorer = BoxSimScorer;

  /// Builds a scorer using the supplied boost and collection and term
  /// statistics, such as document frequency and average field length.
  fn scorer(
    &self,
    boost: f32,
    collection_stats: &CollectionStatistics,
    term_stats: &[TermStatistics],
  ) -> Result<BoxSimScorer> {
    Ok(Box::new(self.0.scorer(
      boost,
      collection_stats,
      term_stats,
    )?))
  }
}

/// Uses raw term frequency with unit IDF and length normalization for tests that omit frequencies.
#[derive(Clone, Default)]
pub struct SimpleSimilarity1;

pub fn new_simple_similarity1() -> TFIDFSimilarity {
  let v = TFIDFSubEnum::custom(SimpleSimilarity1);
  TFIDFSimilarity::new(v)
}

impl TFIDFSimilarityBase for SimpleSimilarity1 {
  fn tf(&self, freq: f32) -> f32 {
    freq
  }

  fn idf_explain(
    &self,
    _collection_stats: &CollectionStatistics,
    _term_stats: &TermStatistics,
  ) -> Explanation {
    Explanation::match_(1.0f32, "Inexplicable".to_string(), vec![])
  }

  fn idf(&self, _doc_freq: i64, _doc_count: i64) -> f32 {
    1.0f32
  }

  fn length_norm(&self, _length: i32) -> f32 {
    1.0f32
  }
}

/// Uses raw term frequency and a constant IDF explanation even for multi-term inputs.
#[derive(Clone)]
pub struct SimpleSimilarity;

pub fn new_simple_similarity() -> TFIDFSimilarity {
  let v = TFIDFSubEnum::custom(SimpleSimilarity);
  TFIDFSimilarity::new(v)
}

impl TFIDFSimilarityBase for SimpleSimilarity {
  fn tf(&self, freq: f32) -> f32 {
    freq
  }

  fn idf_explain(
    &self,
    collection_stats: &CollectionStatistics,
    term_stats: &TermStatistics,
  ) -> Explanation {
    idf_explain(self, collection_stats, term_stats)
  }

  fn idf_explain_from_multi_ts(
    &self,
    _collection_stats: &CollectionStatistics,
    _term_stats: &[TermStatistics],
  ) -> Explanation {
    Explanation::match_no_details(1.0f32, "Inexplicable")
  }

  fn idf(&self, _doc_freq: i64, _doc_count: i64) -> f32 {
    1f32
  }

  fn length_norm(&self, _length: i32) -> f32 {
    1f32
  }
}

/// Isolates disjunction scoring by giving all positive frequencies the same
/// weight and fixing IDF and length normalization at one. Based on the
/// ranking test in <https://issues.apache.org/jira/browse/LUCENE-323>.
#[derive(Clone, Default)]
pub struct TestSimilarity;

pub fn new_test_similarity() -> TFIDFSimilarity {
  let v = TFIDFSubEnum::custom(TestSimilarity);
  TFIDFSimilarity::new(v)
}

impl TFIDFSimilarityBase for TestSimilarity {
  fn tf(&self, freq: f32) -> f32 {
    if freq > 0.0 { 1.0 } else { 0.0 }
  }

  fn idf_explain(
    &self,
    collection_stats: &CollectionStatistics,
    term_stats: &TermStatistics,
  ) -> Explanation {
    idf_explain(self, collection_stats, term_stats)
  }

  fn idf(&self, _doc_freq: i64, _doc_count: i64) -> f32 {
    1f32
  }

  fn length_norm(&self, _length: i32) -> f32 {
    // Ignore field length when comparing disjunction scores.
    1f32
  }
}
