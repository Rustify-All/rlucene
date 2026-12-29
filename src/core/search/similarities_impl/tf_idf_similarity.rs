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
#![allow(rustdoc::invalid_html_tags)]

use crate::core::search::collection_statistics::CollectionStatistics;
use crate::core::search::explanation::Explanation;
use crate::core::search::similarities_impl::classic_similarity::ClassicSimilarity;
use crate::core::search::similarities_impl::similarities::{SimScorer, Similarity};
use crate::core::search::term_statistics::TermStatistics;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::small_float::SmallFloat;
use std::fmt::{Display, Formatter};
use std::sync::{Arc, LazyLock};

/// Caches the decoded field length for every possible norm byte.
static LENGTH_TABLE: LazyLock<[i32; 256]> = LazyLock::new(|| {
  let mut table = [0i32; 256];
  for (i, slot) in table.iter_mut().enumerate() {
    *slot = expect_invariant!(
      SmallFloat::byte4_to_int(i as u8),
      "every u8 value is valid for the TF-IDF length decoding table"
    );
  }
  table
});
/// Implements vector space scoring with term frequency and inverse document frequency.
///
/// This scoring API exposes components that can be customized through [`TFIDFSimilarityBase`].
/// [Introduction to Information Retrieval, Chapter 6] describes the underlying retrieval model.
///
/// Lucene combines the [Boolean model], which selects matching documents, with the
/// [Vector Space Model] (VSM), which scores them. VSM represents documents and queries as weighted
/// vectors, with one dimension per distinct index term. Lucene uses [TF-IDF] weights. For term
/// `t` in document or query `x`, `tf(t, x)` varies with the number of occurrences of `t` in `x`.
/// The inverse document frequency `idf(t)` gives greater weight to terms found in fewer documents.
///
/// # Vector space score
///
/// The VSM score of document `d` for query `q` is the [cosine similarity] of their weighted
/// vectors `V(q)` and `V(d)`:
///
/// ```text
/// cosine_similarity(q, d) = dot(V(q), V(d)) / (|V(q)| * |V(d)|)
/// ```
///
/// Here, `dot(V(q), V(d))` is their [dot product], and `|V(q)|` and `|V(d)|` are their
/// [Euclidean norms]. Dividing each vector by its norm yields a unit vector, so the same score
/// can be expressed as the dot product of the normalized vectors.
///
/// # Conceptual score
///
/// Lucene's historical derivation refines the VSM score for search quality and usability:
///
/// - Normalizing a document vector to unit length removes its length information. This may be
///   appropriate for a document made by repeating a paragraph ten times, especially when the
///   paragraph consists of distinct terms. Length may still matter when the document has no
///   repeated paragraphs. The derivation uses a different length factor, `doc_len_norm(d)`,
///   which can leave the document vector larger than unit length.
/// - Index-time boosts could assign more importance to certain documents through `doc_boost(d)`.
/// - Each query term applies to a particular field. Length normalization is per field, and the
///   historical model allowed individual field boosts as well as document boosts. When a field
///   was added more than once to a document, the boosts of the separate additions were multiplied.
/// - Boosts can be specified at search time for queries, subqueries, and terms. The contribution
///   of each term to a document's score is multiplied by its boost.
/// - Some multi-term queries can match documents that contain only a subset of their terms.
///
/// With a single field and one query-level boost, the conceptual formula is:
///
/// ```text
/// score(q, d) = query_boost(q) * dot(V(q), V(d)) / |V(q)|
///               * doc_len_norm(d) * doc_boost(d)
/// ```
///
/// The formula simplifies a fielded model whose boosts are often applied per query term.
/// Some of its components can be computed before scoring documents:
///
/// - The query and term boosts are known when the search starts.
/// - The query norm `|V(q)|` is the same for all documents scored by that query. Dividing by it
///   leaves the ordering unchanged for a fixed query and makes scores more comparable across
///   queries. For example, clustering can use `d1` and `d2` as queries and compare the score of
///   a third document `d3` for both queries.
/// - In the historical model, the document length factor and document boost were known at
///   indexing time. Their product was stored as the field norm. In the formula below,
///   `norm(t, d)` refers to the norm of the field associated with `t` in `d`.
///
/// # Historical scoring formula
///
/// The historical Lucene documentation uses the following per-term expression, which expands
/// the weighted dot product and combines the field-length and document-boost factors:
///
/// ```text
/// score(q, d) = sum over t in q of (tf(t, d) * idf(t)^2 * term_boost(t) * norm(t, d))
/// ```
///
/// - `tf(t, d)` is a function of the number of occurrences of `t` in `d`. Query-side frequency
///   is taken to be 1. If the same term occurs twice in a query, two clauses for it can retain
///   both contributions, although this does extra scoring work.
/// - `idf(t)` increases as document frequency decreases, so rarer terms contribute more. It is
///   squared in this expression because the weight appears in both the query and document vectors.
/// - `term_boost(t)` is the search-time boost of a query term. When a boolean query represents
///   terms as separate [`TermQuery`](crate::core::search::term_query::TermQuery) clauses, a term's
///   boost is available on its [`BoostQuery`](crate::core::search::boost_query::BoostQuery) wrapper
///   through [`BoostQuery::get_boost`](crate::core::search::boost_query::BoostQuery::get_boost).
/// - `norm(t, d)` represents the field-specific normalization. The length factor gives shorter
///   fields more weight.
///
/// # Scoring implementation
///
/// [`TFIDFScorer`] precomputes `query_weight = boost * idf` for the
/// query and uses a norm table based on the stored field length. The scorer uses one IDF factor.
/// When it receives multiple term statistics, the default [`TFIDFSimilarityBase::idf_explain_from_multi_ts`]
/// sums their IDFs before computing the weight.
///
/// ```text
/// score(freq, encoded_norm) = tf(freq) * query_weight * norm_table[encoded_norm & 0xff]
/// ```
///
/// The default TF-IDF components in [`ClassicSimilarity`] are:
///
/// - [`ClassicSimilarity::tf`] computes `sqrt(freq)`, giving more weight to repeated occurrences.
/// - [`ClassicSimilarity::idf`] computes `1 + ln((doc_count + 1) / (doc_freq + 1))`.
///   `doc_freq` counts documents containing the term. `doc_count` counts documents with the field.
/// - [`ClassicSimilarity::length_norm`] computes `1 / sqrt(length)` from the decoded field length.
///   Shorter fields therefore contribute more to the score.
/// - [`BoostQuery`](crate::core::search::boost_query::BoostQuery) applies a search-time boost to a query or subquery.
///
/// See also [`IndexWriter::add_document_with_similarity`](crate::core::index::index_writer::IndexWriter::add_document_with_similarity)
/// and [`IndexSearcher::set_similarity`](crate::core::search::index_searcher::IndexSearcher::set_similarity).
///
/// [Boolean model]: http://en.wikipedia.org/wiki/Standard_Boolean_model
/// [Vector Space Model]: http://en.wikipedia.org/wiki/Vector_Space_Model
/// [TF-IDF]: http://en.wikipedia.org/wiki/Tfidf
/// [Introduction to Information Retrieval, Chapter 6]: http://nlp.stanford.edu/IR-book/html/htmledition/queries-as-vectors-1.html
/// [cosine similarity]: http://en.wikipedia.org/wiki/Cosine_similarity
/// [dot product]: http://en.wikipedia.org/wiki/Dot_product
/// [Euclidean norms]: http://en.wikipedia.org/wiki/Euclidean_norm#Euclidean_norm
#[derive(Clone)]
pub struct TFIDFSimilarity {
  sub: TFIDFSubEnum,
  discount_overlaps: bool,
}
impl TFIDFSimilarity {
  pub fn new(sub: TFIDFSubEnum) -> Self {
    Self {
      sub,
      discount_overlaps: true,
    }
  }
  pub fn with_discount_overlaps(sub: TFIDFSubEnum, discount_overlaps: bool) -> Self {
    Self {
      sub,
      discount_overlaps,
    }
  }

