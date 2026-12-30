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

use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::index::bytes_ref::BytesRefValue;
use crate::core::index::field_infos;
use crate::core::index::fields::Fields;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::indexable_field::IndexableField;
use crate::core::index::stored_fields::StoredFields;
use crate::core::index::term::Term;
use crate::core::index::term_vectors::TermVectors;
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::query::Query;
use crate::core::search::similarities_impl::classic_similarity;
use crate::core::search::similarities_impl::tf_idf_similarity::TFIDFSimilarity;
use crate::core::search::term_query::TermQuery;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::io_utils::IOUtils;
use crate::core::util::priority_queue::{Compare, PriorityQueue};
use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Maximum tokens parsed per source field value when no term vector is available.
///
/// See [`MoreLikeThis::get_max_num_tokens_parsed`].
pub const DEFAULT_MAX_NUM_TOKENS_PARSED: i32 = 5000;
/// Terms with a lower frequency in the source document are ignored.
///
/// See [`MoreLikeThis::get_min_term_freq`] and [`MoreLikeThis::set_min_term_freq`].
pub const DEFAULT_MIN_TERM_FREQ: i32 = 2;
/// Terms occurring in fewer indexed documents are ignored.
///
/// See [`MoreLikeThis::get_min_doc_freq`] and [`MoreLikeThis::set_min_doc_freq`].
pub const DEFAULT_MIN_DOC_FREQ: i32 = 5;
/// Terms occurring in more indexed documents are ignored.
///
/// See [`MoreLikeThis::get_max_doc_freq`], [`MoreLikeThis::set_max_doc_freq`], and
/// [`MoreLikeThis::set_max_doc_freq_pct`].
pub const DEFAULT_MAX_DOC_FREQ: i32 = i32::MAX;
/// Whether to boost the query terms according to their scores.
///
/// See [`MoreLikeThis::is_boost`] and [`MoreLikeThis::set_boost`].
pub const DEFAULT_BOOST: bool = false;
/// Fields selected by default. Pass `None` to [`MoreLikeThis::set_field_names`] to
/// look up the indexed fields at runtime when building a query from a document.
pub const DEFAULT_FIELD_NAMES: [&str; 1] = ["contents"];
/// Minimum word length. Zero disables the lower length bound.
///
/// See [`MoreLikeThis::get_min_word_len`] and [`MoreLikeThis::set_min_word_len`].
pub const DEFAULT_MIN_WORD_LENGTH: i32 = 0;
/// Maximum word length. Zero disables the upper length bound.
///
/// See [`MoreLikeThis::get_max_word_len`] and [`MoreLikeThis::set_max_word_len`].
pub const DEFAULT_MAX_WORD_LENGTH: i32 = 0;
/// Default stop words. `None` disables the stop-word filter in `MoreLikeThis`.
///
/// See [`MoreLikeThis::set_stop_words`] and [`MoreLikeThis::get_stop_words`].
pub const DEFAULT_STOP_WORDS: Option<HashSet<String>> = None;
/// Maximum number of terms selected for a query.
///
/// See [`MoreLikeThis::get_max_query_terms`], [`MoreLikeThis::set_max_query_terms`], and
/// [`get_max_clause_count`](crate::core::search::index_searcher::get_max_clause_count).
pub const DEFAULT_MAX_QUERY_TERMS: i32 = 25;

// Store each word's frequency in its field map and update the count in place.
type FieldTermFrequencies = HashMap<String, HashMap<String, i32>>;

