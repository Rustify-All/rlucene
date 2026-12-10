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

use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::{LRPosting, LeafReader};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::QueryRef;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::filter_spans::{AcceptStatus, FilterSpans, SpanAcceptor};
use crate::queries::span::span_query::{
  SpanQuery, SpanQueryEnum, SpanQuerySpans, SpanQueryWeight, get_term_states,
};
use crate::queries::span::span_weight::{Postings, SpanWeight, SpanWeightBase};
use crate::queries::span::spans::Spans;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Holds the child query shared by span queries that check match positions.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct SpanPositionCheckQueryBase {
  match_query: Arc<SpanQueryEnum>,
}

impl SpanPositionCheckQueryBase {
  pub(super) fn new(match_query: SpanQueryEnum) -> Self {
    Self {
      match_query: Arc::new(match_query),
    }
  }

  pub(super) fn get_match(&self) -> &SpanQueryEnum {
    &self.match_query
  }

  pub(super) fn get_field(&self) -> Option<&str> {
    self.match_query.get_field()
  }

  pub(super) fn visit<QV: QueryVisitor>(
    &self,
    parent: QueryRef<'_>,
    visitor: &mut QV,
  ) -> Result<()> {
    if visitor.accept_optional_field(self.get_field()) {
      self
        .match_query
        .visit(&mut visitor.get_sub_visitor(Occur::Must, parent))?;
    }
    Ok(())
  }
}

/// Checks whether a candidate span matches based on its position.
pub(super) trait SpanPositionCheckQuery: SpanQuery + Clone {
  /// Checks the current position after the wrapped spans returned a valid start position.
  fn accept_position<S: Spans>(&self, spans: &S) -> AcceptStatus;

  /// Wraps this query's concrete filter in the shared span cursor.
  fn wrap_filtered_spans<P: PostingsEnum>(
    spans: FilterSpans<SpanQuerySpans<P>, Self>,
  ) -> SpanQuerySpans<P>;
}

impl<S: Spans, Q: SpanPositionCheckQuery> SpanAcceptor<S> for Q {
  fn accept(&mut self, candidate: &mut S) -> Result<AcceptStatus> {
    Ok(self.accept_position(candidate))
  }
}

/// Creates scorers for span position checks.
///
/// @lucene.internal
pub struct SpanPositionCheckWeight<Q, SIM: Similarity> {
  query: Q,
  match_weight: Box<SpanQueryWeight<SIM>>,
}

impl<Q, SIM: Similarity> SpanPositionCheckWeight<Q, SIM> {
  pub(super) fn create_weight<IRC>(
    query: Q,
    match_query: SpanQueryEnum,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<SpanWeight<Self, SIM>>
  where
    Q: SpanPositionCheckQuery,
    for<'a> QueryRef<'a>: From<&'a Q>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let match_weight = match_query.create_weight(searcher, score_mode, boost)?;
    let terms = score_mode
      .needs_scores()
      .then(|| get_term_states(std::slice::from_ref(&match_weight)));
    let weight = Self {
      query,
      match_weight: Box::new(match_weight),
    };
    SpanWeight::new(weight, searcher, terms.as_ref(), boost)
  }
}

impl<Q, SIM> SpanWeightBase for SpanPositionCheckWeight<Q, SIM>
where
  Q: SpanPositionCheckQuery,
  for<'a> QueryRef<'a>: From<&'a Q>,
  SIM: Similarity,
{
  type Spans<LR: LeafReader> = SpanQuerySpans<LRPosting<LR>>;

  fn get_field(&self) -> Option<&str> {
    self.query.get_field()
  }

  fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {
    self.match_weight.extract_term_states(contexts);
  }

  fn get_spans<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    required_postings: Postings,
  ) -> Result<Option<Self::Spans<LR>>> {
    let match_spans = self.match_weight.get_spans(context, required_postings)?;
    Ok(match_spans.map(|spans| Q::wrap_filtered_spans(FilterSpans::new(spans, self.query.clone()))))
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }

  fn is_cacheable<LR: LeafReader>(&self, context: &LeafReaderContext<LR>) -> Result<bool> {
    self.match_weight.is_cacheable(context)
  }
}