  /// Computes the score factor based on the term frequency in a document.
  pub fn tf(&self, freq: f32) -> f32 {
    self.sub.tf(freq)
  }

  /// Computes the inverse document frequency for a term in a field.
  /// See [`TFIDFSimilarityBase::idf`] for the inputs and scoring contract.
  pub fn idf(&self, doc_freq: i64, doc_count: i64) -> f32 {
    self.sub.idf(doc_freq, doc_count)
  }
}

impl Display for TFIDFSimilarity {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>(),)
  }
}

impl Similarity for TFIDFSimilarity {
  fn as_tfidf(&self, _field: &str) -> Option<TFIDFSimilarity> {
    Some(self.clone())
  }

  fn get_discount_overlaps(&self) -> bool {
    self.discount_overlaps
  }

  type SimScorer = TFIDFScorer;

  fn scorer(
    &self,
    boost: f32,
    collection_stats: &CollectionStatistics,
    term_stats: &[TermStatistics],
  ) -> Result<Self::SimScorer> {
    let idf = if term_stats.len() == 1 {
      self.sub.idf_explain(collection_stats, &term_stats[0])
    } else {
      self
        .sub
        .idf_explain_from_multi_ts(collection_stats, term_stats)
    };

    let mut norm_table = Vec::with_capacity(LENGTH_TABLE.len());
    norm_table.push(0.0);
    norm_table.extend(
      LENGTH_TABLE[1..]
        .iter()
        .map(|&length| self.sub.length_norm(length)),
    );
    norm_table[0] = 1f32 / norm_table[255];

    TFIDFScorer::new(boost, idf, norm_table, self.sub.clone())
  }
}

