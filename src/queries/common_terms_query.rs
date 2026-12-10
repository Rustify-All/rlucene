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

use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::match_no_docs_query::MatchNoDocsQuery;
use crate::core::search::query::{Query, QueryBase, QueryRef, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::term_query::TermQuery;
use crate::core::util::accountable::Accountable;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use std::any::TypeId;
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Splits terms supplied through [`Self::add`] into a required low-frequency
/// subquery and an optional high-frequency subquery. When both are present,
/// the high-frequency subquery runs only where the required subquery matches.
/// Common terms such as stop words often add little to a score on their own,
/// so restricting their evaluation can speed up queries with both kinds of terms.
///
/// Terms are classified using actual document frequencies, so the same query
/// can adapt to different indexes without a predefined stop-word list. When
/// only high-frequency terms remain and their minimum number of matching
/// clauses is zero, those terms are rewritten as a conjunction.
#[derive(Clone)]
pub struct CommonTermsQuery {
  id: Identity,
  // TODO Consider supporting combinations such as disjunction-max, as proposed
  // in the Java implementation.
  terms: Arc<Vec<Term>>,
  max_term_frequency: f32,
  low_freq_occur: Occur,
  high_freq_occur: Occur,
  low_freq_boost: f32,
  high_freq_boost: f32,
  low_freq_min_nr_should_match: f32,
  high_freq_min_nr_should_match: f32,
}

impl CommonTermsQuery {
  /// Creates a query using `high_freq_occur` and `low_freq_occur` for its
  /// respective term groups. A `max_term_frequency` in `[0, 1)` is multiplied
  /// by the index's maximum document count and rounded up. A threshold of at
  /// least one is an absolute document frequency. A term at the threshold
  /// remains in the low-frequency group.
  ///
  /// # Errors
  ///
  /// Returns an illegal argument error if either occurrence is [`Occur::MustNot`].
  pub fn new(
    high_freq_occur: Occur,
    low_freq_occur: Occur,
    max_term_frequency: f32,
  ) -> Result<Self> {
    if high_freq_occur == Occur::MustNot {
      return Err(LuceneError::illegal_argument(
        "highFreqOccur should be MUST or SHOULD but was MUST_NOT",
      ));
    }
    if low_freq_occur == Occur::MustNot {
      return Err(LuceneError::illegal_argument(
        "lowFreqOccur should be MUST or SHOULD but was MUST_NOT",
      ));
    }
    Ok(Self {
      id: Identity::new(),
      terms: Arc::new(Vec::new()),
      max_term_frequency,
      low_freq_occur,
      high_freq_occur,
      low_freq_boost: 1.0,
      high_freq_boost: 1.0,
      low_freq_min_nr_should_match: 0.0,
      high_freq_min_nr_should_match: 0.0,
    })
  }

  /// Adds a term to the query.
  pub fn add(&mut self, term: Term) {
    Arc::make_mut(&mut self.terms).push(term);
  }

  // The test-only callback models Java's testExtend override at term construction.
  pub(crate) fn rewrite_query<IRC, SIM>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    #[cfg(test)] rewrite_term_query: fn(TermQuery) -> Result<Query>,
  ) -> Result<Query>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let reader = searcher.get_index_reader();
    if self.terms.is_empty() {
      return Ok(MatchNoDocsQuery::with_reason("CommonTermsQuery with no terms").into());
    } else if self.terms.len() == 1 {
      let query = Self::new_term_query(self.terms[0].clone(), None);
      #[cfg(test)]
      return rewrite_term_query(query);
      #[cfg(not(test))]
      return Ok(query.into());
    }
    let leaves = searcher.get_leaf_contexts()?;
    let max_doc = reader.max_doc()?;
    let mut context_array = Vec::new();
    context_array.resize_with(self.terms.len(), || None);
    let query_terms = self.terms.as_slice();
    self.collect_term_states(
      searcher.get_top_reader_context(),
      leaves,
      &mut context_array,
      query_terms,
    )?;
    self.build_query(
      max_doc,
      context_array,
      query_terms,
      #[cfg(test)]
      rewrite_term_query,
    )
  }
}