/// Builds a query for documents similar to an indexed document or to source text.
///
/// # Term selection
///
/// Doug Cutting's original proposal starts from term frequency (TF) in the
/// source and inverse document frequency (IDF) in the index. Retokenizing one
/// document to measure TF is usually quick. Looking up
/// [`IndexReader::doc_freq`] for every distinct term can be slow, so filters
/// reduce the number of lookups. Requiring two or three source occurrences can
/// already remove many candidates. Since rare terms often have more characters,
/// a minimum length of six or seven can help find terms with high IDF. With
/// these settings, about ten or fewer terms can often characterize a document.
///
/// These heuristics favor a responsive "more like this" button on a search
/// results page. Optimizing the last bit of precision and recall for a TREC
/// competition has different tradeoffs. The proposal suggested accepting a
/// reader or string together with an analyzer and making the frequency and
/// length thresholds configurable.
///
/// The highest-scoring terms become optional clauses in a Boolean query. Term
/// vectors supply source frequencies when available. Otherwise, an analyzer
/// tokenizes the source text.
///
/// # Initial usage
///
/// Set up an index reader and searcher, create a `MoreLikeThis`, and obtain
/// the text of the source document. Use [`Self::like_readers`] to generate a
/// query from that text, or [`Self::like`] to use an indexed document ID.
/// No analyzer is set by default. Pass a borrowed analyzer to each method
/// that tokenizes source text. Term vectors and pre-tokenized terms need
/// no analyzer.
///
/// ```no_run
/// # use rlucene::core::analysis::analyzer::Analyzer;
/// use rlucene::core::analysis::reader::ReaderEnum;
/// use rlucene::core::index::index_reader::IndexReader;
/// # use rlucene::core::index::index_reader::IndexReaderContextType;
/// use rlucene::core::search::index_searcher::IndexSearcher;
/// # use rlucene::core::util::error::lucene_error::Result;
/// use rlucene::queries::mlt::more_like_this::MoreLikeThis;
///
/// # fn find_matches<R, A>(reader: R, analyzer: &A, source_text: String) -> Result<()>
/// # where
/// #   R: IndexReader + Clone + 'static,
/// #   A: Analyzer,
/// #   IndexReaderContextType<R>: 'static,
/// #   IndexSearcher<IndexReaderContextType<R>>: Sync,
/// # {
/// let searcher = IndexSearcher::new(reader.clone().get_context()?)?;
/// let mlt = MoreLikeThis::new(reader);
/// let query = mlt.like_readers("contents", [ReaderEnum::from(source_text)], Some(analyzer))?;
/// let top_docs = searcher.search(query, 10)?;
/// # let _ = top_docs;
/// # Ok(())
/// # }
/// ```
///
/// When iterating through the hits, skip the source document if it is already
/// indexed. It is expected to match its own similarity query.
///
/// # Tuning
///
/// When generating a query from a document, use [`Self::set_field_names`] to
/// compare multiple fields such as body and title. The size of the index and
/// the length and composition of the documents determine which settings work
/// best.
///
/// - [`Self::set_min_term_freq`]
/// - [`Self::set_min_doc_freq`]
/// - [`Self::set_max_doc_freq`]
/// - [`Self::set_max_doc_freq_pct`]
/// - [`Self::set_min_word_len`]
/// - [`Self::set_max_word_len`]
/// - [`Self::set_max_query_terms`]
/// - [`Self::set_max_num_tokens_parsed`]
/// - [`Self::set_stop_words`]
///
/// # History
///
/// On 29 February 2004, Mark Harwood added the stored-text fallback for source
/// documents without term vectors. He fixed the term-vector path so it counts
/// the recorded frequency for each term and field instead of a single
/// occurrence. He also moved the shared filters to `is_noise_word` and added
/// a tokenization limit for fields without term vectors.
pub struct MoreLikeThis<R: IndexReader, Owner = R> {
  /// Current set of stop words, when configured.
  stop_words: Option<HashSet<String>>,
  /// Lower bound on a term's frequency in the source document.
  min_term_freq: i32,
  /// Lower bound on the number of indexed documents containing a term.
  min_doc_freq: i32,
  /// Upper bound on the number of indexed documents containing a term.
  max_doc_freq: i32,
  /// Whether to boost query terms based on their scores.
  boost: bool,
  /// Fields to analyze when the source is a document.
  field_names: Option<Vec<String>>,
  /// Maximum tokens parsed per source field value without a term vector.
  max_num_tokens_parsed: i32,
  /// Lower bound on word length.
  min_word_len: i32,
  /// Upper bound on word length.
  max_word_len: i32,
  /// Upper bound on the number of terms selected for the query.
  max_query_terms: i32,
  /// Similarity used for IDF calculations. The default is ClassicSimilarity.
  similarity: TFIDFSimilarity,
  /// Index reader used to load source terms and collect index statistics.
  reader: Owner,
  /// Factor used when boosting query terms.
  boost_factor: f32,
  reader_type: PhantomData<fn() -> R>,
}

