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

use super::more_like_this::MoreLikeThis;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::search::boolean_query::Builder;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::accountable::Accountable;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use std::any::TypeId;
use std::collections::HashSet;
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Wraps [`MoreLikeThis`] for callers that need a [`Query`], such as custom
/// query parser extensions. Rewriting uses the searcher's reader to construct
/// the `MoreLikeThis` generator and obtain the actual query.
///
/// Supply the source as pre-tokenized terms. Repeated terms contribute to their
/// source term frequency. All terms are looked up in the supplied source field.
#[derive(Clone)]
pub struct MoreLikeThisQuery {
  id: Identity,
  like_terms: Arc<[String]>,
  more_like_fields: Arc<[String]>,
  field_name: Arc<str>,
  percent_terms_to_match: f32,
  min_term_frequency: i32,
  max_query_terms: i32,
  stop_words: Option<Arc<HashSet<String>>>,
  min_doc_freq: i32,
}

impl MoreLikeThisQuery {
  /// Creates a query with `more_like_fields` as the fields used for similarity
  /// measurement. The pre-tokenized source terms belong to `field_name`.
  pub fn new<F: Into<String>>(
    like_terms: Vec<String>,
    more_like_fields: Vec<String>,
    field_name: F,
  ) -> Self {
    let field_name: String = field_name.into();
    Self {
      id: Identity::new(),
      like_terms: like_terms.into(),
      more_like_fields: more_like_fields.into(),
      field_name: Arc::from(field_name),
      percent_terms_to_match: 0.3,
      min_term_frequency: 1,
      max_query_terms: 5,
      stop_words: None,
      min_doc_freq: -1,
    }
  }
}

impl QueryBase for MoreLikeThisQuery {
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
    let mut mlt = MoreLikeThis::with_borrowed_reader(searcher.get_index_reader());

    mlt.set_field_names(Some(self.more_like_fields.to_vec()));
    mlt.set_min_term_freq(self.min_term_frequency);
    if self.min_doc_freq >= 0 {
      mlt.set_min_doc_freq(self.min_doc_freq);
    }
    mlt.set_max_query_terms(self.max_query_terms);
    mlt.set_stop_words(self.stop_words.as_deref().cloned());
    let Query::Boolean(query) = mlt.like_terms(&self.field_name, &self.like_terms)? else {
      return Err(LuceneError::illegal_state(
        "MoreLikeThis did not produce a BooleanQuery",
      ));
    };
    let mut builder = Builder::new();
    for clause in query.clauses() {
      builder.add_clause(clause.clone())?;
    }
    // To require half the selected terms, set the fraction to 0.5. The default
    // is 0.3, and the minimum match count is truncated to an integer.
    builder.set_minimum_number_should_match(
      (query.clauses().len() as f32 * self.percent_terms_to_match) as i32,
    );
    Ok(Some(builder.build().into()))
  }

  /// Describes the query using the source terms, independently of the field.
  fn to_string(&self, _field: &str) -> Result<String> {
    Ok(format!("like:{}", self.like_terms.join(" ")))
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    visitor.visit_leaf(self.into())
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
      "MoreLikeThisQuery must be rewritten before creating a weight",
    ))
  }
}

impl MoreLikeThisQuery {
  /// Returns the fraction of selected terms that must match.
  pub fn get_percent_terms_to_match(&self) -> f32 {
    self.percent_terms_to_match
  }

  /// Sets the fraction of selected terms that must match.
  pub fn set_percent_terms_to_match(&mut self, percent_terms_to_match: f32) {
    self.percent_terms_to_match = percent_terms_to_match;
  }

  /// Returns the pre-tokenized example terms from which the query selects terms.
  pub fn get_like_terms(&self) -> &[String] {
    &self.like_terms
  }

  /// Sets the pre-tokenized example terms from which the query selects terms.
  pub fn set_like_terms(&mut self, like_terms: Vec<String>) {
    self.like_terms = like_terms.into();
  }

  /// Returns the maximum number of terms selected for the query.
  pub fn get_max_query_terms(&self) -> i32 {
    self.max_query_terms
  }

  /// Sets the maximum number of terms selected for the query.
  pub fn set_max_query_terms(&mut self, max_query_terms: i32) {
    self.max_query_terms = max_query_terms;
  }

  /// Returns the minimum frequency of a term in the example text.
  pub fn get_min_term_frequency(&self) -> i32 {
    self.min_term_frequency
  }

  /// Sets the minimum frequency of a term in the example text.
  pub fn set_min_term_frequency(&mut self, min_term_frequency: i32) {
    self.min_term_frequency = min_term_frequency;
  }

  /// Returns the fields used for similarity measurement.
  pub fn get_more_like_fields(&self) -> &[String] {
    &self.more_like_fields
  }

  /// Sets the fields used for similarity measurement.
  pub fn set_more_like_fields(&mut self, more_like_fields: Vec<String>) {
    self.more_like_fields = more_like_fields.into();
  }

  /// Returns the stop words used to filter example terms, if configured.
  pub fn get_stop_words(&self) -> Option<&HashSet<String>> {
    self.stop_words.as_deref()
  }

  /// Sets the stop words used to filter example terms.
  pub fn set_stop_words(&mut self, stop_words: Option<HashSet<String>>) {
    self.stop_words = stop_words.map(Arc::new);
  }

  /// Returns the minimum document frequency. A negative value uses the
  /// [`MoreLikeThis`] default when rewriting.
  pub fn get_min_doc_freq(&self) -> i32 {
    self.min_doc_freq
  }

  /// Sets the minimum document frequency. A negative value uses the
  /// [`MoreLikeThis`] default when rewriting.
  pub fn set_min_doc_freq(&mut self, min_doc_freq: i32) {
    self.min_doc_freq = min_doc_freq;
  }
}

impl Hash for MoreLikeThisQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    TypeId::of::<Self>().hash(state);
    self.field_name.hash(state);
    self.like_terms.hash(state);
    let stop_words = self.stop_words.as_ref().map(|words| {
      let mut words: Vec<_> = words.iter().collect();
      words.sort_unstable();
      words
    });
    stop_words.hash(state);
    self.max_query_terms.hash(state);
    self.min_doc_freq.hash(state);
    self.min_term_frequency.hash(state);
    self.more_like_fields.hash(state);
    BitUtil::float_to_int_bits(self.percent_terms_to_match).hash(state);
  }
}

impl PartialEq for MoreLikeThisQuery {
  fn eq(&self, other: &Self) -> bool {
    self.equals_to(other)
  }
}

impl Eq for MoreLikeThisQuery {}

impl MoreLikeThisQuery {
  fn equals_to(&self, other: &Self) -> bool {
    self.max_query_terms == other.max_query_terms
      && self.min_doc_freq == other.min_doc_freq
      && self.min_term_frequency == other.min_term_frequency
      && BitUtil::float_to_int_bits(self.percent_terms_to_match)
        == BitUtil::float_to_int_bits(other.percent_terms_to_match)
      && self.field_name == other.field_name
      && self.like_terms == other.like_terms
      && self.more_like_fields == other.more_like_fields
      && self.stop_words == other.stop_words
  }
}

impl Debug for MoreLikeThisQuery {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for MoreLikeThisQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for MoreLikeThisQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
