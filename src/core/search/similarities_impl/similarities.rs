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
use crate::core::index::index_options::IndexOptions;
use crate::core::search::collection_statistics::CollectionStatistics;
use crate::core::search::explanation::Explanation;
use crate::core::search::similarities_impl::tf_idf_similarity::TFIDFSimilarity;
use crate::core::search::term_statistics::TermStatistics;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::small_float::SmallFloat;
use std::fmt::Display;
use std::sync::Arc;

/// Experimental low-level scoring API for implementing a retrieval model.
///
/// For adjustments to an existing model, first consider tuning
/// [`BM25Similarity`](super::bm25_similarity::BM25Similarity).
/// A custom scorer can retain the statistics it needs and expose its
/// parameters through the model's [`Display`] implementation.
///
/// Similarity determines how Lucene weights terms at both indexing-time and query-time.
///
/// ## Indexing Time
///
/// At indexing time, the indexer calls
/// [`compute_norm(field_state: &FieldInvertState)`](Self::compute_norm)
/// to allow your implementation to set a per-document normalization value. This encoded value
/// is later accessible via
/// [`LeafReader::get_norm_values`](crate::core::index::leaf_reader::LeafReader::get_norm_values).
/// Lucene makes no assumption about its contents, but it’s most commonly used for length
/// normalization. Implementations should carefully choose how to encode this value—Lucene’s
/// default uses [`SmallFloat`] to pack length norms into a single byte, but other schemes
/// may be appropriate for your model.
///
/// Many scoring formulas require average document length, which you can compute via
/// [`CollectionStatistics::get_sum_total_term_freq`] and [`CollectionStatistics::get_doc_count`].
///
/// Additional, field-custom scoring factors can be stored in named
/// [`NumericDocValuesField`](crate::core::document::numeric_doc_values_field::NumericDocValuesField)s and accessed at query time via
/// [`LeafReader::get_numeric_doc_values`](crate::core::index::leaf_reader::LeafReader::get_numeric_doc_values), though such logic should live
/// outside of this trait (e.g. in a `FunctionScoreQuery`).
///
/// Instead of using index-time boosts (folded into the norm byte or DocValues) for
/// constant per-field boosts, you can simply expose a constant boost parameter `c`
/// in your implementation and use [`PerFieldSimilarityWrapper`](crate::core::search::similarities_impl::per_field_similarity_wrapper::PerFieldSimilarityWrapper) to return
/// different [`Similarity`] instances per field name.
///
/// ## Query time
///
/// 1. [`Self::scorer`] receives the boost and raw collection and term
///    statistics once. Compute collection-wide quantities such as inverse
///    document frequency and average field length without additional I/O.
///    The associated [`Self::SimScorer`] can store any needed statistics.
/// 2. [`SimScorer::score`] computes the score of each matching document
///    from its term frequency and encoded norm.
///
/// ## Explanations
///
/// [`IndexSearcher::explain`](crate::core::search::index_searcher::IndexSearcher::explain)
/// requests an explanation for a document. The query passes the frequency
/// explanation and encoded norm to [`SimScorer::explain`].
///
/// Use a compatible model when
/// [indexing](crate::core::index::index_writer::IndexWriter::add_document_with_similarity)
/// and [searching](crate::core::search::index_searcher::IndexSearcher::set_similarity).
pub trait Similarity: Display + Send + Sync + 'static {
  /// Returns a TF-IDF model for this field if available. The default returns
  /// `None`. Per-field implementations can delegate to their selected model.
  fn as_tfidf(&self, _field: &str) -> Option<TFIDFSimilarity> {
    None
  }

  /// Returns `true` if overlap tokens (tokens with a position increment of `0`) are
  /// discounted from the document’s length. Synonyms often overlap this way.
  /// Changing this setting affects [`Self::compute_norm`] at indexing time,
  /// so reindex existing documents for the change to take effect.
  fn get_discount_overlaps(&self) -> bool {
    true
  }
  /// Computes a field’s norm at indexing time from its [`FieldInvertState`].
  /// For `IndexOptions::Docs`, encode the number of distinct terms. Otherwise use
  /// the token count, subtracting overlaps when [`Self::get_discount_overlaps`] is
  /// enabled. [`SmallFloat::int_to_byte4`] packs the count into a byte which is
  /// sign-extended through `i8` to `i64`. Longer fields generally score lower.
  ///
  /// The built-in models share this encoding. Switching between compatible
  /// models can reuse existing norms. Reindex to apply a different encoding to
  /// documents already in the index.
  ///
  /// The indexing chain stores zero for a field with no indexed tokens and rejects
  /// a zero norm for a nonempty field. For scoring a match, one is the most
  /// favorable norm. For any valid frequency and norms with `n1 > n2` in unsigned
  /// order, the scorer must satisfy
  ///
  /// ```text
  /// SimScorer::score(freq, n1) <= SimScorer::score(freq, n2)
  /// ```
  ///
  /// This API is experimental.
  fn compute_norm(&self, state: &FieldInvertState) -> Result<i64> {
    let num_terms = if state.get_index_options() == IndexOptions::Docs {
      state.get_unique_term_count()
    } else if self.get_discount_overlaps() {
      state.get_length() - state.num_overlap()
    } else {
      state.get_length()
    };
    Ok(SmallFloat::int_to_byte4(num_terms)? as i8 as i64)
  }

  type SimScorer: SimScorer + Send + Sync + 'static;
  /// Computes any collection-level weight (e.g., IDF, average document length, etc.) needed
  /// for scoring a query.
  ///
  /// # Arguments
  ///
  /// - `boost`: A multiplicative factor to apply to the produced scores (`f32`).
  /// - `collection_stats`: Collection-level statistics, such as the total number of tokens
  ///   and document counts (`&CollectionStatistics`).
  /// - `term_stats`: Term-level statistics, such as document frequency and total term frequency
  ///   for each query term (`&[TermStatistics]`).
  ///
  /// # Returns
  ///
  /// A [`Self::SimScorer`] containing the statistics needed to score the query.
  fn scorer(
    &self,
    boost: f32,
    collection_stats: &CollectionStatistics,
    term_stats: &[TermStatistics],
  ) -> Result<Self::SimScorer>;
}
pub type DynSimScorer = dyn SimScorer + Send + Sync;
pub type BoxSimScorer = Box<DynSimScorer>;
pub type SimilaritySimScorer<
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> = <SIM as Similarity>::SimScorer;
impl<T: ?Sized + Similarity> Similarity for Box<T> {
  fn as_tfidf(&self, field: &str) -> Option<TFIDFSimilarity> {
    (**self).as_tfidf(field)
  }