impl<R: IndexReader, Owner: Borrow<R>> MoreLikeThis<R, Owner> {
  /// Returns the factor applied when boosting query terms.
  ///
  /// See [`Self::set_boost_factor`].
  pub fn get_boost_factor(&self) -> f32 {
    self.boost_factor
  }

  /// Sets the factor applied when boosting query terms.
  ///
  /// See [`Self::get_boost_factor`].
  pub fn set_boost_factor(&mut self, boost_factor: f32) {
    self.boost_factor = boost_factor;
  }
}

impl<R: IndexReader> MoreLikeThis<R> {
  /// Creates a generator that uses the reader and ClassicSimilarity's IDF.
  pub fn new(reader: R) -> Self {
    Self::with_similarity(reader, classic_similarity::new())
  }

  /// Creates a generator with the supplied index reader and TF-IDF similarity.
  pub fn with_similarity(reader: R, similarity: TFIDFSimilarity) -> Self {
    Self::with_reader(reader, similarity)
  }
}

impl<'a, R: IndexReader> MoreLikeThis<R, &'a R> {
  /// Borrows the searcher's reader while rewriting a `MoreLikeThisQuery`.
  pub(crate) fn with_borrowed_reader(reader: &'a R) -> Self {
    Self::with_reader(reader, classic_similarity::new())
  }
}

impl<R: IndexReader, Owner: Borrow<R>> MoreLikeThis<R, Owner> {
  fn with_reader(reader: Owner, similarity: TFIDFSimilarity) -> Self {
    Self {
      stop_words: DEFAULT_STOP_WORDS,
      min_term_freq: DEFAULT_MIN_TERM_FREQ,
      min_doc_freq: DEFAULT_MIN_DOC_FREQ,
      max_doc_freq: DEFAULT_MAX_DOC_FREQ,
      boost: DEFAULT_BOOST,
      field_names: Some(DEFAULT_FIELD_NAMES.map(str::to_owned).into()),
      max_num_tokens_parsed: DEFAULT_MAX_NUM_TOKENS_PARSED,
      min_word_len: DEFAULT_MIN_WORD_LENGTH,
      max_word_len: DEFAULT_MAX_WORD_LENGTH,
      max_query_terms: DEFAULT_MAX_QUERY_TERMS,
      similarity,
      reader,
      boost_factor: 1.0,
      reader_type: PhantomData,
    }
  }

  /// Returns the TF-IDF similarity used for inverse document frequency.
  pub fn get_similarity(&self) -> &TFIDFSimilarity {
    &self.similarity
  }

  /// Sets the TF-IDF similarity used for inverse document frequency.
  pub fn set_similarity(&mut self, similarity: TFIDFSimilarity) {
    self.similarity = similarity;
  }

  /// Returns the frequency below which source terms are ignored.
  ///
  /// The default is [`DEFAULT_MIN_TERM_FREQ`].
  pub fn get_min_term_freq(&self) -> i32 {
    self.min_term_freq
  }

  /// Sets the frequency below which source terms are ignored.
  pub fn set_min_term_freq(&mut self, min_term_freq: i32) {
    self.min_term_freq = min_term_freq;
  }

  /// Returns the minimum number of indexed documents a term must occur in.
  ///
  /// The default is [`DEFAULT_MIN_DOC_FREQ`].
  pub fn get_min_doc_freq(&self) -> i32 {
    self.min_doc_freq
  }

  /// Ignores terms occurring in fewer than `min_doc_freq` documents when
  /// selecting query terms. A nonpositive threshold disables this lower bound.
  pub fn set_min_doc_freq(&mut self, min_doc_freq: i32) {
    self.min_doc_freq = min_doc_freq;
  }

  /// Returns the maximum number of indexed documents a term may occur in.
  ///
  /// Terms occurring in more documents are ignored. The default is
  /// [`DEFAULT_MAX_DOC_FREQ`].
  pub fn get_max_doc_freq(&self) -> i32 {
    self.max_doc_freq
  }

  /// Sets the maximum number of indexed documents a term may occur in and
  /// still be considered relevant.
  pub fn set_max_doc_freq(&mut self, max_freq: i32) {
    self.max_doc_freq = max_freq;
  }

