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
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::boolean_clause::Occur;
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions,
};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase, QueryRef};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::span_disi_priority_queue::SpanDisiPriorityQueue;
use crate::queries::span::span_disi_wrapper::SpanDisiWrapper;
use crate::queries::span::span_disjunction_disi_approximation::SpanDisjunctionDISIApproximation;
use crate::queries::span::span_position_queue::{
  SpanPosition, SpanPositionComparator, SpanPositionQueue,
};
use crate::queries::span::span_query::{
  SpanQuery, SpanQueryEnum, SpanQueryWeight, get_term_states,
};
use crate::queries::span::span_weight::{Postings, SpanWeight, SpanWeightBase};
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use crate::queries::span::term_spans::TermSpans;
use std::cell::{Cell, OnceCell};
use std::collections::BTreeMap;
use std::fmt::{Debug, Display, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Matches the union of its clauses.
#[derive(Clone)]
pub struct SpanOrQuery {
  id: Identity,
  clauses: Arc<Vec<SpanQueryEnum>>,
  field: Option<Arc<str>>,
}

impl SpanOrQuery {
  /// Constructs a SpanOrQuery merging the provided clauses, which must have the same field.
  pub fn new<I: IntoIterator<Item = SpanQueryEnum>>(clauses: I) -> Result<Self> {
    let clauses = clauses.into_iter();
    let mut query = Self {
      id: Identity::new(),
      clauses: Arc::new(Vec::with_capacity(clauses.size_hint().0)),
      field: None,
    };
    for clause in clauses {
      query.add_clause(clause)?;
    }
    Ok(query)
  }

  /// Adds a clause to this query.
  fn add_clause(&mut self, clause: SpanQueryEnum) -> Result<()> {
    if self.field.is_none() {
      self.field = clause.get_field().map(Arc::from);
    } else if clause
      .get_field()
      .is_some_and(|field| Some(field) != self.field.as_deref())
    {
      return Err(LuceneError::illegal_argument(
        "Clauses must have same field.",
      ));
    }
    Arc::make_mut(&mut self.clauses).push(clause);
    Ok(())
  }

  /// Returns the clauses whose spans are matched.
  pub fn get_clauses(&self) -> &[SpanQueryEnum] {
    self.clauses.as_slice()
  }
}

impl SpanQuery for SpanOrQuery {
  fn get_field(&self) -> Option<&str> {
    self.field.as_deref()
  }
}

impl QueryBase for SpanOrQuery {
  type Weight<IRC, SIM>
    = SpanWeight<SpanOrWeight<SIM>, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let mut rewritten = Self::new([])?;
    let mut actually_rewritten = false;
    for clause in self.get_clauses() {
      let query = match clause.rewrite(searcher)? {
        Some(query) => {
          actually_rewritten = true;
          query
        },
        None => clause.clone(),
      };
      rewritten.add_clause(query)?;
    }
    Ok(actually_rewritten.then(|| rewritten.into()))
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    if !visitor.accept_optional_field(self.get_field()) {
      return Ok(());
    }
    let mut visitor = visitor.get_sub_visitor(Occur::Should, self.into());
    for clause in self.get_clauses() {
      clause.visit(&mut visitor)?;
    }
    Ok(())
  }

  fn to_string(&self, field: &str) -> Result<String> {
    let mut buffer = String::from("spanOr([");
    let mut clauses = self.clauses.iter().peekable();
    while let Some(clause) = clauses.next() {
      buffer.push_str(&clause.to_string(field)?);
      if clauses.peek().is_some() {
        buffer.push_str(", ");
      }
    }
    buffer.push_str("])");
    Ok(buffer)
  }

  fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let mut sub_weights = Vec::with_capacity(self.clauses.len());
    for query in self.get_clauses() {
      sub_weights.push(query.clone().create_weight(searcher, score_mode, boost)?);
    }
    let terms = score_mode
      .needs_scores()
      .then(|| get_term_states(&sub_weights));
    SpanOrWeight::new(self, searcher, terms.as_ref(), sub_weights, boost)
  }
}