impl QueryBase for CommonTermsQuery {
  type Weight<IRC, SIM>
    = QueryWeight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self
      .rewrite_query(
        searcher,
        #[cfg(test)]
        |query| Ok(query.into()),
      )
      .map(Some)
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    let selected_terms: Vec<_> = self
      .terms
      .iter()
      .filter(|term| visitor.accept_field(term.field()))
      .collect();
    if !selected_terms.is_empty() {
      let query = QueryRef::from(self);
      visitor
        .get_sub_visitor(Occur::Should, query)
        .consume_terms(query, &selected_terms)?;
    }
    Ok(())
  }

  fn to_string(&self, _field: &str) -> Result<String> {
    self.format_query()
  }

  fn create_weight<IRC, SIM>(
    self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    _boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Err(LuceneError::unsupported_operation(
      "CommonTermsQuery must be rewritten before creating a weight",
    ))
  }
}

impl CommonTermsQuery {
  fn calc_low_freq_minimum_number_should_match(&self, num_optional: usize) -> i32 {
    Self::min_nr_should_match(self.low_freq_min_nr_should_match, num_optional)
  }

  fn calc_high_freq_minimum_number_should_match(&self, num_optional: usize) -> i32 {
    Self::min_nr_should_match(self.high_freq_min_nr_should_match, num_optional)
  }

  fn min_nr_should_match(min_nr_should_match: f32, num_optional: usize) -> i32 {
    if min_nr_should_match >= 1.0 || min_nr_should_match == 0.0 {
      return min_nr_should_match as i32;
    }
    // Multiply in f32, then round toward positive infinity on ties as Java does.
    (f64::from(min_nr_should_match * num_optional as f32) + 0.5).floor() as i32
  }

  fn build_query(
    &self,
    max_doc: i32,
    context_array: Vec<Option<TermStates>>,
    query_terms: &[Term],
    #[cfg(test)] rewrite_term_query: fn(TermQuery) -> Result<Query>,
  ) -> Result<Query> {
    let mut low_freq_queries = Vec::new();
    let mut high_freq_queries = Vec::new();
    for (term, term_states) in query_terms.iter().zip(context_array) {
      let queries = match &term_states {
        None => &mut low_freq_queries,
        Some(term_states) => {
          let doc_freq = term_states.doc_freq()?;
          if (self.max_term_frequency >= 1.0 && doc_freq as f32 > self.max_term_frequency)
            || doc_freq > (self.max_term_frequency * max_doc as f32).ceil() as i32
          {
            &mut high_freq_queries
          } else {
            &mut low_freq_queries
          }
        },
      };
      let query = Self::new_term_query(term.clone(), term_states.map(Arc::new));
      #[cfg(test)]
      let query = rewrite_term_query(query)?;
      queries.push(query);
    }

    let num_low_freq_clauses = low_freq_queries.len();
    let num_high_freq_clauses = high_freq_queries.len();
    let low_freq_occur = self.low_freq_occur;
    let mut high_freq_occur = self.high_freq_occur;
    let mut low_freq_min_should_match = 0;
    let mut high_freq_min_should_match = 0;
    if low_freq_occur == Occur::Should && num_low_freq_clauses > 0 {
      low_freq_min_should_match =
        self.calc_low_freq_minimum_number_should_match(num_low_freq_clauses);
    }
    if high_freq_occur == Occur::Should && num_high_freq_clauses > 0 {
      high_freq_min_should_match =
        self.calc_high_freq_minimum_number_should_match(num_high_freq_clauses);
    }
    if low_freq_queries.is_empty()
      && high_freq_min_should_match == 0
      && high_freq_occur != Occur::Must
    {
      // Require a conjunction when only high-frequency terms remain to avoid slow queries.
      high_freq_occur = Occur::Must;
    }

    let mut builder = Builder::new();
    if !low_freq_queries.is_empty() {
      let mut low_freq = Builder::new();
      for query in low_freq_queries {
        low_freq.add(query, low_freq_occur)?;
      }
      low_freq.set_minimum_number_should_match(low_freq_min_should_match);
      builder.add(
        BoostQuery::new(low_freq.build(), self.low_freq_boost)?,
        Occur::Must,
      )?;
    }
    if !high_freq_queries.is_empty() {
      let mut high_freq = Builder::new();
      for query in high_freq_queries {
        high_freq.add(query, high_freq_occur)?;
      }
      high_freq.set_minimum_number_should_match(high_freq_min_should_match);
      builder.add(
        BoostQuery::new(high_freq.build(), self.high_freq_boost)?,
        Occur::Should,
      )?;
    }
    Ok(builder.build().into())
  }

