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
use crate::core::search::collection_statistics::CollectionStatistics;
use crate::core::search::explanation::Explanation;
use crate::core::search::similarities_impl::tf_idf_similarity::{
  TFIDFSimilarity, TFIDFSimilarityBase, TFIDFSubEnum,
};
use crate::core::search::term_statistics::TermStatistics;
/// Lucene’s classic TF-IDF components. [`new`] wraps them in a [`TFIDFSimilarity`].
/// The default searcher uses [`BM25Similarity`](crate::core::search::similarities_impl::bm25_similarity::BM25Similarity).
#[derive(Clone)]
pub struct ClassicSimilarity;
pub fn new() -> TFIDFSimilarity {
  let v = TFIDFSubEnum::Classic(ClassicSimilarity);
  TFIDFSimilarity::new(v)
}
pub fn with_discount_overlaps(discount_overlaps: bool) -> TFIDFSimilarity {
  let v = TFIDFSubEnum::Classic(ClassicSimilarity);
  TFIDFSimilarity::with_discount_overlaps(v, discount_overlaps)
}
impl TFIDFSimilarityBase for ClassicSimilarity {
  /// Computes term frequency weight as `sqrt(freq)`.
  fn tf(&self, freq: f32) -> f32 {
    freq.sqrt()
  }

  fn idf_explain(
    &self,
    collection_stats: &CollectionStatistics,
    term_stats: &TermStatistics,
  ) -> Explanation {
    idf_explain(self, collection_stats, term_stats)
  }

  /// Computes `ln((doc_count + 1) / (doc_freq + 1)) + 1`.
  fn idf(&self, doc_freq: i64, doc_count: i64) -> f32 {
    // Apply the wrapping i64 increments before converting the counts to f64.
    ((doc_count.wrapping_add(1) as f64 / doc_freq.wrapping_add(1) as f64).ln() + 1.0) as f32
  }

  /// Computes `1 / sqrt(num_terms)` from a decoded field length when the scorer
  /// builds its normalization table.
  fn length_norm(&self, num_terms: i32) -> f32 {
    (1.0f64 / (num_terms as f64).sqrt()) as f32
  }
}
pub fn idf_explain<T>(
  s: &T,
  collection_stats: &CollectionStatistics,
  term_stats: &TermStatistics,
) -> Explanation
where
  T: TFIDFSimilarityBase,
{
  let df = term_stats.get_doc_freq();
  let doc_count = collection_stats.get_doc_count();
  let idf = s.idf(df, doc_count);

  Explanation::match_(
    idf,
    "idf, computed as log((docCount+1)/(docFreq+1)) + 1 from:",
    vec![
      Explanation::match_(df, "docFreq, number of documents containing term", vec![]),
      Explanation::match_(
        doc_count,
        "docCount, total number of documents with field",
        vec![],
      ),
    ],
  )
}