impl PartialEq for SpanOrQuery {
  fn eq(&self, other: &Self) -> bool {
    self.clauses == other.clauses
  }
}

impl Eq for SpanOrQuery {}

impl Hash for SpanOrQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.clauses.hash(state);
  }
}

impl Debug for SpanOrQuery {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for SpanOrQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for SpanOrQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

/// Creates scorer instances for a SpanOrQuery.
///
/// @lucene.internal
pub struct SpanOrWeight<SIM: Similarity> {
  query: Arc<SpanOrQuery>,
  sub_weights: Vec<SpanQueryWeight<SIM>>,
}

impl<SIM: Similarity> SpanOrWeight<SIM> {
  fn new<IRC: IndexReaderContext + 'static>(
    query: SpanOrQuery,
    searcher: &IndexSearcher<IRC, SIM>,
    terms: Option<&BTreeMap<Arc<Term>, Arc<TermStates>>>,
    sub_weights: Vec<SpanQueryWeight<SIM>>,
    boost: f32,
  ) -> Result<SpanWeight<Self, SIM>> {
    SpanWeight::new(
      Self {
        query: Arc::new(query),
        sub_weights,
      },
      searcher,
      terms,
      boost,
    )
  }
}

impl<SIM: Similarity> SpanWeightBase for SpanOrWeight<SIM> {
  type Spans<LR: LeafReader> = SpanOrSpans<LRPosting<LR>>;

  fn get_field(&self) -> Option<&str> {
    self.query.get_field()
  }

  fn is_cacheable<LR: LeafReader>(&self, context: &LeafReaderContext<LR>) -> Result<bool> {
    for weight in &self.sub_weights {
      if !weight.is_cacheable(context)? {
        return Ok(false);
      }
    }
    Ok(true)
  }

  fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {
    for weight in &self.sub_weights {
      weight.extract_term_states(contexts);
    }
  }

  fn get_spans<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    required_postings: Postings,
  ) -> Result<Option<Self::Spans<LR>>> {
    let mut sub_spans = Vec::with_capacity(self.query.clauses.len());
    for weight in &self.sub_weights {
      let spans = match weight {
        SpanQueryWeight::Term(weight) => weight
          .get_spans(context, required_postings)?
          .map(SpanOrSpans::from_term),
        SpanQueryWeight::Or(weight) => weight.get_spans(context, required_postings)?,
      };
      if let Some(spans) = spans {
        sub_spans.push(spans);
      }
    }

    match sub_spans.len() {
      0 => Ok(None),
      1 => Ok(sub_spans.pop()),
      _ => SpanOrSpans::disjunction(sub_spans, Arc::clone(&self.query)).map(Some),
    }
  }

  fn get_query(&self) -> QueryRef<'_> {
    self.query.as_ref().into()
  }
}

/// Spans created by a span disjunction. A disjunction with only one matching
/// child returns that child's spans directly through the same Rust type.
pub struct SpanOrSpans<P> {
  inner: SpanOrSpansKind<P>,
}

enum SpanOrSpansKind<P> {
  Term(TermSpans<P>),
  Or(SpanOrIterator<P, false>),
  OrTwoPhase(SpanOrIterator<P, true>),
}

impl<P: PostingsEnum> SpanOrSpans<P> {
  pub(crate) fn from_term(spans: TermSpans<P>) -> Self {
    Self {
      inner: SpanOrSpansKind::Term(spans),
    }
  }