  /// Collects term states and statistics in leaf order for the supplied terms.
  /// `context_array` has one slot per query term. When a leaf contains a term,
  /// its document and total term frequencies are accumulated in that slot.
  /// An absent term leaves its slot unchanged.
  pub fn collect_term_states<IRC: IndexReaderContext>(
    &self,
    context: &IRC,
    leaves: &[LeafReaderContext<IRC::LeafReader>],
    context_array: &mut [Option<TermStates>],
    query_terms: &[Term],
  ) -> Result<()> {
    for leaf in leaves {
      for (i, term) in query_terms.iter().enumerate() {
        let term_states = &mut context_array[i];
        let Some(terms) = leaf.reader().terms(term.field())? else {
          // This field is absent from the leaf.
          continue;
        };
        let mut terms_enum = terms.iterator()?;
        // Rust's empty terms enumerator also returns false here.
        if terms_enum.seek_exact(term.bytes())? {
          let state = terms_enum.term_state()?;
          let doc_freq = terms_enum.doc_freq()?;
          let total_term_freq = terms_enum.total_term_freq()?;
          if let Some(term_states) = term_states {
            term_states.register_with_stats(state, leaf.ord, doc_freq, total_term_freq);
          } else {
            *term_states = Some(TermStates::with_state_and_stats(
              context,
              state,
              leaf.ord,
              doc_freq,
              total_term_freq,
            )?);
          }
        }
      }
    }
    Ok(())
  }

  /// Sets how many low-frequency clauses must match when their occurrence is
  /// [`Occur::Should`]. A value in `[0, 1)` is multiplied by the number of
  /// optional clauses and rounded to the nearest integer, with ties rounded up.
  /// A value of at least one is truncated to an absolute count. Zero uses the
  /// Boolean query's default, which requires one optional match when there are
  /// no required clauses.
  pub fn set_low_freq_minimum_number_should_match(&mut self, min: f32) {
    self.low_freq_min_nr_should_match = min;
  }

  /// Returns the configured minimum for low-frequency optional clauses.
  pub fn get_low_freq_minimum_number_should_match(&self) -> f32 {
    self.low_freq_min_nr_should_match
  }

  /// Sets how many high-frequency clauses must match when their occurrence is
  /// [`Occur::Should`]. A value in `[0, 1)` is multiplied by the number of
  /// optional clauses and rounded to the nearest integer, with ties rounded up.
  /// A value of at least one is truncated to an absolute count. When this
  /// calculation yields zero and only high-frequency terms remain, those
  /// terms are required as a conjunction.
  pub fn set_high_freq_minimum_number_should_match(&mut self, min: f32) {
    self.high_freq_min_nr_should_match = min;
  }

  /// Returns the configured minimum for high-frequency optional clauses.
  pub fn get_high_freq_minimum_number_should_match(&self) -> f32 {
    self.high_freq_min_nr_should_match
  }

  /// Returns the query terms in the order they were added.
  pub fn get_terms(&self) -> &[Term] {
    self.terms.as_slice()
  }

  /// Returns the maximum threshold for a term to be classed as low-frequency.
  pub fn get_max_term_frequency(&self) -> f32 {
    self.max_term_frequency
  }

  /// Returns the occurrence used for low-frequency terms.
  pub fn get_low_freq_occur(&self) -> Occur {
    self.low_freq_occur
  }

  /// Returns the occurrence used for high-frequency terms.
  pub fn get_high_freq_occur(&self) -> Occur {
    self.high_freq_occur
  }

  /// Returns the boost used for low-frequency terms.
  pub fn get_low_freq_boost(&self) -> f32 {
    self.low_freq_boost
  }

  /// Returns the boost used for high-frequency terms.
  pub fn get_high_freq_boost(&self) -> f32 {
    self.high_freq_boost
  }

