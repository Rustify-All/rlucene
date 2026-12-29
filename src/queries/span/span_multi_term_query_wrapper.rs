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

use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::multi_term_query::{
  MultiTermQuery, MultiTermQuerySet, RewriteMethod, dispatch_multi_term_query,
};
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scoring_rewrite::ScoringRewrite;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::term_collecting_rewrite::TermCollectingRewrite;
use crate::core::search::top_terms_rewrite::TopTermsRewrite;
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::queries::span::span_or_query::{SpanOrQuery, SpanOrWeight};
use crate::queries::span::span_query::{SpanQuery, SpanQueryEnum};
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::queries::span::span_weight::SpanWeight;
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Wraps a [`MultiTermQuery`] as a [`SpanQuery`] for use inside other span queries.
///
/// The default rewrite builds a [`SpanOrQuery`] from the expanded terms. If
/// the wrapped query uses a top-terms rewrite, the wrapper keeps its limit
/// on the number of competitive terms. Use [`Self::set_rewrite_method`] to
/// choose a different span rewrite.
///
/// For example, a wildcard query for `bro?n` can be restricted to matches
/// ending within the first two positions of the field.
///
/// ```
/// # use rlucene::core::index::term::Term;
/// # use rlucene::core::search::wildcard_query::WildcardQuery;
/// # use rlucene::queries::span::span_first_query::SpanFirstQuery;
/// # use rlucene::queries::span::span_multi_term_query_wrapper::SpanMultiTermQueryWrapper;
/// let wildcard = WildcardQuery::new(Term::from_text("field", "bro?n"))?;
/// let span_wildcard = SpanMultiTermQueryWrapper::new(wildcard);
/// let query = SpanFirstQuery::new(span_wildcard.into(), 2);
/// # Ok::<(), rlucene::core::util::error::lucene_error::LuceneError>(())
/// ```
#[derive(Clone)]
pub struct SpanMultiTermQueryWrapper {
  id: Identity,
  query: Arc<MultiTermQuerySet>,
  rewrite_method: SpanRewriteMethod,
}

impl SpanMultiTermQueryWrapper {
  /// Wraps the query and selects the default span rewrite method for it.
  pub fn new<T: Into<MultiTermQuerySet>>(query: T) -> Self {
    let query = query.into();
    let rewrite_method = Self::select_rewrite_method(&query);
    Self {
      id: Identity::new(),
      query: Arc::new(query),
      rewrite_method,
    }
  }

  fn select_rewrite_method(query: &MultiTermQuerySet) -> SpanRewriteMethod {
    match query.get_rewrite_method().top_terms_size() {
      Some(size) => SpanRewriteMethod::TopTerms(TopTermsSpanBooleanQueryRewrite::new(size)),
      None => SCORING_SPAN_QUERY_REWRITE,
    }
  }

  /// **Expert** Returns the rewrite method of this wrapper.
  pub fn get_rewrite_method(&self) -> &SpanRewriteMethod {
    &self.rewrite_method
  }

  /// **Expert** Sets the rewrite method. Only methods that produce a span
  /// query are valid here.
  pub fn set_rewrite_method(&mut self, rewrite_method: SpanRewriteMethod) {
    self.rewrite_method = rewrite_method;
  }

  /// Returns the wrapped query.
  pub fn get_wrapped_query(&self) -> &MultiTermQuerySet {
    &self.query
  }
}

impl SpanQuery for SpanMultiTermQueryWrapper {
  fn get_field(&self) -> Option<&str> {
    Some(self.query.get_field())
  }
}

impl QueryBase for SpanMultiTermQueryWrapper {
  type Weight<IRC, SIM>
    = SpanWeight<SpanOrWeight<SIM>, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    Ok(format!(
      "SpanMultiTermQueryWrapper({})",
      self.query.to_string(field)?
    ))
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
    Err(LuceneError::illegal_argument("Rewrite first!"))
  }

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let query = self.get_wrapped_query();
    let rewritten = match query {
      MultiTermQuerySet::Fuzzy(query) => query.rewrite_with(searcher, &self.rewrite_method)?,
      _ => dispatch_multi_term_query!(query, |query| self.rewrite_method.rewrite(searcher, query))?,
    };
    Ok(Some(rewritten))
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    if visitor.accept_field(self.query.get_field()) {
      self
        .query
        .visit(&mut visitor.get_sub_visitor(Occur::Must, self.into()))?;
    }
    Ok(())
  }
}

impl PartialEq for SpanMultiTermQueryWrapper {
  fn eq(&self, other: &Self) -> bool {
    self.query == other.query
  }
}

impl Eq for SpanMultiTermQueryWrapper {}