  /// Ignores terms that occur in more than `max_percentage` percent of all
  /// documents. Supply a percentage from 0 to 100.
  ///
  /// The calculation uses [`IndexReader::max_doc`], which includes deleted
  /// documents, and passes the cutoff to [`Self::set_max_doc_freq`]. Both
  /// setters therefore update the same setting.
  pub fn set_max_doc_freq_pct(&mut self, max_percentage: i32) -> Result<()> {
    let cutoff = i64::from(max_percentage) * i64::from(self.reader.borrow().max_doc()?) / 100;
    self.set_max_doc_freq(
      i32::try_from(cutoff)
        .map_err(|_| LuceneError::number_overflow("maximum document frequency exceeds i32"))?,
    );
    Ok(())
  }

  /// Returns whether query terms are boosted according to their scores.
  ///
  /// See [`DEFAULT_BOOST`] and [`Self::set_boost`].
  pub fn is_boost(&self) -> bool {
    self.boost
  }

  /// Pass `true` to boost query terms according to their scores or `false`
  /// to leave their boosts unchanged.
  ///
  /// See [`Self::is_boost`].
  pub fn set_boost(&mut self, boost: bool) {
    self.boost = boost;
  }

  /// Returns the fields selected for a query generated from a document.
  ///
  /// The defaults are [`DEFAULT_FIELD_NAMES`].
  pub fn get_field_names(&self) -> Option<&[String]> {
    self.field_names.as_deref()
  }

  /// Selects the fields used to generate a query from a document. Pass
  /// `None` to discover the indexed fields from the reader at runtime.
  pub fn set_field_names(&mut self, field_names: Option<Vec<String>>) {
    self.field_names = field_names;
  }

  /// Returns the minimum word length in UTF-16 code units. Words shorter than
  /// this length are ignored. Zero disables the lower bound.
  ///
  /// The default is [`DEFAULT_MIN_WORD_LENGTH`].
  pub fn get_min_word_len(&self) -> i32 {
    self.min_word_len
  }

  /// Sets the minimum word length in UTF-16 code units. Zero disables the
  /// lower bound.
  pub fn set_min_word_len(&mut self, min_word_len: i32) {
    self.min_word_len = min_word_len;
  }

  /// Returns the maximum word length in UTF-16 code units. Words longer than
  /// this length are ignored. Zero disables the upper bound.
  ///
  /// The default is [`DEFAULT_MAX_WORD_LENGTH`].
  pub fn get_max_word_len(&self) -> i32 {
    self.max_word_len
  }

  /// Sets the maximum word length in UTF-16 code units. Zero disables the
  /// upper bound.
  pub fn set_max_word_len(&mut self, max_word_len: i32) {
    self.max_word_len = max_word_len;
  }

  /// Sets the words to exclude as uninformative for document similarity, even
  /// when the analyzer emits them. Pass `None` to disable this filter.
  ///
  /// See [`Self::get_stop_words`].
  pub fn set_stop_words(&mut self, stop_words: Option<HashSet<String>>) {
    self.stop_words = stop_words;
  }

  /// Returns the current stop words, if configured.
  ///
  /// See [`Self::set_stop_words`].
  pub fn get_stop_words(&self) -> Option<&HashSet<String>> {
    self.stop_words.as_ref()
  }

  /// Returns the maximum number of terms included in any generated query.
  ///
  /// The default is [`DEFAULT_MAX_QUERY_TERMS`].
  pub fn get_max_query_terms(&self) -> i32 {
    self.max_query_terms
  }

  /// Sets the maximum number of terms included in any generated query.
  pub fn set_max_query_terms(&mut self, max_query_terms: i32) {
    self.max_query_terms = max_query_terms;
  }

  /// Returns the maximum number of tokens parsed per source field value
  /// without a term vector.
  ///
  /// See [`DEFAULT_MAX_NUM_TOKENS_PARSED`].
  pub fn get_max_num_tokens_parsed(&self) -> i32 {
    self.max_num_tokens_parsed
  }

  /// Sets the maximum number of tokens parsed per source field value without
  /// a term vector.
  pub fn set_max_num_tokens_parsed(&mut self, max_num_tokens_parsed: i32) {
    self.max_num_tokens_parsed = max_num_tokens_parsed;
  }

