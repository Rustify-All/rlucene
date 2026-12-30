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
use crate::core::index::{BytesRef, term::Term};
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Collection-wide scoring statistics for one term. The term is shared in an
/// `Arc`. [`Self::get_term`], equality and hashing use its bytes, ignoring the
/// field name. Both counts are `i64` and can include deleted documents that
/// have yet to be merged away. Convert to `f64` before fractional arithmetic.
///
/// - `doc_freq` counts documents containing the term at least once. See
///   [`TermsEnum::doc_freq`](crate::core::index::terms_enum::TermsEnum::doc_freq).
/// - `total_term_freq` counts occurrences across those documents. See
///   [`TermsEnum::total_term_freq`](crate::core::index::terms_enum::TermsEnum::total_term_freq).
///
/// Construction checks `0 < doc_freq <= total_term_freq`. For an indexed term,
/// the caller should also ensure that the counts do not exceed the field’s
/// [`sum of document frequencies`](crate::core::search::collection_statistics::CollectionStatistics::get_sum_doc_freq)
/// and [`sum of total term frequencies`](crate::core::search::collection_statistics::CollectionStatistics::get_sum_total_term_freq),
/// respectively. The constructor has no collection statistics to check these bounds.
#[derive(Debug)]
pub struct TermStatistics {
  term: Arc<Term>,
  doc_freq: i64,
  total_term_freq: i64,
}

/// Converts a term or shared term into an `Arc<Term>`. Bare term bytes are
/// wrapped in a term with an empty field name.
pub trait IntoTermStatisticsTerm {
  fn into_term_statistics_term(self) -> Arc<Term>;
}

impl<T> IntoTermStatisticsTerm for T
where
  T: Into<Arc<Term>>,
{
  fn into_term_statistics_term(self) -> Arc<Term> {
    self.into()
  }
}

impl IntoTermStatisticsTerm for BytesRef<Vec<u8>> {
  fn into_term_statistics_term(self) -> Arc<Term> {
    Arc::new(Term::new("", self))
  }
}

impl TermStatistics {
  /// Creates statistics for `term`. Returns an error if either count is
  /// nonpositive or the total frequency is less than the document frequency.
  pub fn new<T>(term: T, doc_freq: i64, total_term_freq: i64) -> Result<Self>
  where
    T: IntoTermStatisticsTerm,
  {
    let term = term.into_term_statistics_term();
    // TODO: Also check these bounds against collection statistics before using them for scoring.
    if doc_freq <= 0 {
      return Err(LuceneError::illegal_argument(format!(
        "docFreq must be positive, docFreq: {doc_freq}"
      )));
    }
    if total_term_freq <= 0 {
      return Err(LuceneError::illegal_argument(format!(
        "totalTermFreq must be positive, totalTermFreq: {total_term_freq}"
      )));
    }
    if total_term_freq < doc_freq {
      return Err(LuceneError::illegal_argument(format!(
        "totalTermFreq must be at least docFreq, totalTermFreq: {total_term_freq}, docFreq: {doc_freq}"
      )));
    }
    Ok(TermStatistics {
      term,
      doc_freq,
      total_term_freq,
    })
  }

  pub fn get_term(&self) -> &BytesRef<Vec<u8>> {
    self.term.bytes()
  }

  pub fn get_doc_freq(&self) -> i64 {
    self.doc_freq
  }

  pub fn get_total_term_freq(&self) -> i64 {
    self.total_term_freq
  }
}

impl PartialEq for TermStatistics {
  fn eq(&self, other: &Self) -> bool {
    self.term.bytes() == other.term.bytes()
      && self.doc_freq == other.doc_freq
      && self.total_term_freq == other.total_term_freq
  }
}

impl Eq for TermStatistics {}

impl Hash for TermStatistics {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.term.bytes().hash(state);
    self.doc_freq.hash(state);
    self.total_term_freq.hash(state);
  }
}

impl Display for TermStatistics {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "TermStatistics[term={}, docFreq={}, totalTermFreq={}]",
      self.term.bytes(),
      self.doc_freq,
      self.total_term_freq
    )
  }
}