  fn get_discount_overlaps(&self) -> bool {
    (**self).get_discount_overlaps()
  }

  fn compute_norm(&self, state: &FieldInvertState) -> Result<i64> {
    (**self).compute_norm(state)
  }

  type SimScorer = T::SimScorer;

  fn scorer(
    &self,
    boost: f32,
    collection_stats: &CollectionStatistics,
    term_stats: &[TermStatistics],
  ) -> Result<Self::SimScorer> {
    (**self).scorer(boost, collection_stats, term_stats)
  }
}

/// Scores documents using the query's collection-wide weights.
///
/// Implement this trait for the scorer returned by [`Similarity::scorer`].
/// It can store, for example, inverse document frequency and average field length.
pub trait SimScorer {
  /// Scores a single document.
  ///
  /// `freq` is the document's sloppy term frequency and must be finite and
  /// positive. `norm` is the encoded `i64` returned by [`Similarity::compute_norm`],
  /// or `1` when norms are disabled. It must never be zero.
  ///
  /// # Scoring Guarantees
  ///
  /// - Scores must not decrease when `freq` increases. That is, if `freq1 > freq2`, then
  ///   `score(freq1, norm) >= score(freq2, norm)` for any valid `norm`.
  /// - Scores must not increase when the unsigned `norm` increases. That is, for two norms
  ///   `n1` and `n2` (treated as unsigned) with `n1 > n2`, it must hold that
  ///   `score(freq, n1) <= score(freq, n2)` for any valid `freq`.
  /// - Consequently, the maximum possible score is bound by `score(f32::MAX, 1)`.
  ///
  fn score(&self, freq: f32, norm: i64) -> f32;

