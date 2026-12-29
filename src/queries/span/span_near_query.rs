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
use crate::queries::span::near_spans_ordered::NearSpansOrdered;
use crate::queries::span::near_spans_unordered::NearSpansUnordered;
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::span_query::{
  SpanQuery, SpanQueryEnum, SpanQuerySpans, SpanQueryWeight, get_term_states,
};
use crate::queries::span::span_weight::{Postings, SpanWeight, SpanWeightBase};
use crate::queries::span::spans::Spans;
use std::collections::BTreeMap;
use std::fmt::{Debug, Display, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// A builder for [`SpanNearQuery`].
pub struct SpanNearQueryBuilder {
  ordered: bool,
  field: Arc<str>,
  clauses: Vec<SpanQueryEnum>,
  slop: i32,
}

impl SpanNearQueryBuilder {
  /// Constructs a builder for `field`. Set `ordered` to `true` to require
  /// matches in the order in which the clauses are added.
  pub fn new(field: &str, ordered: bool) -> Self {
    Self {
      ordered,
      field: Arc::from(field),
      clauses: Vec::new(),
      slop: 0,
    }
  }

  /// Adds a clause. Returns an error if its field differs from the builder's field.
  pub fn add_clause(&mut self, clause: SpanQueryEnum) -> Result<&mut Self> {
    if clause.get_field() != Some(self.field.as_ref()) {
      return Err(LuceneError::illegal_argument(format!(
        "Cannot add clause {} to SpanNearQuery for field {}",
        clause.to_string("")?,
        self.field,
      )));
    }
    self.clauses.push(clause);
    Ok(self)
  }

  /// Adds a gap of `width` positions after the previous clause. Only ordered
  /// near queries accept gaps.
  pub fn add_gap(&mut self, width: i32) -> Result<&mut Self> {
    if !self.ordered {
      return Err(LuceneError::illegal_argument(
        "Gaps can only be added to ordered near queries",
      ));
    }
    self
      .clauses
      .push(SpanQueryEnum::Gap(SpanGapQuery::new(&self.field, width)));
    Ok(self)
  }

  /// Sets the slop for this query.
  pub fn set_slop(&mut self, slop: i32) -> &mut Self {
    self.slop = slop;
    self
  }

  /// Builds the query from the current clauses and slop.
  pub fn build(&self) -> Result<SpanNearQuery> {
    SpanNearQuery::new(self.clauses.iter().cloned(), self.slop, self.ordered)
  }
}

/// Matches spans which are near one another. The slop limits the number of
/// intervening unmatched positions. Matches may also be required to be in order.
#[derive(Clone)]
pub struct SpanNearQuery {
  id: Identity,
  clauses: Arc<Vec<SpanQueryEnum>>,
  slop: i32,
  in_order: bool,
  field: Option<Arc<str>>,
}

impl SpanNearQuery {
  /// Returns a builder for an ordered query on the specified field.
  pub fn new_ordered_near_query(field: &str) -> SpanNearQueryBuilder {
    SpanNearQueryBuilder::new(field, true)
  }

  /// Returns a builder for an unordered query on the specified field.
  pub fn new_unordered_near_query(field: &str) -> SpanNearQueryBuilder {
    SpanNearQueryBuilder::new(field, false)
  }

  /// Matches a span from each clause with up to `slop` total unmatched
  /// positions between them. The clauses must refer to the same field.
  /// A near iterator requires at least two child spans. This is checked when
  /// the weight builds the intersection for a leaf.
  ///
  /// When `in_order` is `true`, spans must occur in the order given by
  /// `clauses_in` and cannot overlap. When it is `false`, spans may overlap
  /// and appear in any order.
  pub fn new<I: IntoIterator<Item = SpanQueryEnum>>(
    clauses_in: I,
    slop: i32,
    in_order: bool,
  ) -> Result<Self> {
    let clauses_in = clauses_in.into_iter();
    let mut clauses = Vec::with_capacity(clauses_in.size_hint().0);
    let mut field: Option<Arc<str>> = None;
    for clause in clauses_in {
      // Check that every clause with a field names the same field.
      if field.is_none() {
        field = clause.get_field().map(Arc::from);
      } else if clause
        .get_field()
        .is_some_and(|clause_field| Some(clause_field) != field.as_deref())
      {
        return Err(LuceneError::illegal_argument(
          "Clauses must have same field.",
        ));
      }
      clauses.push(clause);
    }
    Ok(Self {
      id: Identity::new(),
      clauses: Arc::new(clauses),
      slop,
      in_order,
      field,
    })
  }

  /// Returns the clauses whose spans are matched.
  pub fn get_clauses(&self) -> &[SpanQueryEnum] {
    self.clauses.as_slice()
  }

  /// Returns the maximum number of intervening unmatched positions permitted.
  pub fn get_slop(&self) -> i32 {
    self.slop
  }

  /// Returns whether matches are required to be in order.
  pub fn is_in_order(&self) -> bool {
    self.in_order
  }
}

impl SpanQuery for SpanNearQuery {
  fn get_field(&self) -> Option<&str> {
    self.field.as_deref()
  }
}

impl QueryBase for SpanNearQuery {
  type Weight<IRC, SIM>
    = SpanWeight<SpanNearWeight<SIM>, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    let mut buffer = String::from("spanNear([");
    let mut clauses = self.clauses.iter().peekable();
    while let Some(clause) = clauses.next() {
      buffer.push_str(&clause.to_string(field)?);
      if clauses.peek().is_some() {
        buffer.push_str(", ");
      }
    }
    buffer.push_str(&format!("], {}, {})", self.slop, self.in_order));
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
    for clause in self.get_clauses() {
      sub_weights.push(clause.clone().create_weight(searcher, score_mode, boost)?);
    }
    let terms = score_mode
      .needs_scores()
      .then(|| get_term_states(&sub_weights));
    SpanNearWeight::new(self, sub_weights, searcher, terms.as_ref(), boost)
  }

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let mut actually_rewritten = false;
    let mut rewritten_clauses = Vec::with_capacity(self.clauses.len());
    for clause in self.get_clauses() {
      let query = match clause.rewrite(searcher)? {
        Some(query) => {
          actually_rewritten = true;
          query
        },
        None => clause.clone(),
      };
      rewritten_clauses.push(query);
    }
    if actually_rewritten {
      let mut rewritten = self.clone();
      rewritten.id = Identity::new();
      rewritten.clauses = Arc::new(rewritten_clauses);
      return Ok(Some(rewritten.into()));
    }
    Ok(None)
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    if !visitor.accept_optional_field(self.get_field()) {
      return Ok(());
    }
    let mut visitor = visitor.get_sub_visitor(Occur::Must, self.into());
    for clause in self.get_clauses() {
      clause.visit(&mut visitor)?;
    }
    Ok(())
  }
}