  fn disjunction(sub_spans: Vec<Self>, query: Arc<SpanOrQuery>) -> Result<Self> {
    debug_assert!(sub_spans.len() >= 2);
    let sub_spans_len = sub_spans.len();
    let mut wrappers = Vec::with_capacity(sub_spans_len);
    let mut by_doc_queue = SpanDisiPriorityQueue::new(sub_spans_len);
    let mut has_two_phase = false;
    let mut approximation_cost = 0i64;
    for spans in sub_spans {
      let wrapped = SpanDisiWrapper::new(spans)?;
      has_two_phase |= wrapped.has_two_phase;
      approximation_cost = approximation_cost.wrapping_add(wrapped.cost);
      let index = wrappers.len();
      wrappers.push(wrapped);
      by_doc_queue.add(index, &wrappers);
    }

    // Do not prepopulate.
    let by_position_queue = SpanPositionQueue::new(sub_spans_len, SpanPositionComparator)?;
    let inner = if has_two_phase {
      // The child cursors and their cost weights are fixed. Accumulate in the
      // initial document queue order, as in Java's asTwoPhaseIterator.
      let mut sum_match_cost = 0.0;
      let mut sum_approx_cost = 0i64;
      for index in by_doc_queue.iterator() {
        let wrapper = &wrappers[index];
        if wrapper.has_two_phase {
          let cost_weight = wrapper.cost.max(1);
          sum_match_cost += wrapper.spans.match_cost() * cost_weight as f32;
          sum_approx_cost = sum_approx_cost.wrapping_add(cost_weight);
        }
      }
      SpanOrSpansKind::OrTwoPhase(SpanOrIterator::new(
        query,
        wrappers,
        by_doc_queue,
        by_position_queue,
        approximation_cost,
        sum_match_cost / sum_approx_cost as f32,
      ))
    } else {
      SpanOrSpansKind::Or(SpanOrIterator::new(
        query,
        wrappers,
        by_doc_queue,
        by_position_queue,
        approximation_cost,
        0.0,
      ))
    };
    Ok(Self { inner })
  }
}

macro_rules! dispatch_or_spans {
  ($value:expr, |$spans:ident| $body:expr) => {
    match $value {
      SpanOrSpansKind::Term($spans) => $body,
      SpanOrSpansKind::Or($spans) => $body,
      SpanOrSpansKind::OrTwoPhase($spans) => $body,
    }
  };
}

impl<P: PostingsEnum> Display for SpanOrSpans<P> {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    dispatch_or_spans!(&self.inner, |spans| Display::fmt(spans, formatter))
  }
}

impl<P: PostingsEnum> DocIdSetIteratorExtensions for SpanOrSpans<P> {}

impl<P: PostingsEnum> BitSetIteratorAccess for SpanOrSpans<P> {}

impl<P: PostingsEnum> DocIdSetIterator for SpanOrSpans<P> {
  fn next_doc(&mut self) -> Result<i32> {
    dispatch_or_spans!(&mut self.inner, |spans| spans.next_doc())
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    dispatch_or_spans!(&mut self.inner, |spans| spans.advance(target))
  }

  fn doc_id(&self) -> i32 {
    dispatch_or_spans!(&self.inner, |spans| spans.doc_id())
  }

  fn cost(&self) -> Result<i64> {
    dispatch_or_spans!(&self.inner, |spans| spans.cost())
  }
}

impl<P: PostingsEnum> ApproximationDISI for SpanOrSpans<P> {
  fn approx_next_doc(&mut self) -> Result<i32> {
    dispatch_or_spans!(&mut self.inner, |spans| spans.approx_next_doc())
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    dispatch_or_spans!(&mut self.inner, |spans| spans.approx_advance(target))
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    dispatch_or_spans!(&mut self.inner, |spans| spans.approx_slow_advance(target))
  }

  fn approx_doc_id(&self) -> i32 {
    dispatch_or_spans!(&self.inner, |spans| spans.approx_doc_id())
  }

  fn approx_cost(&self) -> Result<i64> {
    dispatch_or_spans!(&self.inner, |spans| spans.approx_cost())
  }
}

impl<P: PostingsEnum> TwoPhaseIterator for SpanOrSpans<P> {
  fn matches(&mut self) -> Result<bool> {
    dispatch_or_spans!(&mut self.inner, |spans| spans.matches())
  }

  fn match_cost(&self) -> f32 {
    dispatch_or_spans!(&self.inner, |spans| spans.match_cost())
  }
}

impl<P: PostingsEnum> Spans for SpanOrSpans<P> {
  fn has_two_phase_iterator(&self) -> bool {
    matches!(self.inner, SpanOrSpansKind::OrTwoPhase(_))
  }

