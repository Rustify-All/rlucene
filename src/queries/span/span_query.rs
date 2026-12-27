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
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::{LRPosting, LeafReader};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions,
};
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::{Similarity, SimilaritySimScorer};
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
#[cfg(not(test))]
use crate::core::search::two_phase_iterator::TwoPhaseIteratorEnum9;
use crate::core::search::weight::Weight;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::payloads::payload_score_query::{PayloadScoreQuery, PayloadSpanWeight};
use crate::queries::payloads::span_payload_check_query::{
  PayloadChecker, SpanPayloadCheckQuery, SpanPayloadCheckWeight,
};
use crate::queries::span::contain_spans::ContainSpans;
use crate::queries::span::field_masking_span_query::FieldMaskingSpanQuery;
use crate::queries::span::filter_spans::FilterSpans;
use crate::queries::span::near_spans_ordered::NearSpansOrdered;
use crate::queries::span::near_spans_unordered::NearSpansUnordered;
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::span_containing_query::{SpanContainingQuery, SpanContainingWeight};
use crate::queries::span::span_first_query::SpanFirstQuery;
use crate::queries::span::span_multi_term_query_wrapper::SpanMultiTermQueryWrapper;
use crate::queries::span::span_near_query::{
  GapSpans, SpanGapQuery, SpanGapWeight, SpanNearQuery, SpanNearWeight,
};
use crate::queries::span::span_not_query::{SpanNotAcceptor, SpanNotQuery, SpanNotWeight};
use crate::queries::span::span_or_query::{SpanOrIterator, SpanOrQuery, SpanOrWeight};
use crate::queries::span::span_position_check_query::SpanPositionCheckWeight;
use crate::queries::span::span_position_range_query::SpanPositionRangeQuery;
use crate::queries::span::span_term_query::{SpanTermQuery, SpanTermWeight};
use crate::queries::span::span_weight::{Postings, SpanWeight};
use crate::queries::span::span_within_query::{SpanWithinQuery, SpanWithinWeight};
use crate::queries::span::spans::Spans;
use crate::queries::span::term_spans::TermSpans;
#[cfg(test)]
use crate::test::queries::span::asserting_span_query::AssertingSpanQuery;
#[cfg(test)]
use crate::test::queries::span::asserting_span_weight::AssertingSpanWeight;
#[cfg(test)]
use crate::test::queries::span::asserting_spans::AssertingSpans;
use std::collections::BTreeMap;
use std::fmt::{Display, Formatter};
use std::sync::Arc;

/// Base trait for span-based queries.
pub trait SpanQuery: QueryBase {
  /// Returns the name of the field matched by this query.
  fn get_field(&self) -> Option<&str>;
}

/// Concrete span queries accepted as clauses of a composite span query.
/// Each variant retains the concrete query so its associated weight type
/// remains available when constructing the composite weight.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SpanQueryEnum {
  Term(SpanTermQuery),
  Or(SpanOrQuery),
  Near(SpanNearQuery),
  Not(SpanNotQuery),
  PayloadCheck(SpanPayloadCheckQuery),
  PayloadScore(PayloadScoreQuery),
  MultiTerm(SpanMultiTermQueryWrapper),
  PositionRange(SpanPositionRangeQuery),
  First(SpanFirstQuery),
  Within(SpanWithinQuery),
  Containing(SpanContainingQuery),
  FieldMasking(FieldMaskingSpanQuery),
  #[doc(hidden)]
  Gap(SpanGapQuery),
  #[cfg(test)]
  Asserting(AssertingSpanQuery),
}

impl From<SpanTermQuery> for SpanQueryEnum {
  fn from(query: SpanTermQuery) -> Self {
    Self::Term(query)
  }
}

impl From<SpanOrQuery> for SpanQueryEnum {
  fn from(query: SpanOrQuery) -> Self {
    Self::Or(query)
  }
}

impl From<SpanNearQuery> for SpanQueryEnum {
  fn from(query: SpanNearQuery) -> Self {
    Self::Near(query)
  }
}

impl From<SpanNotQuery> for SpanQueryEnum {
  fn from(query: SpanNotQuery) -> Self {
    Self::Not(query)
  }
}