/// Scores documents using TF-IDF. Inverse document frequency is the only
/// collection statistic required by this model. The scorer also retains the
/// query boost and a lookup table for decoding norms.
pub struct TFIDFScorer {
  /// Inverse document frequency and its explanation.
  idf: Explanation,
  boost: f32,
  query_weight: f32,
  pub(crate) norm_table: Box<[f32]>,
  base: TFIDFSubEnum,
}
impl TFIDFScorer {
  pub fn new(
    boost: f32,
    idf: Explanation,
    norm_table: Vec<f32>,
    base: TFIDFSubEnum,
  ) -> Result<Self> {
    let idf_value = idf
      .value
      .to_f32()
      .ok_or_else(|| LuceneError::illegal_argument(format!("invalid idf#value: {}", idf.value)))?;

    let query_weight = boost * idf_value;

    Ok(Self {
      idf,
      boost,
      query_weight,
      norm_table: norm_table.into_boxed_slice(),
      base,
    })
  }
  fn explain_score(
    &self,
    freq: Explanation,
    encoded_norm: i64,
    norm_table: &[f32],
  ) -> Result<Explanation> {
    let mut subs = Vec::new();

    if self.boost != 1.0 {
      subs.push(Explanation::match_no_details(self.boost, "boost"));
    }

    subs.push(self.idf.clone());
    let freq_value = freq
      .value
      .to_f32()
      .ok_or_else(|| LuceneError::illegal_argument(format!("invalid idf#value: {}", freq.value)))?;
    let value = self.base.tf(freq_value);
    let tf = Explanation::match_(
      value,
      format!("tf(freq={}), with freq of:", freq_value),
      vec![freq],
    );

    let tf_value = tf.value.to_f32().ok_or_else(|| {
      LuceneError::illegal_argument(format!("invalid idf#value: {}", tf.get_details()[0].value))
    })?;
    subs.push(tf);

    let idx = (encoded_norm & 0xFF) as usize;
    let norm = norm_table[idx];

    let field_norm = Explanation::match_no_details(norm, "fieldNorm");
    subs.push(field_norm);

    let score = self.query_weight * tf_value * norm;
    Ok(Explanation::match_(
      score,
      format!("score(freq={}), product of:", freq_value),
      subs,
    ))
  }
}
impl SimScorer for TFIDFScorer {
  fn score(&self, freq: f32, norm: i64) -> f32 {
    // Apply the query weight to term frequency before normalizing for field length.
    let raw = self.base.tf(freq) * self.query_weight;
    let norm_value = self.norm_table[(norm & 0xFF) as usize];
    raw * norm_value
  }

  fn explain(&self, freq: Explanation, norm: i64) -> Result<Explanation> {
    self.explain_score(freq, norm, &self.norm_table)
  }
}
#[derive(Clone)]
pub enum TFIDFSubEnum {
  Classic(ClassicSimilarity),
  Custom(Arc<dyn TFIDFSimilarityBase + Send + Sync>),
}
impl TFIDFSubEnum {
  pub fn custom<T>(similarity: T) -> Self
  where
    T: TFIDFSimilarityBase + Send + Sync + 'static,
  {
    Self::Custom(Arc::new(similarity))
  }
}
impl TFIDFSimilarityBase for TFIDFSubEnum {
  fn tf(&self, freq: f32) -> f32 {
    match self {
      TFIDFSubEnum::Classic(classic) => classic.tf(freq),
      TFIDFSubEnum::Custom(custom) => custom.tf(freq),
    }
  }

  fn idf_explain(
    &self,
    collection_stats: &CollectionStatistics,
    term_stats: &TermStatistics,
  ) -> Explanation {
    match self {
      TFIDFSubEnum::Classic(classic) => classic.idf_explain(collection_stats, term_stats),
      TFIDFSubEnum::Custom(custom) => custom.idf_explain(collection_stats, term_stats),
    }
  }

  fn idf_explain_from_multi_ts(
    &self,
    collection_stats: &CollectionStatistics,
    term_stats: &[TermStatistics],
  ) -> Explanation {
    match self {
      TFIDFSubEnum::Classic(classic) => {
        classic.idf_explain_from_multi_ts(collection_stats, term_stats)
      },
      TFIDFSubEnum::Custom(custom) => {
        custom.idf_explain_from_multi_ts(collection_stats, term_stats)
      },
    }
  }

  fn idf(&self, doc_freq: i64, doc_count: i64) -> f32 {
    match self {
      TFIDFSubEnum::Classic(classic) => classic.idf(doc_freq, doc_count),
      TFIDFSubEnum::Custom(custom) => custom.idf(doc_freq, doc_count),
    }
  }