  fn as_two_phase_iterator(&mut self) -> Option<impl TwoPhaseIterator + '_> {
    match &mut self.inner {
      SpanOrSpansKind::OrTwoPhase(spans) => Some(spans),
      _ => None,
    }
  }

  fn positions_cost(&self) -> f32 {
    dispatch_or_spans!(&self.inner, |spans| spans.positions_cost())
  }

  fn next_start_position(&mut self) -> Result<i32> {
    dispatch_or_spans!(&mut self.inner, |spans| spans.next_start_position())
  }

  fn start_position(&self) -> i32 {
    dispatch_or_spans!(&self.inner, |spans| spans.start_position())
  }

  fn end_position(&self) -> i32 {
    dispatch_or_spans!(&self.inner, |spans| spans.end_position())
  }

  fn width(&self) -> i32 {
    dispatch_or_spans!(&self.inner, |spans| spans.width())
  }

  fn collect<V: SpanCollector>(&mut self, collector: &mut V) -> Result<()> {
    dispatch_or_spans!(&mut self.inner, |spans| spans.collect(collector))
  }

  fn do_start_current_doc(&mut self) -> Result<()> {
    dispatch_or_spans!(&mut self.inner, |spans| spans.do_start_current_doc())
  }

  fn do_current_spans(&mut self) -> Result<()> {
    dispatch_or_spans!(&mut self.inner, |spans| spans.do_current_spans())
  }
}

/// The anonymous Spans returned by SpanOrWeight.getSpans in Java.
///
/// A single vector owns the child cursors. The document and position queues
/// refer to them by index, and the approximation borrows the same cursors.
/// The two-phase mode is selected before the disjunction starts iterating.
struct SpanOrIterator<P, const TWO_PHASE: bool> {
  query: Arc<SpanOrQuery>,
  sub_spans: Vec<SpanDisiWrapper<SpanOrSpans<P>>>,
  by_doc_queue: SpanDisiPriorityQueue,
  by_position_queue: SpanPositionQueue,
  top_position_spans: Option<usize>,
  positions_cost: OnceCell<f32>,
  match_cost: f32,
  last_doc_two_phase_matched: i32,
  approximation_cost: i64,
  cost: Cell<Option<i64>>,
}

impl<P: PostingsEnum, const TWO_PHASE: bool> SpanOrIterator<P, TWO_PHASE> {
  fn new(
    query: Arc<SpanOrQuery>,
    sub_spans: Vec<SpanDisiWrapper<SpanOrSpans<P>>>,
    by_doc_queue: SpanDisiPriorityQueue,
    by_position_queue: SpanPositionQueue,
    approximation_cost: i64,
    match_cost: f32,
  ) -> Self {
    Self {
      query,
      sub_spans,
      by_doc_queue,
      by_position_queue,
      // Position accessors return -1 until the queue provides its first position.
      top_position_spans: None,
      positions_cost: OnceCell::new(),
      match_cost,
      last_doc_two_phase_matched: -1,
      approximation_cost,
      cost: Cell::new(None),
    }
  }
}

impl<P: PostingsEnum, const TWO_PHASE: bool> DocIdSetIteratorExtensions
  for SpanOrIterator<P, TWO_PHASE>
{
}

impl<P: PostingsEnum, const TWO_PHASE: bool> BitSetIteratorAccess for SpanOrIterator<P, TWO_PHASE> {}

impl<P: PostingsEnum, const TWO_PHASE: bool> DocIdSetIterator for SpanOrIterator<P, TWO_PHASE> {
  fn next_doc(&mut self) -> Result<i32> {
    self.top_position_spans = None;
    let mut top = self.by_doc_queue.top();
    let current_doc = self.sub_spans[top].doc;
    loop {
      let wrapper = &mut self.sub_spans[top];
      wrapper.doc = wrapper.spans.next_doc()?;
      top = self.by_doc_queue.update_top(&self.sub_spans);
      let doc = self.sub_spans[top].doc;
      if doc != current_doc {
        return Ok(doc);
      }
    }
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.top_position_spans = None;
    let mut top = self.by_doc_queue.top();
    loop {
      let wrapper = &mut self.sub_spans[top];
      wrapper.doc = wrapper.spans.advance(target)?;
      top = self.by_doc_queue.update_top(&self.sub_spans);
      let doc = self.sub_spans[top].doc;
      if doc >= target {
        return Ok(doc);
      }
    }
  }