impl From<SpanPayloadCheckQuery> for SpanQueryEnum {
  fn from(query: SpanPayloadCheckQuery) -> Self {
    Self::PayloadCheck(query)
  }
}

impl From<PayloadScoreQuery> for SpanQueryEnum {
  fn from(query: PayloadScoreQuery) -> Self {
    Self::PayloadScore(query)
  }
}

impl From<SpanMultiTermQueryWrapper> for SpanQueryEnum {
  fn from(query: SpanMultiTermQueryWrapper) -> Self {
    Self::MultiTerm(query)
  }
}

impl From<SpanPositionRangeQuery> for SpanQueryEnum {
  fn from(query: SpanPositionRangeQuery) -> Self {
    Self::PositionRange(query)
  }
}

impl From<SpanFirstQuery> for SpanQueryEnum {
  fn from(query: SpanFirstQuery) -> Self {
    Self::First(query)
  }
}

impl From<SpanWithinQuery> for SpanQueryEnum {
  fn from(query: SpanWithinQuery) -> Self {
    Self::Within(query)
  }
}

impl From<SpanContainingQuery> for SpanQueryEnum {
  fn from(query: SpanContainingQuery) -> Self {
    Self::Containing(query)
  }
}

impl From<FieldMaskingSpanQuery> for SpanQueryEnum {
  fn from(query: FieldMaskingSpanQuery) -> Self {
    Self::FieldMasking(query)
  }
}

impl From<SpanQueryEnum> for Query {
  fn from(query: SpanQueryEnum) -> Self {
    match query {
      SpanQueryEnum::Term(query) => Self::SpanTerm(query),
      SpanQueryEnum::Or(query) => Self::SpanOr(query),
      SpanQueryEnum::Near(query) => Self::SpanNear(query),
      SpanQueryEnum::Not(query) => Self::SpanNot(query),
      SpanQueryEnum::PayloadCheck(query) => Self::SpanPayloadCheck(query),
      SpanQueryEnum::PayloadScore(query) => Self::PayloadScore(query),
      SpanQueryEnum::MultiTerm(query) => Self::SpanMultiTerm(query),
      SpanQueryEnum::PositionRange(query) => Self::SpanPositionRange(query),
      SpanQueryEnum::First(query) => Self::SpanFirst(query),
      SpanQueryEnum::Within(query) => Self::SpanWithin(query),
      SpanQueryEnum::Containing(query) => Self::SpanContaining(query),
      SpanQueryEnum::FieldMasking(query) => Self::FieldMaskingSpan(query),
      SpanQueryEnum::Gap(query) => Self::SpanGap(query),
      #[cfg(test)]
      SpanQueryEnum::Asserting(query) => Self::AssertingSpan(query),
    }
  }
}

macro_rules! span_query_from_query {
  ($query:expr, $span:ident => $value:expr) => {
    match $query {
      Query::SpanTerm($span) => Some(Self::Term($value)),
      Query::SpanOr($span) => Some(Self::Or($value)),
      Query::SpanNear($span) => Some(Self::Near($value)),
      Query::SpanNot($span) => Some(Self::Not($value)),
      Query::SpanPayloadCheck($span) => Some(Self::PayloadCheck($value)),
      Query::PayloadScore($span) => Some(Self::PayloadScore($value)),
      Query::SpanMultiTerm($span) => Some(Self::MultiTerm($value)),
      Query::SpanPositionRange($span) => Some(Self::PositionRange($value)),
      Query::SpanFirst($span) => Some(Self::First($value)),
      Query::SpanWithin($span) => Some(Self::Within($value)),
      Query::SpanContaining($span) => Some(Self::Containing($value)),
      Query::FieldMaskingSpan($span) => Some(Self::FieldMasking($value)),
      Query::SpanGap($span) => Some(Self::Gap($value)),
      #[cfg(test)]
      Query::AssertingSpan($span) => Some(Self::Asserting($value)),
      _ => None,
    }
  };
}

