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
use crate::core::index::leaf_reader::{LRPosting, LeafReader};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryRef};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::filter_spans::{AcceptStatus, FilterSpans, SpanAcceptor};
use crate::queries::span::span_query::{
  SpanQuery, SpanQueryEnum, SpanQuerySpans, SpanQueryWeight, get_term_states,
};
use crate::queries::span::span_weight::{Postings, SpanWeight, SpanWeightBase};
use crate::queries::span::spans::Spans;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Filters a span query based on the position of each match.
#[derive(Clone)]
pub(super) struct SpanPositionCheckQuery {
  match_query: Arc<SpanQueryEnum>,
  id: Identity,
}

impl SpanPositionCheckQuery {
  pub(super) fn new(match_query: SpanQueryEnum) -> Self {
    Self {
      match_query: Arc::new(match_query),
      id: Identity::new(),
    }
  }

  /// Returns the span query whose matches are filtered.
  pub(super) fn get_match(&self) -> &SpanQueryEnum {
    &self.match_query
  }

  pub(super) fn get_field(&self) -> Option<&str> {
    self.match_query.get_field()
  }
}

/// Checks whether a candidate span matches based on its position.
pub(super) trait SpanPositionCheckQueryBase: SpanQuery + Clone {
  fn position_check(&self) -> &SpanPositionCheckQuery;
  fn position_check_mut(&mut self) -> &mut SpanPositionCheckQuery;

  /// Checks the current match from the wrapped query. Called only after
  /// [`Spans::next_start_position`] returned a valid position for `spans`.
  ///
  /// Return [`AcceptStatus::Yes`] to accept the match, [`AcceptStatus::No`]
  /// to reject it, or [`AcceptStatus::NoMoreInCurrentDoc`] to reject it
  /// and continue with the next document.
  /// See [`DocIdSetIterator::next_doc`](crate::core::search::doc_id_set_iterator::DocIdSetIterator::next_doc).
  fn accept_position<S: Spans>(&self, spans: &S) -> AcceptStatus;

  /// Wraps this query's concrete filter in the shared span cursor.
  fn wrap_filtered_spans<P: PostingsEnum>(
    spans: FilterSpans<SpanQuerySpans<P>, Self>,
  ) -> SpanQuerySpans<P>;
}

impl<S: Spans, Q: SpanPositionCheckQueryBase> SpanAcceptor<S> for Q {
  fn accept(&mut self, candidate: &mut S) -> Result<AcceptStatus> {
    Ok(self.accept_position(candidate))
  }
}

impl SpanPositionCheckQuery {
  pub(super) fn create_weight<Q, IRC, SIM>(
    query: Q,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<SpanWeight<SpanPositionCheckWeight<Q, SIM>, SIM>>
  where
    Q: SpanPositionCheckQueryBase,
    SIM: Similarity,
    for<'a> QueryRef<'a>: From<&'a Q>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let match_weight = query
      .position_check()
      .get_match()
      .clone()
      .create_weight(searcher, score_mode, boost)?;
    let terms = score_mode
      .needs_scores()
      .then(|| get_term_states(std::slice::from_ref(&match_weight)));
    let weight = SpanPositionCheckWeight {
      query,
      match_weight: Box::new(match_weight),
    };
    SpanWeight::new(weight, searcher, terms.as_ref(), boost)
  }
}

/// Creates scorers for span position checks.
///
/// This API is for internal use.
pub struct SpanPositionCheckWeight<Q, SIM: Similarity> {
  query: Q,
  match_weight: Box<SpanQueryWeight<SIM>>,
}

impl<Q, SIM> SpanWeightBase for SpanPositionCheckWeight<Q, SIM>
where
  Q: SpanPositionCheckQueryBase,
  for<'a> QueryRef<'a>: From<&'a Q>,
  SIM: Similarity,
{
  type Spans<LR: LeafReader> = SpanQuerySpans<LRPosting<LR>>;

  fn get_field(&self) -> Option<&str> {
    self.query.get_field()
  }

  fn is_cacheable<LR: LeafReader>(&self, context: &LeafReaderContext<LR>) -> Result<bool> {
    self.match_weight.is_cacheable(context)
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
}

impl SpanPositionCheckQuery {
  pub(super) fn rewrite<Q, IRC, SIM>(
    query: &Q,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Query>>
  where
    Q: SpanPositionCheckQueryBase + Into<Query>,
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let Some(rewritten) = query.position_check().get_match().rewrite(searcher)? else {
      return Ok(None);
    };

    // Clone preserves the concrete query and its bounds. Replacing the shared
    // state also gives the rewritten query a distinct identity.
    let mut clone = query.clone();
    *clone.position_check_mut() = Self::new(rewritten);
    Ok(Some(clone.into()))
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

impl PartialEq for SpanPositionCheckQuery {
  /// The shared position checks are equal if their wrapped queries are equal.
  fn eq(&self, other: &Self) -> bool {
    self.match_query == other.match_query
  }
}

impl Eq for SpanPositionCheckQuery {}

impl Hash for SpanPositionCheckQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.match_query.hash(state);
  }
}

impl HasIdentity for SpanPositionCheckQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}