  fn doc_id(&self) -> i32 {
    self.sub_spans[self.by_doc_queue.top()].doc
  }

  fn cost(&self) -> Result<i64> {
    if let Some(cost) = self.cost.get() {
      return Ok(cost);
    }
    let mut cost = 0i64;
    for wrapper in &self.sub_spans {
      cost = cost.wrapping_add(wrapper.spans.cost()?);
    }
    self.cost.set(Some(cost));
    Ok(cost)
  }
}

impl<P: PostingsEnum, const TWO_PHASE: bool> ApproximationDISI for SpanOrIterator<P, TWO_PHASE> {
  fn approx_next_doc(&mut self) -> Result<i32> {
    if TWO_PHASE {
      self.approximation().next_doc()
    } else {
      self.next_doc()
    }
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    if TWO_PHASE {
      self.approximation().advance(target)
    } else {
      self.advance(target)
    }
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    if TWO_PHASE {
      self.approximation().slow_advance(target)
    } else {
      self.slow_advance(target)
    }
  }

  fn approx_doc_id(&self) -> i32 {
    self.doc_id()
  }

  fn approx_cost(&self) -> Result<i64> {
    if TWO_PHASE {
      Ok(self.approximation_cost)
    } else {
      self.cost()
    }
  }
}

// Neither an individual term postings cursor nor a span disjunction exposes
// bit-set random access.
macro_rules! span_or_approximation_bit_set_access {
  ($span:ident $(, $mode:ident)?) => {
    impl<P: PostingsEnum $(, const $mode: bool)?> ApproximationBitSetAccess for $span<P $(, $mode)?> {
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
  };
}

span_or_approximation_bit_set_access!(SpanOrSpans);
span_or_approximation_bit_set_access!(SpanOrIterator, TWO_PHASE);

impl<P: PostingsEnum, const TWO_PHASE: bool> TwoPhaseIterator for SpanOrIterator<P, TWO_PHASE> {
  fn matches(&mut self) -> Result<bool> {
    if TWO_PHASE {
      self.two_phase_current_doc_matches()
    } else {
      Ok(true)
    }
  }

  fn match_cost(&self) -> f32 {
    self.match_cost
  }
}

impl<P: PostingsEnum, const TWO_PHASE: bool> SpanOrIterator<P, TWO_PHASE> {
  fn approximation(&mut self) -> SpanDisjunctionDISIApproximation<'_, SpanOrSpans<P>> {
    SpanDisjunctionDISIApproximation::new(
      &mut self.by_doc_queue,
      &mut self.sub_spans,
      self.approximation_cost,
    )
  }

  fn two_phase_current_doc_matches(&mut self) -> Result<bool> {
    let mut current = self.by_doc_queue.top_list(&mut self.sub_spans);
    let current_doc = self.sub_spans[current].doc;

    // Skip the leading wrappers that fail to match the candidate document.
    while self.sub_spans[current].has_two_phase {
      let wrapper = &mut self.sub_spans[current];
      if wrapper.spans.matches()? {
        // Use these spans for positions at the current document.
        wrapper.last_approx_match_doc = current_doc;
        break;
      }

      // These spans cannot provide positions at the current document.
      wrapper.last_approx_non_match_doc = current_doc;
      let Some(next) = wrapper.next else {
        return Ok(false);
      };
      current = next;
    }

    self.last_doc_two_phase_matched = current_doc;
    self.top_position_spans = None;
    Ok(true)
  }

  // Called at the first next_start_position for the current document.
  fn fill_position_queue(&mut self) -> Result<()> {
    debug_assert_eq!(self.by_position_queue.size(), 0);
    // Add all matching spans at the current document.
    let mut current = Some(self.by_doc_queue.top_list(&mut self.sub_spans));
    while let Some(index) = current {
      let wrapper = &mut self.sub_spans[index];
      let mut spans_match = true;
      // When the disjunction found this document by approximation, confirm each
      // approximated child before taking its positions. Reuse matches or failures
      // recorded by two_phase_current_doc_matches.
      if self.last_doc_two_phase_matched == wrapper.doc && wrapper.has_two_phase {
        spans_match = wrapper.last_approx_non_match_doc != wrapper.doc
          && (wrapper.last_approx_match_doc == wrapper.doc || wrapper.spans.matches()?);
      }

      if spans_match {
        debug_assert_eq!(wrapper.spans.doc_id(), wrapper.doc);
        debug_assert_eq!(wrapper.spans.start_position(), -1);
        wrapper.spans.next_start_position()?;
        debug_assert_ne!(wrapper.spans.start_position(), NO_MORE_POSITIONS);
        self
          .by_position_queue
          .add(SpanPosition::new(index, &wrapper.spans))?;
      }
      current = wrapper.next;
    }
    debug_assert!(self.by_position_queue.size() > 0);
    Ok(())
  }
}