  /// Builds a query for documents similar to the indexed document with ID
  /// `doc_num`.
  ///
  /// The analyzer is used only to tokenize stored text for a field without a
  /// term vector. If the source can be read entirely from term vectors, pass
  /// `None` and specify the analyzer type, as in `mlt.like::<StandardAnalyzer>(doc_num, None)`.
  pub fn like<A: Analyzer>(&mut self, doc_num: i32, analyzer: Option<&A>) -> Result<Query>
  where
    R: Clone,
  {
    if self.field_names.is_none() {
      // Discover the indexed fields when no explicit field list was provided.
      let fields = field_infos::get_indexed_fields(self.reader.borrow().clone())?;
      self.field_names = Some(fields.into_iter().collect());
    }
    self.create_query(self.retrieve_terms(doc_num, analyzer)?)
  }

  /// Builds a similarity query from the document with values already
  /// extracted for the selected fields. Each present value is converted to
  /// text and tokenized with the supplied analyzer. `None` values are skipped.
  pub fn like_filtered_document<V, A>(
    &mut self,
    filtered_document: &HashMap<String, Vec<Option<V>>>,
    analyzer: Option<&A>,
  ) -> Result<Query>
  where
    R: Clone,
    V: ToString,
    A: Analyzer,
  {
    if self.field_names.is_none() {
      // Discover the indexed fields when no explicit field list was provided.
      let fields = field_infos::get_indexed_fields(self.reader.borrow().clone())?;
      self.field_names = Some(fields.into_iter().collect());
    }
    self.create_query(self.retrieve_terms_from_document(filtered_document, analyzer)?)
  }

  /// Builds a similarity query from text readers for `field_name`.
  ///
  /// Supply one reader per value to handle fields with multiple values. An
  /// analyzer is required when a reader is supplied.
  pub fn like_readers<I, A>(
    &self,
    field_name: &str,
    readers: I,
    analyzer: Option<&A>,
  ) -> Result<Query>
  where
    I: IntoIterator<Item = ReaderEnum>,
    A: Analyzer,
  {
    let mut per_field_term_frequencies = HashMap::new();
    for reader in readers {
      self.add_term_frequencies_from_reader(
        reader,
        &mut per_field_term_frequencies,
        field_name,
        analyzer,
      )?;
    }
    self.create_query(self.create_queue(&per_field_term_frequencies)?)
  }

  /// Builds a similarity query from the terms of one already tokenized field value.
  ///
  /// Each entry counts as one token toward the parse limit, including filtered terms.
  pub(crate) fn like_terms(&self, field_name: &str, terms: &[String]) -> Result<Query> {
    let mut per_field_term_frequencies = FieldTermFrequencies::new();
    let term_frequencies = per_field_term_frequencies
      .entry(field_name.to_owned())
      .or_default();
    let max_tokens = self.max_num_tokens_parsed.max(0) as usize;
    for term in terms.iter().take(max_tokens) {
      if self.is_noise_word(term) {
        continue;
      }
      let count = term_frequencies.entry(term.clone()).or_default();
      *count = count.wrapping_add(1);
    }
    self.create_query(self.create_queue(&per_field_term_frequencies)?)
  }

  /// Builds the Boolean query from the retained terms as optional clauses.
  fn create_query(&self, mut queue: FreqQ) -> Result<Query> {
    let mut query = Builder::new();
    let mut best_score = -1.0;
    while let Some(score_term) = queue.pop()? {
      let mut term_query: Query =
        TermQuery::new(Term::from_text(&score_term.top_field, &score_term.word)).into();
      if self.boost {
        // The min-heap's first pop supplies the lowest retained score
        // as the initial boost denominator.
        if best_score == -1.0 {
          best_score = score_term.score;
        }
        term_query = BoostQuery::new(
          term_query,
          self.boost_factor * score_term.score / best_score,
        )?
        .into();
      }
      if let Err(error) = query.add(term_query, Occur::Should) {
        if matches!(error.kind(), LuceneErrorKind::TooManyClauses(_)) {
          // Keep the clauses already added when the Boolean query reaches its limit.
          break;
        }
        return Err(error);
      }
    }
    Ok(query.build().into())
  }