  /// Explains a document’s score using the supplied frequency explanation and the
  /// encoded norm, or one when norms are disabled. The default converts the frequency
  /// to `f32`, scores it and includes it in the description without retaining the
  /// input as a child. Models can provide more detailed explanations.
  fn explain(&self, freq: Explanation, norm: i64) -> Result<Explanation> {
    let freq_value = freq.get_value().to_f32().ok_or_else(|| {
      LuceneError::illegal_argument(format!("cannot convert to f32: {}", freq.get_value()))
    })?;
    let value = self.score(freq_value, norm);
    let description = format!("score(freq={}), with freq of:", freq.get_value());
    Ok(Explanation::match_no_details(value, description))
  }
}
impl<T> SimScorer for Arc<T>
where
  T: SimScorer,
{
  fn score(&self, freq: f32, norm: i64) -> f32 {
    (**self).score(freq, norm)
  }

  fn explain(&self, freq: Explanation, norm: i64) -> Result<Explanation> {
    (**self).explain(freq, norm)
  }
}
impl<T> SimScorer for &T
where
  T: SimScorer,
{
  fn score(&self, freq: f32, norm: i64) -> f32 {
    (**self).score(freq, norm)
  }

  fn explain(&self, freq: Explanation, norm: i64) -> Result<Explanation> {
    (**self).explain(freq, norm)
  }
}

macro_rules! either_sim_scorer {
    ($vis:vis $name:ident { $( $Variant:ident : $T:ident ),+ $(,)? }) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> SimScorer for $name<$( $T ),+>
        where
            $( $T: SimScorer ),+
        {
            fn score(&self, freq: f32, norm: i64) -> f32 {
                match self {
                    $( Self::$Variant(inner) => inner.score(freq, norm), )+
                }
            }

            fn explain(&self, freq: Explanation, norm: i64) -> Result<Explanation> {
                match self {
                    $( Self::$Variant(inner) => inner.explain(freq, norm), )+
                }
            }
        }
    };
}
either_sim_scorer!(pub SimScorerEnum2 { A: A, B: B});

impl<T> Similarity for Arc<T>
where
  T: Similarity,
{
  fn as_tfidf(&self, field: &str) -> Option<TFIDFSimilarity> {
    (**self).as_tfidf(field)
  }

  fn get_discount_overlaps(&self) -> bool {
    (**self).get_discount_overlaps()
  }

  fn compute_norm(&self, state: &FieldInvertState) -> Result<i64> {
    (**self).compute_norm(state)
  }

  type SimScorer = T::SimScorer;

  fn scorer(
    &self,
    boost: f32,
    collection_stats: &CollectionStatistics,
    term_stats: &[TermStatistics],
  ) -> Result<Self::SimScorer> {
    (**self).scorer(boost, collection_stats, term_stats)
  }
}
impl<T> Similarity for &'static T
where
  T: Similarity,
{
  fn as_tfidf(&self, field: &str) -> Option<TFIDFSimilarity> {
    (**self).as_tfidf(field)
  }

  fn get_discount_overlaps(&self) -> bool {
    (**self).get_discount_overlaps()
  }

  fn compute_norm(&self, state: &FieldInvertState) -> Result<i64> {
    (**self).compute_norm(state)
  }

  type SimScorer = T::SimScorer;

  fn scorer(
    &self,
    boost: f32,
    collection_stats: &CollectionStatistics,
    term_stats: &[TermStatistics],
  ) -> Result<Self::SimScorer> {
    (**self).scorer(boost, collection_stats, term_stats)
  }
}
impl<T: ?Sized + SimScorer> SimScorer for Box<T> {
  fn score(&self, freq: f32, norm: i64) -> f32 {
    (**self).score(freq, norm)
  }

  fn explain(&self, freq: Explanation, norm: i64) -> Result<Explanation> {
    (**self).explain(freq, norm)
  }
}