impl PartialEq for SpanNearQuery {
  fn eq(&self, other: &Self) -> bool {
    self.in_order == other.in_order && self.slop == other.slop && self.clauses == other.clauses
  }
}

impl Eq for SpanNearQuery {}

impl Hash for SpanNearQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.clauses.hash(state);
    self.slop.hash(state);
    self.in_order.hash(state);
  }
}

impl Debug for SpanNearQuery {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for SpanNearQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for SpanNearQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

/// Creates scorer instances for a [`SpanNearQuery`].
///
/// The shared `SpanWeight` uses a default scorer supplier with the near
/// query's spans and the field's norms.
///
/// This API is for internal use.
pub struct SpanNearWeight<SIM: Similarity> {
  query: SpanNearQuery,
  sub_weights: Vec<SpanQueryWeight<SIM>>,
}

impl<SIM: Similarity> SpanNearWeight<SIM> {
  fn new<IRC: IndexReaderContext + 'static>(
    query: SpanNearQuery,
    sub_weights: Vec<SpanQueryWeight<SIM>>,
    searcher: &IndexSearcher<IRC, SIM>,
    terms: Option<&BTreeMap<Arc<Term>, Arc<TermStates>>>,
    boost: f32,
  ) -> Result<SpanWeight<Self, SIM>> {
    SpanWeight::new(Self { query, sub_weights }, searcher, terms, boost)
  }
}

impl<SIM: Similarity> SpanWeightBase for SpanNearWeight<SIM> {
  type Spans<LR: LeafReader> = SpanQuerySpans<LRPosting<LR>>;

  fn get_field(&self) -> Option<&str> {
    self.query.get_field()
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
    let Some(field) = self.query.get_field() else {
      return Ok(None);
    };
    if context.reader().terms(field)?.is_none() {
      return Ok(None); // field does not exist
    }

    let mut sub_spans = Vec::with_capacity(self.query.clauses.len());
    for weight in &self.sub_weights {
      if let Some(sub_span) = weight.get_spans(context, required_postings)? {
        sub_spans.push(sub_span);
      } else {
        return Ok(None); // all required
      }
    }

    // All near spans require at least two sub spans.
    let spans = if !self.query.in_order {
      SpanQuerySpans::from_unordered(NearSpansUnordered::new(self.query.slop, sub_spans)?)
    } else {
      SpanQuerySpans::from_ordered(NearSpansOrdered::new(self.query.slop, sub_spans)?)
    };
    Ok(Some(spans))
  }