impl SpanQueryEnum {
  /// Returns the name of the field matched by this query.
  pub fn get_field(&self) -> Option<&str> {
    match self {
      Self::Term(query) => query.get_field(),
      Self::Or(query) => query.get_field(),
      Self::Near(query) => query.get_field(),
      Self::Not(query) => query.get_field(),
      Self::PayloadCheck(query) => query.get_field(),
      Self::PayloadScore(query) => query.get_field(),
      Self::MultiTerm(query) => query.get_field(),
      Self::PositionRange(query) => query.get_field(),
      Self::First(query) => query.get_field(),
      Self::Within(query) => query.get_field(),
      Self::Containing(query) => query.get_field(),
      Self::FieldMasking(query) => query.get_field(),
      Self::Gap(query) => query.get_field(),
      #[cfg(test)]
      Self::Asserting(query) => query.get_field(),
    }
  }

  pub(crate) fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<SpanQueryWeight<SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Term(query) => query
        .create_weight(searcher, score_mode, boost)
        .map(SpanQueryWeight::Term),
      Self::Or(query) => query
        .create_weight(searcher, score_mode, boost)
        .map(SpanQueryWeight::Or),
      Self::Near(query) => query
        .create_weight(searcher, score_mode, boost)
        .map(SpanQueryWeight::Near),
      Self::Not(query) => query
        .create_weight(searcher, score_mode, boost)
        .map(SpanQueryWeight::Not),
      Self::PayloadCheck(query) => query
        .create_weight(searcher, score_mode, boost)
        .map(SpanQueryWeight::PayloadCheck),
      Self::PayloadScore(query) => query.create_span_weight(searcher, score_mode, boost),
      Self::MultiTerm(query) => query
        .create_weight(searcher, score_mode, boost)
        .map(SpanQueryWeight::Or),
      Self::PositionRange(query) => query
        .create_weight(searcher, score_mode, boost)
        .map(SpanQueryWeight::PositionRange),
      Self::First(query) => query
        .create_weight(searcher, score_mode, boost)
        .map(SpanQueryWeight::First),
      Self::Within(query) => query
        .create_weight(searcher, score_mode, boost)
        .map(SpanQueryWeight::Within),
      Self::Containing(query) => query
        .create_weight(searcher, score_mode, boost)
        .map(SpanQueryWeight::Containing),
      Self::FieldMasking(query) => query
        .into_masked_query()
        .create_weight(searcher, score_mode, boost),
      Self::Gap(query) => query
        .create_weight(searcher, score_mode, boost)
        .map(SpanQueryWeight::Gap),
      #[cfg(test)]
      Self::Asserting(query) => query
        .create_weight(searcher, score_mode, boost)
        .map(SpanQueryWeight::Asserting),
    }
  }

  pub(crate) fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Self>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let Some(rewritten) = self.rewrite_query(searcher)? else {
      return Ok(None);
    };
    // Java casts rewritten clauses back to SpanQuery before adding them.
    Self::from_query(rewritten).map(Some).ok_or_else(|| {
      LuceneError::illegal_state("span clause rewrote to a query that is not a SpanQuery")
    })
  }

  pub(crate) fn rewrite_query<IRC, SIM>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Term(query) => query.rewrite(searcher),
      Self::Or(query) => query.rewrite(searcher),
      Self::Near(query) => query.rewrite(searcher),
      Self::Not(query) => query.rewrite(searcher),
      Self::PayloadCheck(query) => query.rewrite(searcher),
      Self::PayloadScore(query) => query.rewrite(searcher),
      Self::MultiTerm(query) => query.rewrite(searcher),
      Self::PositionRange(query) => query.rewrite(searcher),
      Self::First(query) => query.rewrite(searcher),
      Self::Within(query) => query.rewrite(searcher),
      Self::Containing(query) => query.rewrite(searcher),
      Self::FieldMasking(query) => query.rewrite(searcher),
      Self::Gap(query) => query.rewrite(searcher),
      #[cfg(test)]
      Self::Asserting(query) => query.rewrite(searcher),
    }
  }

  pub(crate) fn from_query(query: Query) -> Option<Self> {
    span_query_from_query!(query, span => span)
  }

  pub(crate) fn from_query_ref(query: &Query) -> Option<Self> {
    span_query_from_query!(query, span => span.clone())
  }

  pub(crate) fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    match self {
      Self::Term(query) => query.visit(visitor),
      Self::Or(query) => query.visit(visitor),
      Self::Near(query) => query.visit(visitor),
      Self::Not(query) => query.visit(visitor),
      Self::PayloadCheck(query) => query.visit(visitor),
      Self::PayloadScore(query) => query.visit(visitor),
      Self::MultiTerm(query) => query.visit(visitor),
      Self::PositionRange(query) => query.visit(visitor),
      Self::First(query) => query.visit(visitor),
      Self::Within(query) => query.visit(visitor),
      Self::Containing(query) => query.visit(visitor),
      Self::FieldMasking(query) => query.visit(visitor),
      Self::Gap(query) => query.visit(visitor),
      #[cfg(test)]
      Self::Asserting(query) => query.visit(visitor),
    }
  }

  pub(crate) fn to_string(&self, field: &str) -> Result<String> {
    match self {
      Self::Term(query) => query.to_string(field),
      Self::Or(query) => query.to_string(field),
      Self::Near(query) => query.to_string(field),
      Self::Not(query) => query.to_string(field),
      Self::PayloadCheck(query) => query.to_string(field),
      Self::PayloadScore(query) => query.to_string(field),
      Self::MultiTerm(query) => query.to_string(field),
      Self::PositionRange(query) => query.to_string(field),
      Self::First(query) => query.to_string(field),
      Self::Within(query) => query.to_string(field),
      Self::Containing(query) => query.to_string(field),
      Self::FieldMasking(query) => query.to_string(field),
      Self::Gap(query) => query.to_string(field),
      #[cfg(test)]
      Self::Asserting(query) => query.to_string(field),
    }
  }
}