  /// Builds a priority queue ordered by TF × IDF from each field's map of words
  /// to frequencies in the source document.
  fn create_queue(&self, per_field_term_frequencies: &FieldTermFrequencies) -> Result<FreqQ> {
    // Source words and their frequencies have already been collected.
    let limit = usize::try_from(self.max_query_terms)
      .map_err(|_| LuceneError::illegal_argument("max query terms must be non-negative"))?
      .min(self.get_terms_count(per_field_term_frequencies));
    // Rank words across fields in one bounded queue, keeping the lowest retained score at the
    // top.
    let mut queue = PriorityQueue::new(limit, ScoreTermOrder)?;
    let reader = self.reader.borrow();
    for (field_name, per_word_term_frequencies) in per_field_term_frequencies {
      let mut num_docs = reader.get_doc_count(field_name)?;
      if num_docs == -1 {
        num_docs = reader.num_docs()?;
      }
      for (word, &tf) in per_word_term_frequencies {
        // Skip words that occur too few times in the source.
        if self.min_term_freq > 0 && tf < self.min_term_freq {
          continue;
        }
        let doc_freq = reader.doc_freq(&Term::from_text(field_name, word))?;
        // Skip words that occur in too few indexed documents.
        if self.min_doc_freq > 0 && doc_freq < self.min_doc_freq {
          continue;
        }
        // Skip words that occur in too many indexed documents.
        if doc_freq > self.max_doc_freq {
          continue;
        }
        // A source term can be absent from the index, possibly after an update.
        if doc_freq == 0 {
          continue;
        }
        let idf = self
          .similarity
          .idf(i64::from(doc_freq), i64::from(num_docs));
        let score = tf as f32 * idf;
        if queue.size() < limit {
          // Add the candidate while there is space in the queue.
          queue.add(ScoreTerm::new(word, field_name, score))?;
        } else {
          // Replace the weakest retained candidate only for a higher score.
          // Map iteration order determines which tied terms survive the cutoff.
          let term = queue
            .top_mut()
            .ok_or_else(|| LuceneError::illegal_state("no score term at the top of the queue"))?;
          if term.score < score {
            // Update the smallest entry in place and restore the heap order.
            term.update(word, field_name, score);
            queue.update_top()?;
          }
        }
      }
    }
    Ok(queue)
  }

  /// Counts distinct term and field pairs in the source frequencies.
  fn get_terms_count(&self, per_field_term_frequencies: &FieldTermFrequencies) -> usize {
    per_field_term_frequencies.values().map(HashMap::len).sum()
  }

  /// Describes the parameters that control the generated query.
  pub fn describe_params(&self) -> Result<String> {
    let field_names = self
      .field_names
      .as_deref()
      .ok_or_else(|| LuceneError::illegal_state("fields have not been resolved from the reader"))?;
    Ok(format!(
      concat!(
        "\tmaxQueryTerms  : {}\n",
        "\tminWordLen     : {}\n",
        "\tmaxWordLen     : {}\n",
        "\tfieldNames     : {}\n",
        "\tboost          : {}\n",
        "\tminTermFreq    : {}\n",
        "\tminDocFreq     : {}\n",
      ),
      self.max_query_terms,
      self.min_word_len,
      self.max_word_len,
      field_names.join(", "),
      self.boost,
      self.min_term_freq,
      self.min_doc_freq,
    ))
  }

  /// Finds query terms in the selected fields of the indexed document with
  /// ID `doc_num`.
  fn retrieve_terms<A: Analyzer>(&self, doc_num: i32, analyzer: Option<&A>) -> Result<FreqQ> {
    let mut field_term_frequencies = HashMap::new();
    let reader = self.reader.borrow();
    let mut term_vectors = reader.term_vectors()?;
    let field_names = self
      .field_names
      .as_deref()
      .ok_or_else(|| LuceneError::illegal_state("fields have not been resolved from the reader"))?;
    for field_name in field_names {
      let vector = match term_vectors.get(doc_num)? {
        Some(vectors) => vectors.terms(field_name)?,
        None => None,
      };
      if let Some(vector) = vector {
        self.add_term_frequencies_from_vector(&mut field_term_frequencies, &vector, field_name)?;
      } else {
        // Reanalyze stored values when the field has no term vector.
        let document = reader.stored_fields()?.document(doc_num)?;
        for field in document.get_fields_with_name(field_name) {
          if let Some(string_value) = field.string_value()? {
            self.add_term_frequencies_from_reader(
              ReaderEnum::from(string_value.as_ref()),
              &mut field_term_frequencies,
              field_name,
              analyzer,
            )?;
          }
        }
      }
    }
    self.create_queue(&field_term_frequencies)
  }