  fn is_cacheable<LR: LeafReader>(&self, context: &LeafReaderContext<LR>) -> Result<bool> {
    for weight in &self.sub_weights {
      if !weight.is_cacheable(context)? {
        return Ok(false);
      }
    }
    Ok(true)
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }
}

/// An internal clause placed in a near query by [`SpanNearQueryBuilder::add_gap`].
#[doc(hidden)]
#[derive(Clone)]
pub struct SpanGapQuery {
  id: Identity,
  field: Arc<str>,
  width: i32,
}

impl SpanGapQuery {
  fn new(field: &Arc<str>, width: i32) -> Self {
    Self {
      id: Identity::new(),
      field: field.clone(),
      width,
    }
  }
}

impl SpanQuery for SpanGapQuery {
  fn get_field(&self) -> Option<&str> {
    Some(&self.field)
  }
}

impl QueryBase for SpanGapQuery {
  type Weight<IRC, SIM>
    = SpanWeight<SpanGapWeight, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    visitor.visit_leaf(self.into())
  }

  fn to_string(&self, field: &str) -> Result<String> {
    Ok(format!("SpanGap({field}:{})", self.width))
  }

  fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    SpanGapWeight::new(self, searcher, boost)
  }
}

/// Internal weight for the gap clause exposed through the Rust query types.
#[doc(hidden)]
pub struct SpanGapWeight {
  query: SpanGapQuery,
}

impl SpanGapWeight {
  fn new<IRC, SIM>(
    query: SpanGapQuery,
    searcher: &IndexSearcher<IRC, SIM>,
    boost: f32,
  ) -> Result<SpanWeight<Self, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
  {
    SpanWeight::new(Self { query }, searcher, None, boost)
  }
}

impl SpanWeightBase for SpanGapWeight {
  type Spans<LR: LeafReader> = SpanQuerySpans<LRPosting<LR>>;

  fn get_field(&self) -> Option<&str> {
    self.query.get_field()
  }

  fn extract_term_states(&self, _contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {}

  fn get_spans<LR: LeafReader>(
    &self,
    _context: &LeafReaderContext<LR>,
    _required_postings: Postings,
  ) -> Result<Option<Self::Spans<LR>>> {
    Ok(Some(SpanQuerySpans::from_gap(GapSpans::new(
      self.query.width,
    ))))
  }

  fn is_cacheable<LR: LeafReader>(&self, _context: &LeafReaderContext<LR>) -> Result<bool> {
    Ok(true)
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }
}

impl PartialEq for SpanGapQuery {
  fn eq(&self, other: &Self) -> bool {
    self.width == other.width && self.field == other.field
  }
}

impl Eq for SpanGapQuery {}

impl Hash for SpanGapQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.width.hash(state);
    self.field.hash(state);
  }
}

impl Debug for SpanGapQuery {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for SpanGapQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for SpanGapQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

pub(super) struct GapSpans {
  doc: i32,
  pos: i32,
  width: i32,
}

impl GapSpans {
  fn new(width: i32) -> Self {
    Self {
      doc: -1,
      pos: -1,
      width,
    }
  }

  pub(super) fn skip_to_position(&mut self, position: i32) -> i32 {
    self.pos = position;
    self.pos
  }
}

impl Spans for GapSpans {
  fn next_start_position(&mut self) -> Result<i32> {
    self.pos = self.pos.wrapping_add(1);
    Ok(self.pos)
  }

  fn start_position(&self) -> i32 {
    self.pos
  }

  fn end_position(&self) -> i32 {
    self.pos.wrapping_add(self.width)
  }

  fn width(&self) -> i32 {
    self.width
  }

  fn collect<V: SpanCollector>(&mut self, _collector: &mut V) -> Result<()> {
    Ok(())
  }

  fn positions_cost(&self) -> f32 {
    0.0
  }
}

impl DocIdSetIteratorExtensions for GapSpans {}
impl BitSetIteratorAccess for GapSpans {}

impl DocIdSetIterator for GapSpans {
  fn doc_id(&self) -> i32 {
    self.doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.pos = -1;
    self.doc = self.doc.wrapping_add(1);
    Ok(self.doc)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.pos = -1;
    self.doc = target;
    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok(0)
  }
}

impl ApproximationDISI for GapSpans {
  fn approx_doc_id(&self) -> i32 {
    self.doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.cost()
  }
}

impl ApproximationBitSetAccess for GapSpans {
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

impl TwoPhaseIterator for GapSpans {
  fn matches(&mut self) -> Result<bool> {
    Ok(true)
  }

  fn match_cost(&self) -> f32 {
    0.0
  }
}

impl Display for GapSpans {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      formatter,
      "GapSpans(doc={},start={},end={})",
      self.doc_id(),
      self.start_position(),
      self.end_position(),
    )
  }
}