/// Builds a map of terms to [`TermStates`] for use in constructing span weights.
/// The map is ordered by term, as in Java's TreeMap.
///
/// This API is for internal use.
pub(crate) fn get_term_states<SIM: Similarity>(
  weights: &[SpanQueryWeight<SIM>],
) -> BTreeMap<Arc<Term>, Arc<TermStates>> {
  let mut terms = BTreeMap::new();
  for weight in weights {
    weight.extract_term_states(&mut terms);
  }
  terms
}

pub(crate) enum SpanQueryWeight<SIM: Similarity> {
  Term(SpanWeight<SpanTermWeight, SIM>),
  Or(SpanWeight<SpanOrWeight<SIM>, SIM>),
  Near(SpanWeight<SpanNearWeight<SIM>, SIM>),
  Not(SpanWeight<SpanNotWeight<SIM>, SIM>),
  PayloadCheck(SpanPayloadCheckWeight<SIM>),
  PayloadScore(PayloadSpanWeight<SIM>),
  PositionRange(SpanWeight<SpanPositionCheckWeight<SpanPositionRangeQuery, SIM>, SIM>),
  First(SpanWeight<SpanPositionCheckWeight<SpanFirstQuery, SIM>, SIM>),
  Within(SpanWeight<SpanWithinWeight<SIM>, SIM>),
  Containing(SpanWeight<SpanContainingWeight<SIM>, SIM>),
  Gap(SpanWeight<SpanGapWeight, SIM>),
  #[cfg(test)]
  Asserting(AssertingSpanWeight<SIM>),
}

macro_rules! dispatch_span_query_weight {
  ($weight:expr, |$inner:ident| $body:expr) => {
    match $weight {
      SpanQueryWeight::Term($inner) => $body,
      SpanQueryWeight::Or($inner) => $body,
      SpanQueryWeight::Near($inner) => $body,
      SpanQueryWeight::Not($inner) => $body,
      SpanQueryWeight::PayloadCheck($inner) => $body,
      SpanQueryWeight::PayloadScore($inner) => $body,
      SpanQueryWeight::PositionRange($inner) => $body,
      SpanQueryWeight::First($inner) => $body,
      SpanQueryWeight::Within($inner) => $body,
      SpanQueryWeight::Containing($inner) => $body,
      SpanQueryWeight::Gap($inner) => $body,
      #[cfg(test)]
      SpanQueryWeight::Asserting($inner) => $body,
    }
  };
}