  /// Finds query terms in the supplied values of the selected fields.
  fn retrieve_terms_from_document<V: ToString, A: Analyzer>(
    &self,
    field_values: &HashMap<String, Vec<Option<V>>>,
    analyzer: Option<&A>,
  ) -> Result<FreqQ> {
    let mut field_term_frequencies = HashMap::new();
    let field_names = self
      .field_names
      .as_deref()
      .ok_or_else(|| LuceneError::illegal_state("fields have not been resolved from the reader"))?;
    for field_name in field_names {
      let Some(values) = field_values.get(field_name) else {
        continue;
      };
      for value in values.iter().flatten() {
        self.add_term_frequencies_from_reader(
          ReaderEnum::from(value.to_string()),
          &mut field_term_frequencies,
          field_name,
          analyzer,
        )?;
      }
    }
    self.create_queue(&field_term_frequencies)
  }

  /// Adds terms and their recorded frequencies from one document field.
  ///
  /// The vector supplies terms and frequencies for `field_name`.
  /// `field_term_frequencies` collects the counts separately for each field.
  fn add_term_frequencies_from_vector<T: Terms>(
    &self,
    field_term_frequencies: &mut FieldTermFrequencies,
    vector: &T,
    field_name: &str,
  ) -> Result<()> {
    let term_frequencies = field_term_frequencies
      .entry(field_name.to_owned())
      .or_default();
    let mut terms = vector.iterator()?;
    loop {
      // Decode the term bytes as UTF-8 before applying the word filters.
      let term = terms
        .next()?
        .map(|text| text.utf8_to_string().map(str::to_owned))
        .transpose()?;
      let Some(term) = term else {
        break;
      };
      if self.is_noise_word(&term) {
        continue;
      }
      let frequency = terms.total_term_freq()? as i32;
      // Add the recorded frequency to the accumulated count.
      let count = term_frequencies.entry(term).or_default();
      *count = count.wrapping_add(frequency);
    }
    Ok(())
  }