impl<P: PostingsEnum, const TWO_PHASE: bool> Spans for SpanOrIterator<P, TWO_PHASE> {
  fn has_two_phase_iterator(&self) -> bool {
    TWO_PHASE
  }

  fn positions_cost(&self) -> f32 {
    // Used when as_two_phase_iterator returns None because none of the child
    // spans supports approximation.
    debug_assert!(!TWO_PHASE);
    let cost = *self.positions_cost.get_or_init(|| {
      let mut sum_positions_cost = 0.0;
      let mut sum_cost = 0i64;
      // All wrappers start at doc -1, so insertion order is the initial heap
      // order. Keep that order even after advancing the document queue.
      for wrapper in &self.sub_spans {
        let cost_weight = wrapper.cost.max(1);
        sum_positions_cost += wrapper.spans.positions_cost() * cost_weight as f32;
        sum_cost = sum_cost.wrapping_add(cost_weight);
      }
      sum_positions_cost / sum_cost as f32
    });
    debug_assert!(cost > 0.0);
    cost
  }

  fn next_start_position(&mut self) -> Result<i32> {
    match self.top_position_spans {
      None => {
        self.by_position_queue.clear();
        // Fill the queue at the first position.
        self.fill_position_queue()?;
        self.top_position_spans = self.by_position_queue.top().map(|entry| entry.index);
      },
      Some(top) => {
        let spans = &mut self.sub_spans[top].spans;
        spans.next_start_position()?;
        // Refresh the cached position keys before the heap compares this child again.
        let entry = self
          .by_position_queue
          .update_top_with_new_top(SpanPosition::new(top, spans))?;
        self.top_position_spans = Some(entry.index);
      },
    }
    Ok(self.start_position())
  }

  fn start_position(&self) -> i32 {
    self
      .top_position_spans
      .map_or(-1, |top| self.sub_spans[top].spans.start_position())
  }

  fn end_position(&self) -> i32 {
    self
      .top_position_spans
      .map_or(-1, |top| self.sub_spans[top].spans.end_position())
  }

  fn width(&self) -> i32 {
    let top = expect_invariant!(
      self.top_position_spans,
      "width is only called while the disjunction is positioned at a span"
    );
    self.sub_spans[top].spans.width()
  }

  fn collect<V: SpanCollector>(&mut self, collector: &mut V) -> Result<()> {
    if let Some(top) = self.top_position_spans {
      self.sub_spans[top].spans.collect(collector)?;
    }
    Ok(())
  }
}

impl<P: PostingsEnum, const TWO_PHASE: bool> Display for SpanOrIterator<P, TWO_PHASE> {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      formatter,
      "spanOr({:?})@{}: {} - {}",
      self.query,
      self.doc_id(),
      self.start_position(),
      self.end_position()
    )
  }
}