impl<SIM: Similarity> SpanQueryWeight<SIM> {
  pub(crate) fn into_query_weight<IRC: IndexReaderContext + 'static>(
    self,
  ) -> QueryWeight<IRC, SIM> {
    dispatch_span_query_weight!(self, |weight| weight.into())
  }

  pub(crate) fn is_cacheable<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
  ) -> Result<bool> {
    dispatch_span_query_weight!(self, |weight| weight.is_leaf_cacheable(context))
  }

  pub(crate) fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {
    dispatch_span_query_weight!(self, |weight| weight.extract_term_states(contexts))
  }

  pub(crate) fn get_sim_scorer(&self) -> Option<&Arc<SimilaritySimScorer<SIM>>> {
    dispatch_span_query_weight!(self, |weight| weight.get_sim_scorer())
  }

  pub(crate) fn explain<IRC: IndexReaderContext + 'static>(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    dispatch_span_query_weight!(self, |weight| {
      Weight::<IRC, SIM>::explain(weight, context, doc, searcher)
    })
  }

  pub(crate) fn get_spans<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    required_postings: Postings,
  ) -> Result<Option<SpanQuerySpans<LRPosting<LR>>>> {
    match self {
      Self::Term(weight) => weight
        .get_spans(context, required_postings)
        .map(|spans| spans.map(SpanQuerySpans::from_term)),
      Self::Or(weight) => weight.get_spans(context, required_postings),
      Self::Near(weight) => weight.get_spans(context, required_postings),
      Self::Not(weight) => weight.get_spans(context, required_postings),
      Self::PayloadCheck(weight) => weight.get_spans(context, required_postings),
      Self::PayloadScore(weight) => weight.get_spans(context, required_postings),
      Self::PositionRange(weight) => weight.get_spans(context, required_postings),
      Self::First(weight) => weight.get_spans(context, required_postings),
      Self::Within(weight) => weight.get_spans(context, required_postings),
      Self::Containing(weight) => weight.get_spans(context, required_postings),
      Self::Gap(weight) => weight.get_spans(context, required_postings),
      #[cfg(test)]
      Self::Asserting(weight) => weight.get_spans(context, required_postings),
    }
  }
}

/// A concrete span cursor shared by compound span queries.
pub struct SpanQuerySpans<P: PostingsEnum> {
  inner: SpanQuerySpansKind<P>,
}

enum SpanQuerySpansKind<P: PostingsEnum> {
  Term(TermSpans<P>),
  Or(SpanOrIterator<P, false>),
  OrTwoPhase(SpanOrIterator<P, true>),
  NearOrdered(NearSpansOrdered<P>),
  NearUnordered(NearSpansUnordered<P>),
  Not(Box<FilterSpans<SpanQuerySpans<P>, SpanNotAcceptor<P>>>),
  PayloadCheck(Box<FilterSpans<SpanQuerySpans<P>, PayloadChecker>>),
  PositionRange(Box<FilterSpans<SpanQuerySpans<P>, SpanPositionRangeQuery>>),
  First(Box<FilterSpans<SpanQuerySpans<P>, SpanFirstQuery>>),
  Within(Box<ContainSpans<P, false>>),
  Containing(Box<ContainSpans<P, true>>),
  Gap(GapSpans),
  #[cfg(test)]
  Asserting(Box<AssertingSpans<SpanQuerySpans<P>>>),
}

impl<P: PostingsEnum> SpanQuerySpans<P> {
  fn from_term(spans: TermSpans<P>) -> Self {
    Self {
      inner: SpanQuerySpansKind::Term(spans),
    }
  }

  pub(super) fn from_or(spans: SpanOrIterator<P, false>) -> Self {
    Self {
      inner: SpanQuerySpansKind::Or(spans),
    }
  }

  pub(super) fn from_or_two_phase(spans: SpanOrIterator<P, true>) -> Self {
    Self {
      inner: SpanQuerySpansKind::OrTwoPhase(spans),
    }
  }

  pub(super) fn from_ordered(spans: NearSpansOrdered<P>) -> Self {
    Self {
      inner: SpanQuerySpansKind::NearOrdered(spans),
    }
  }

  pub(super) fn from_unordered(spans: NearSpansUnordered<P>) -> Self {
    Self {
      inner: SpanQuerySpansKind::NearUnordered(spans),
    }
  }

  pub(super) fn from_not(spans: FilterSpans<Self, SpanNotAcceptor<P>>) -> Self {
    Self {
      inner: SpanQuerySpansKind::Not(Box::new(spans)),
    }
  }