  fn length_norm(&self, length: i32) -> f32 {
    match self {
      TFIDFSubEnum::Classic(classic) => classic.length_norm(length),
      TFIDFSubEnum::Custom(custom) => custom.length_norm(length),
    }
  }
}
pub trait TFIDFSimilarityBase {
  /// Computes a score factor based on a term or phrase's frequency in a document. This value is
  /// multiplied by the [`Self::idf`] factor for each term in the query and these products
  /// are then summed to form the initial score for a document.
  ///
  /// Terms and phrases repeated in a document indicate the topic of the document, so
  /// implementations of this method usually return larger values when `freq` is large,
  /// and smaller values when `freq` is small.
  ///
  /// # Arguments
  ///
  /// * `freq` - the frequency of a term within a document
  ///
  /// # Returns
  ///
  /// A score factor based on a term's within-document frequency
  fn tf(&self, freq: f32) -> f32;
  /// Computes a score factor for a simple term and returns an explanation for that score factor.
  ///
  /// The default implementation uses:
  ///
  /// ```text
  /// idf(doc_freq, doc_count)
  /// ```
  ///
  /// Note that [`CollectionStatistics::get_doc_count`] is used instead of
  /// `IndexReader::num_docs()` because also [`TermStatistics::get_doc_freq`] is used,
  /// and when the latter is inaccurate, so is [`CollectionStatistics::get_doc_count`],
  /// and in the same direction. In addition, [`CollectionStatistics::get_doc_count`]
  /// does not skew when fields are sparse.
  ///
  /// # Arguments
  ///
  /// * `collection_stats` - collection-level statistics
  /// * `term_stats` - term-level statistics for the term
  ///
  /// # Returns
  ///
  /// An [`Explanation`] that includes both an idf score factor and an explanation
  /// for the term.
  fn idf_explain(
    &self,
    collection_stats: &CollectionStatistics,
    term_stats: &TermStatistics,
  ) -> Explanation {
    let df = term_stats.get_doc_freq();
    let doc_count = collection_stats.get_doc_count();
    let idf = self.idf(df, doc_count);

    Explanation::match_(
      idf,
      "idf(doc_freq, doc_count)",
      vec![
        Explanation::match_no_details(df, "doc_freq, number of documents containing term"),
        Explanation::match_no_details(doc_count, "doc_count, total number of documents with field"),
      ],
    )
  }
  /// Computes a score factor for a phrase.
  ///
  /// The default implementation sums the idf factor for each term in the phrase.
  ///
  /// # Arguments
  ///
  /// * `collection_stats` - collection-level statistics
  /// * `term_stats` - term-level statistics for the terms in the phrase
  ///
  /// # Returns
  ///
  /// An [`Explanation`] that includes both an idf score factor for the phrase
  /// and an explanation for each term.
  fn idf_explain_from_multi_ts(
    &self,
    collection_stats: &CollectionStatistics,
    term_stats: &[TermStatistics],
  ) -> Explanation {
    let mut idf = 0f64;
    let mut subs = Vec::with_capacity(term_stats.len());

    for stat in term_stats {
      let idf_explain = self.idf_explain(collection_stats, stat);
      let v = match idf_explain.value.to_f32() {
        Some(v) => v,
        None => {
          return Explanation::error_explanation(format!(
            "idf value {} can not convert to f32",
            idf_explain.value
          ));
        },
      };
      // Accumulate IDFs in f64, then round the combined value to f32.
      idf += v as f64;
      subs.push(idf_explain);
    }
    Explanation::match_(idf as f32, "idf(), sum of:", subs)
  }
  /// Computes a score factor based on a term's document frequency (the number of documents which
  /// contain the term). This value is multiplied by the [`Self::tf`] factor for each term in
  /// the query and these products are then summed to form the initial score for a document.
  ///
  /// Terms that occur in fewer documents are better indicators of topic, so implementations of
  /// this method usually return larger values for rare terms, and smaller values for common terms.
  ///
  /// # Arguments
  ///
  /// * `doc_freq` - the number of documents which contain the term
  /// * `doc_count` - the total number of documents in the collection
  ///
  /// # Returns
  ///
  /// A score factor based on the term's document frequency.
  fn idf(&self, doc_freq: i64, doc_count: i64) -> f32;
  /// Compute an index-time normalization value for this field instance.
  ///
  /// # Arguments
  ///
  /// * `length` - the number of terms in the field, optionally
  ///   [`Similarity::get_discount_overlaps`] discounting overlaps
  ///
  /// # Returns
  ///
  /// A length normalization value.
  fn length_norm(&self, length: i32) -> f32;
}