  /// Tokenizes the source text from `reader` and adds its term frequencies
  /// to `per_field_term_frequencies`.
  ///
  /// The analyzer receives `field_name` so it can apply field-specific rules.
  fn add_term_frequencies_from_reader<A: Analyzer>(
    &self,
    reader: ReaderEnum,
    per_field_term_frequencies: &mut FieldTermFrequencies,
    field_name: &str,
    analyzer: Option<&A>,
  ) -> Result<()> {
    let analyzer = analyzer.ok_or_else(|| {
      LuceneError::unsupported_operation(
        "To use MoreLikeThis without term vectors, you must provide an Analyzer",
      )
    })?;
    let term_frequencies = per_field_term_frequencies
      .entry(field_name.to_owned())
      .or_default();
    let mut stream = analyzer.token_stream(field_name, reader)?;
    let result = catch_unwind(AssertUnwindSafe(|| {
      let mut token_count = 0i32;
      // Use the analyzer's term and custom frequency attributes when supplied.
      stream
        .get_attribute_source_mut()
        .ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::TermFrequency]);
      stream.reset()?;
      // Count every token against the parse limit, including noise words that will be skipped.
      while stream.increment_token()? {
        let attributes = stream.get_attribute_source();
        let (length, buffer) = attributes.char_term_buffer()?;
        let word: String = buffer[..length].iter().collect();
        token_count = token_count.wrapping_add(1);
        if token_count > self.max_num_tokens_parsed {
          break;
        }
        if self.is_noise_word(&word) {
          continue;
        }
        let frequency = attributes.get_term_frequency()?;
        // Add the token's frequency to the accumulated count.
        let count = term_frequencies.entry(word).or_default();
        *count = count.wrapping_add(frequency);
      }
      stream.end()
    }));
    // Always close the stream. If processing and closing both fail, preserve
    // the processing error as the primary failure.
    let close_result = catch_unwind(AssertUnwindSafe(|| stream.close()));
    IOUtils::use_or_suppress_caught_result(result, close_result)
  }

  /// Returns `true` to ignore the term and `false` to consider it further.
  ///
  /// Compare its length in UTF-16 code units and check the configured stop words.
  fn is_noise_word(&self, term: &str) -> bool {
    let len = term.encode_utf16().count();
    if self.min_word_len > 0 && len < self.min_word_len as usize {
      return true;
    }
    if self.max_word_len > 0 && len > self.max_word_len as usize {
      return true;
    }
    self
      .stop_words
      .as_ref()
      .is_some_and(|words| words.contains(term))
  }

  /// Finds the highest-scoring terms in the document text supplied by `reader`.
  ///
  /// `field_name` is passed to the analyzer. The queue retains up to
  /// [`Self::get_max_query_terms`] entries, each with the word, its field,
  /// and its score. Popping the queue yields the lowest retained score first.
  ///
  /// For troubleshooting, inspect the IDF, index document frequency and
  /// source term frequency as the queue is built. Use
  /// [`Self::retrieve_interesting_terms_from_reader`] to obtain the words alone.
  fn retrieve_terms_from_reader<A: Analyzer>(
    &self,
    reader: ReaderEnum,
    field_name: &str,
    analyzer: Option<&A>,
  ) -> Result<FreqQ> {
    let mut per_field_term_frequencies = HashMap::new();
    self.add_term_frequencies_from_reader(
      reader,
      &mut per_field_term_frequencies,
      field_name,
      analyzer,
    )?;
    self.create_queue(&per_field_term_frequencies)
  }

  /// Returns the selected words from an indexed document, starting with the
  /// lowest retained score.
  ///
  /// As with [`Self::like`], the analyzer is needed only for stored text.
  /// See also [`Self::retrieve_interesting_terms_from_reader`].
  pub fn retrieve_interesting_terms<A: Analyzer>(
    &self,
    doc_num: i32,
    analyzer: Option<&A>,
  ) -> Result<Vec<String>> {
    let mut remaining = usize::try_from(self.max_query_terms)
      .map_err(|_| LuceneError::illegal_argument("max query terms must be non-negative"))?;
    let mut terms = Vec::with_capacity(remaining);
    let mut queue = self.retrieve_terms(doc_num, analyzer)?;
    // Return only the retained words, up to the configured term limit.
    while let Some(score_term) = queue.pop()? {
      if remaining == 0 {
        break;
      }
      remaining -= 1;
      // Only the word is of interest here. Discard the field and score.
      terms.push(score_term.word);
    }
    Ok(terms)
  }

  /// Returns the most interesting words from the source text in `reader`.
  ///
  /// Supply an analyzer for field-specific analysis of `field_name`. The
  /// result starts with the lowest retained score and contains at most the
  /// number of words set by [`Self::set_max_query_terms`].
  pub fn retrieve_interesting_terms_from_reader<A: Analyzer>(
    &self,
    reader: ReaderEnum,
    field_name: &str,
    analyzer: Option<&A>,
  ) -> Result<Vec<String>> {
    let mut remaining = usize::try_from(self.max_query_terms)
      .map_err(|_| LuceneError::illegal_argument("max query terms must be non-negative"))?;
    let mut terms = Vec::with_capacity(remaining);
    let mut queue = self.retrieve_terms_from_reader(reader, field_name, analyzer)?;
    // Return only the retained words, up to the configured term limit.
    while let Some(score_term) = queue.pop()? {
      if remaining == 0 {
        break;
      }
      remaining -= 1;
      // Only the word is of interest here. Discard the field and score.
      terms.push(score_term.word);
    }
    Ok(terms)
  }
}

/// Priority queue that puts the lowest retained word score at the top.
type FreqQ = PriorityQueue<ScoreTerm, ScoreTermOrder>;

/// Compares entries by score alone.
struct ScoreTermOrder;

impl Compare<ScoreTerm> for ScoreTermOrder {
  fn less_than(&self, left: &ScoreTerm, right: &ScoreTerm) -> Result<bool> {
    Ok(left.score < right.score)
  }
}

/// A retained word, its field, and its score.
struct ScoreTerm {
  word: String,
  top_field: String,
  score: f32,
}

impl ScoreTerm {
  /// Copies the word and field into a new queue entry.
  fn new(word: &str, top_field: &str, score: f32) -> Self {
    Self {
      word: word.to_owned(),
      top_field: top_field.to_owned(),
      score,
    }
  }

  /// Replaces the contents in place when a higher-scoring term takes this slot.
  fn update(&mut self, word: &str, top_field: &str, score: f32) {
    self.word.clear();
    self.word.push_str(word);
    self.top_field.clear();
    self.top_field.push_str(top_field);
    self.score = score;
  }
}