  pub(crate) fn from_payload_check(spans: FilterSpans<Self, PayloadChecker>) -> Self {
    Self {
      inner: SpanQuerySpansKind::PayloadCheck(Box::new(spans)),
    }
  }

  pub(super) fn from_position_range(spans: FilterSpans<Self, SpanPositionRangeQuery>) -> Self {
    Self {
      inner: SpanQuerySpansKind::PositionRange(Box::new(spans)),
    }
  }

  pub(super) fn from_first(spans: FilterSpans<Self, SpanFirstQuery>) -> Self {
    Self {
      inner: SpanQuerySpansKind::First(Box::new(spans)),
    }
  }

  pub(super) fn from_within(spans: ContainSpans<P, false>) -> Self {
    Self {
      inner: SpanQuerySpansKind::Within(Box::new(spans)),
    }
  }

  pub(super) fn from_containing(spans: ContainSpans<P, true>) -> Self {
    Self {
      inner: SpanQuerySpansKind::Containing(Box::new(spans)),
    }
  }

  pub(super) fn from_gap(spans: GapSpans) -> Self {
    Self {
      inner: SpanQuerySpansKind::Gap(spans),
    }
  }

  #[cfg(test)]
  pub(crate) fn from_asserting(spans: AssertingSpans<Self>) -> Self {
    Self {
      inner: SpanQuerySpansKind::Asserting(Box::new(spans)),
    }
  }

  pub(super) fn as_gap_mut(&mut self) -> Option<&mut GapSpans> {
    match &mut self.inner {
      SpanQuerySpansKind::Gap(spans) => Some(spans),
      _ => None,
    }
  }
}

macro_rules! dispatch_span_query_spans {
  ($value:expr, |$spans:ident| $body:expr) => {
    match $value {
      SpanQuerySpansKind::Term($spans) => $body,
      SpanQuerySpansKind::Or($spans) => $body,
      SpanQuerySpansKind::OrTwoPhase($spans) => $body,
      SpanQuerySpansKind::NearOrdered($spans) => $body,
      SpanQuerySpansKind::NearUnordered($spans) => $body,
      SpanQuerySpansKind::Not($spans) => $body,
      SpanQuerySpansKind::PayloadCheck($spans) => $body,
      SpanQuerySpansKind::PositionRange($spans) => $body,
      SpanQuerySpansKind::First($spans) => $body,
      SpanQuerySpansKind::Within($spans) => $body,
      SpanQuerySpansKind::Containing($spans) => $body,
      SpanQuerySpansKind::Gap($spans) => $body,
      #[cfg(test)]
      SpanQuerySpansKind::Asserting($spans) => $body,
    }
  };
}

impl<P: PostingsEnum> Display for SpanQuerySpans<P> {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    dispatch_span_query_spans!(&self.inner, |spans| Display::fmt(spans, formatter))
  }
}

impl<P: PostingsEnum> DocIdSetIteratorExtensions for SpanQuerySpans<P> {}

impl<P: PostingsEnum> BitSetIteratorAccess for SpanQuerySpans<P> {}

impl<P: PostingsEnum> ApproximationBitSetAccess for SpanQuerySpans<P> {
  fn approx_is_bit_iter(&self) -> bool {
    self.is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.bit_set_length()
  }
}

impl<P: PostingsEnum> DocIdSetIterator for SpanQuerySpans<P> {
  fn next_doc(&mut self) -> Result<i32> {
    dispatch_span_query_spans!(&mut self.inner, |spans| spans.next_doc())
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    dispatch_span_query_spans!(&mut self.inner, |spans| spans.advance(target))
  }

  fn doc_id(&self) -> i32 {
    dispatch_span_query_spans!(&self.inner, |spans| spans.doc_id())
  }

  fn cost(&self) -> Result<i64> {
    dispatch_span_query_spans!(&self.inner, |spans| spans.cost())
  }
}

impl<P: PostingsEnum> ApproximationDISI for SpanQuerySpans<P> {
  fn approx_next_doc(&mut self) -> Result<i32> {
    dispatch_span_query_spans!(&mut self.inner, |spans| spans.approx_next_doc())
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    dispatch_span_query_spans!(&mut self.inner, |spans| spans.approx_advance(target))
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    dispatch_span_query_spans!(&mut self.inner, |spans| spans.approx_slow_advance(target))
  }