impl Hash for SpanMultiTermQueryWrapper {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.query.hash(state);
  }
}

impl Debug for SpanMultiTermQueryWrapper {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for SpanMultiTermQueryWrapper {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for SpanMultiTermQueryWrapper {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

/// Strategies that rewrite a multi-term query into a span query.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SpanRewriteMethod {
  Scoring,
  TopTerms(TopTermsSpanBooleanQueryRewrite),
}

impl RewriteMethod for SpanRewriteMethod {
  fn rewrite<IRC, Q, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>, query: &Q) -> Result<Query>
  where
    SIM: Similarity,
    Q: MultiTermQuery + Into<MultiTermQuerySet>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Scoring => ScoringSpanQueryRewrite.rewrite(searcher, query),
      Self::TopTerms(rewrite) => rewrite.rewrite(searcher, query),
    }
  }
}

/// Rewrites each expanded term to a [`SpanTermQuery`] in a [`SpanOrQuery`].
/// The clauses are alternatives, like `SHOULD` clauses in a Boolean query.
/// The resulting span query computes the scores.
///
/// See [`SpanMultiTermQueryWrapper::set_rewrite_method`].
pub const SCORING_SPAN_QUERY_REWRITE: SpanRewriteMethod = SpanRewriteMethod::Scoring;

struct ScoringSpanQueryRewrite;

impl RewriteMethod for ScoringSpanQueryRewrite {
  fn rewrite<IRC, Q, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>, query: &Q) -> Result<Query>
  where
    SIM: Similarity,
    Q: MultiTermQuery + Into<MultiTermQuerySet>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.default_rewrite(searcher, query)
  }
}

impl TermCollectingRewrite for ScoringSpanQueryRewrite {
  type B = Vec<SpanQueryEnum>;

  fn get_top_level_builder(&self) -> Result<Self::B> {
    Ok(Vec::new())
  }

  fn build(&self, builder: Self::B) -> Result<Query> {
    Ok(SpanOrQuery::new(builder)?.into())
  }

  fn add_clause_with_states(
    &self,
    top_level: &mut Self::B,
    term: Term,
    _doc_count: i32,
    _boost: f32,
    states: Option<TermStates>,
  ) -> Result<()> {
    top_level.push(SpanTermQuery::with_term_states(term, states.map(Arc::new)).into());
    Ok(())
  }
}

impl ScoringRewrite for ScoringSpanQueryRewrite {
  fn check_max_clause_count(&self, _count: usize) -> Result<()> {
    // SpanOrQuery has no Boolean clause limit, so accept all terms.
    Ok(())
  }
}

/// Rewrites the highest-scoring terms to [`SpanTermQuery`] clauses in a
/// [`SpanOrQuery`]. They act like `SHOULD` clauses in a Boolean query, and
/// the resulting span query computes the scores. Limiting the expansion
/// bounds the number of clauses without relying on the Boolean clause limit.
///
/// See [`SpanMultiTermQueryWrapper::set_rewrite_method`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TopTermsSpanBooleanQueryRewrite {
  size: usize,
}

impl TopTermsSpanBooleanQueryRewrite {
  /// Creates a rewrite method for at most the given number of terms.
  pub fn new(size: usize) -> Self {
    Self { size }
  }

  /// Returns the maximum priority queue size.
  pub fn get_size(&self) -> usize {
    self.size
  }
}

impl RewriteMethod for TopTermsSpanBooleanQueryRewrite {
  fn rewrite<IRC, Q, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>, query: &Q) -> Result<Query>
  where
    SIM: Similarity,
    Q: MultiTermQuery + Into<MultiTermQuerySet>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.default_rewrite(searcher, query)
  }
}

impl TermCollectingRewrite for TopTermsSpanBooleanQueryRewrite {
  type B = Vec<SpanQueryEnum>;

  fn get_top_level_builder(&self) -> Result<Self::B> {
    Ok(Vec::new())
  }

  fn build(&self, builder: Self::B) -> Result<Query> {
    Ok(SpanOrQuery::new(builder)?.into())
  }

  fn add_clause_with_states(
    &self,
    top_level: &mut Self::B,
    term: Term,
    _doc_count: i32,
    _boost: f32,
    states: Option<TermStates>,
  ) -> Result<()> {
    top_level.push(SpanTermQuery::with_term_states(term, states.map(Arc::new)).into());
    Ok(())
  }
}

impl TopTermsRewrite for TopTermsSpanBooleanQueryRewrite {
  fn get_size(&self) -> usize {
    self.get_size()
  }

  fn get_max_size(&self) -> usize {
    i32::MAX as usize
  }
}
