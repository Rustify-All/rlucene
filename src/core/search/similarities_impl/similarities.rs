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
/// to allow your implementation to set a per-document normalization value. This norm byte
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
  /// Resolves the TF-IDF similarity used to compute inverse document frequency for a field.
  /// Per-field wrappers delegate to the similarity selected for this field.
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
  /// Computes the normalization value for a field at index-time.
  ///
  /// The default implementation uses [`SmallFloat::int_to_byte4`] to encode the number of terms
  /// into a single byte.
  ///
  /// **Warning:** The default implementation is used by Lucene's supplied similarity implementations,
  /// allowing you to swap in a different [`Similarity`] at runtime without reindexing. If you
  /// provide a different implementation, you **must** reindex documents for the change to take effect.
  ///
  /// Matches in longer fields generally contribute less to the score. For
  /// `IndexOptions::Docs`, the default norm encodes the number of unique terms.
  /// Other fields use the token count, discounting overlaps if configured.
  ///
  /// For a given term-document frequency, greater unsigned norms must produce scores that are
  /// lower or equal. That is, for two encoded norms `n1` and `n2` (treated as unsigned) where
  /// `n1 > n2`, it must hold that:
  /// ```text
  /// SimScorer::score(freq, n1) <= SimScorer::score(freq, n2)
  /// ```
  /// for any valid `freq`.
  ///
  /// `0` is not a legal norm value; `1` produces the highest possible scores.
  ///
  /// # Experimental
  ///
  /// This API is experimental and may change in future releases.
  ///
  /// # Arguments
  ///
  /// - `state`: accumulated state of term processing for this field (`FieldInvertState`).
  ///
  /// # Returns
  ///
  /// The default encoding sign-extends the norm byte from `i8` to `i64`.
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

  /// Explains the score for a document. Takes ownership of `freq`, which
  /// describes how the sloppy term frequency was computed. Pass the encoded
  /// norm from [`Similarity::compute_norm`] or `1` when norms are disabled.
  /// The default implementation reports the score and frequency. Models can
  /// provide more detail about the factors in their formula.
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