  fn approx_doc_id(&self) -> i32 {
    dispatch_span_query_spans!(&self.inner, |spans| spans.approx_doc_id())
  }

  fn approx_cost(&self) -> Result<i64> {
    dispatch_span_query_spans!(&self.inner, |spans| spans.approx_cost())
  }
}

impl<P: PostingsEnum> TwoPhaseIterator for SpanQuerySpans<P> {
  fn matches(&mut self) -> Result<bool> {
    dispatch_span_query_spans!(&mut self.inner, |spans| spans.matches())
  }

  fn match_cost(&self) -> f32 {
    dispatch_span_query_spans!(&self.inner, |spans| spans.match_cost())
  }
}

impl<P: PostingsEnum> Spans for SpanQuerySpans<P> {
  fn has_two_phase_iterator(&self) -> bool {
    match &self.inner {
      SpanQuerySpansKind::OrTwoPhase(_)
      | SpanQuerySpansKind::NearOrdered(_)
      | SpanQuerySpansKind::NearUnordered(_)
      | SpanQuerySpansKind::Not(_)
      | SpanQuerySpansKind::PayloadCheck(_)
      | SpanQuerySpansKind::PositionRange(_)
      | SpanQuerySpansKind::First(_)
      | SpanQuerySpansKind::Within(_)
      | SpanQuerySpansKind::Containing(_) => true,
      #[cfg(test)]
      SpanQuerySpansKind::Asserting(spans) => spans.has_two_phase_iterator(),
      _ => false,
    }
  }

  #[cfg(not(test))]
  fn as_two_phase_iterator(&mut self) -> Option<impl TwoPhaseIterator + '_> {
    match &mut self.inner {
      SpanQuerySpansKind::OrTwoPhase(spans) => Some(TwoPhaseIteratorEnum9::A(spans)),
      SpanQuerySpansKind::NearOrdered(spans) => Some(TwoPhaseIteratorEnum9::B(spans)),
      SpanQuerySpansKind::NearUnordered(spans) => Some(TwoPhaseIteratorEnum9::C(spans)),
      SpanQuerySpansKind::Not(spans) => Some(TwoPhaseIteratorEnum9::D(spans.as_mut())),
      SpanQuerySpansKind::PositionRange(spans) => Some(TwoPhaseIteratorEnum9::E(spans.as_mut())),
      SpanQuerySpansKind::First(spans) => Some(TwoPhaseIteratorEnum9::F(spans.as_mut())),
      SpanQuerySpansKind::Within(spans) => Some(TwoPhaseIteratorEnum9::G(spans.as_mut())),
      SpanQuerySpansKind::Containing(spans) => Some(TwoPhaseIteratorEnum9::H(spans.as_mut())),
      SpanQuerySpansKind::PayloadCheck(spans) => Some(TwoPhaseIteratorEnum9::I(spans.as_mut())),
      _ => None,
    }
  }

  fn positions_cost(&self) -> f32 {
    dispatch_span_query_spans!(&self.inner, |spans| spans.positions_cost())
  }

  fn next_start_position(&mut self) -> Result<i32> {
    dispatch_span_query_spans!(&mut self.inner, |spans| spans.next_start_position())
  }

  fn start_position(&self) -> i32 {
    dispatch_span_query_spans!(&self.inner, |spans| spans.start_position())
  }

  fn end_position(&self) -> i32 {
    dispatch_span_query_spans!(&self.inner, |spans| spans.end_position())
  }

  fn width(&self) -> i32 {
    dispatch_span_query_spans!(&self.inner, |spans| spans.width())
  }

  fn collect<V: SpanCollector>(&mut self, collector: &mut V) -> Result<()> {
    dispatch_span_query_spans!(&mut self.inner, |spans| spans.collect(collector))
  }

  fn do_start_current_doc(&mut self) -> Result<()> {
    dispatch_span_query_spans!(&mut self.inner, |spans| spans.do_start_current_doc())
  }

  fn do_current_spans(&mut self) -> Result<()> {
    dispatch_span_query_spans!(&mut self.inner, |spans| spans.do_current_spans())
  }
}