  fn format_query(&self) -> Result<String> {
    let mut buffer = String::new();
    let need_parens = self.get_low_freq_minimum_number_should_match() > 0.0;
    if need_parens {
      buffer.push('(');
    }
    for (i, term) in self.terms.iter().enumerate() {
      buffer.push_str(&Self::new_term_query(term.clone(), None).to_string("")?);
      if i + 1 != self.terms.len() {
        buffer.push_str(", ");
      }
    }
    if need_parens {
      buffer.push(')');
    }
    let low = self.get_low_freq_minimum_number_should_match();
    let high = self.get_high_freq_minimum_number_should_match();
    if low > 0.0 || high > 0.0 {
      buffer.push_str("~(");
      buffer.push_str(&Self::format_min_should_match(low));
      buffer.push_str(&Self::format_min_should_match(high));
      buffer.push(')');
    }
    Ok(buffer)
  }

  fn format_min_should_match(value: f32) -> String {
    if value.is_infinite() {
      return if value.is_sign_positive() {
        "Infinity".to_owned()
      } else {
        "-Infinity".to_owned()
      };
    }
    if value.is_nan() || value == 0.0 {
      return format!("{value:?}");
    }
    // Use the shortest precision, then format at that precision to break ties
    // toward an even last digit as Java does.
    if (1e-3..1e7).contains(&value.abs()) {
      let decimal = format!("{value:?}");
      let precision = decimal
        .split_once('.')
        .map_or(1, |(_, fraction)| fraction.len());
      return format!("{value:.precision$}");
    }
    // Java uses scientific notation outside this range and retains at least
    // one digit after the decimal point.
    let scientific = format!("{value:E}");
    let precision = scientific
      .split_once('E')
      .and_then(|(significand, _)| significand.split_once('.'))
      .map_or(1, |(_, fraction)| fraction.len());
    format!("{value:.precision$E}")
  }
}

impl Hash for CommonTermsQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    TypeId::of::<Self>().hash(state);
    BitUtil::float_to_int_bits(self.high_freq_boost).hash(state);
    self.high_freq_occur.hash(state);
    self.low_freq_occur.hash(state);
    BitUtil::float_to_int_bits(self.low_freq_boost).hash(state);
    BitUtil::float_to_int_bits(self.max_term_frequency).hash(state);
    Self::minimum_match_bits(self.low_freq_min_nr_should_match).hash(state);
    Self::minimum_match_bits(self.high_freq_min_nr_should_match).hash(state);
    self.terms.hash(state);
  }
}

impl PartialEq for CommonTermsQuery {
  fn eq(&self, other: &Self) -> bool {
    self.equals_to(other)
  }
}

impl Eq for CommonTermsQuery {}

impl CommonTermsQuery {
  fn equals_to(&self, other: &Self) -> bool {
    BitUtil::float_to_int_bits(self.high_freq_boost)
      == BitUtil::float_to_int_bits(other.high_freq_boost)
      && self.high_freq_occur == other.high_freq_occur
      && self.low_freq_occur == other.low_freq_occur
      && BitUtil::float_to_int_bits(self.low_freq_boost)
        == BitUtil::float_to_int_bits(other.low_freq_boost)
      && BitUtil::float_to_int_bits(self.max_term_frequency)
        == BitUtil::float_to_int_bits(other.max_term_frequency)
      && Self::minimum_match_bits(self.low_freq_min_nr_should_match)
        == Self::minimum_match_bits(other.low_freq_min_nr_should_match)
      && Self::minimum_match_bits(self.high_freq_min_nr_should_match)
        == Self::minimum_match_bits(other.high_freq_min_nr_should_match)
      && self.terms == other.terms
  }

  // Java compares these two fields numerically. Preserve equal signed zeros in
  // hashing and canonicalize NaN for Rust's reflexive Eq contract.
  fn minimum_match_bits(value: f32) -> i32 {
    if value == 0.0 {
      0
    } else {
      BitUtil::float_to_int_bits(value)
    }
  }

  /// Builds a term query with reader-specific states, or with `None` when no
  /// states have been collected. The test-only rewrite callback exercises the
  /// customization that Java exposes through overriding `newTermQuery`.
  fn new_term_query(term: Term, term_states: Option<Arc<TermStates>>) -> TermQuery {
    TermQuery::with_term_state(term, term_states)
  }
}

impl Debug for CommonTermsQuery {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(&self.format_query().map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for CommonTermsQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for CommonTermsQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
