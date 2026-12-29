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

use super::payload_matcher::PayloadMatcher;
use super::payload_matcher_factory::{PayloadMatcherEnum, create_matcher_for_op_and_type};
use crate::core::index::bytes_ref::{BytesRef, BytesRefValue};
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::{LRNormNumericDocValues, LRPosting, LeafReader};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::index::terms::Terms;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase, QueryRef, QueryWeightMatches};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::{Similarity, SimilaritySimScorer};
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::queries::span::filter_spans::{AcceptStatus, FilterSpans, SpanAcceptor};
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::span_query::{
  SpanQuery, SpanQueryEnum, SpanQuerySpans, SpanQueryWeight, get_term_states,
};
use crate::queries::span::span_scorer::SpanScorer;
use crate::queries::span::span_weight::{Postings, SpanWeight, SpanWeightBase};
use crate::queries::span::spans::Spans;
use std::collections::BTreeMap;
use std::fmt::{self, Debug, Display, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Keeps only span matches whose collected payloads match the supplied sequence.
#[derive(Clone)]
pub struct SpanPayloadCheckQuery {
  id: Identity,
  payload_to_match: Arc<[Option<BytesRef<Vec<u8>>>]>,
  match_query: Arc<SpanQueryEnum>,
  operation: MatchOperation,
  payload_type: PayloadType,
}

/// Controls how the payload bytes are decoded for inequality comparisons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PayloadType {
  /// A four-byte integer in big-endian order.
  Int,
  /// A four-byte IEEE 754 floating point number in big-endian order.
  Float,
  /// A UTF-8 string. Inequality comparisons decode malformed UTF-8 with replacement characters.
  String,
}

impl Display for PayloadType {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(match self {
      Self::Int => "INT",
      Self::Float => "FLOAT",
      Self::String => "STRING",
    })
  }
}

/// Specifies how the payload is compared with the reference value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MatchOperation {
  /// Binary equality of the byte arrays, the default operation.
  Eq,
  /// The payload value is greater than the reference.
  Gt,
  /// The payload value is greater than or equal to the reference.
  Gte,
  /// The payload value is less than the reference.
  Lt,
  /// The payload value is less than or equal to the reference.
  Lte,
}

impl Display for MatchOperation {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(match self {
      Self::Eq => "EQ",
      Self::Gt => "GT",
      Self::Gte => "GTE",
      Self::Lt => "LT",
      Self::Lte => "LTE",
    })
  }
}

impl SpanPayloadCheckQuery {
  /// Compares the payloads collected from `match_query` with `payload_to_match`
  /// for byte equality at each position.
  /// An expected `None` matches an absent payload at that position.
  pub fn new(match_query: SpanQueryEnum, payload_to_match: Vec<Option<BytesRef<Vec<u8>>>>) -> Self {
    Self::with_operation(
      match_query,
      payload_to_match,
      PayloadType::String,
      MatchOperation::Eq,
    )
  }

  /// Checks the payloads collected from `match_query` against `payload_to_match`.
  /// [`PayloadType`] selects string, integer, or float decoding for the
  /// [`MatchOperation`] (`Lt`, `Lte`, `Gt`, `Gte`, or `Eq`). The default
  /// operation in [`Self::new`] is equality, which compares bytes for all types.
  pub fn with_operation(
    match_query: SpanQueryEnum,
    payload_to_match: Vec<Option<BytesRef<Vec<u8>>>>,
    payload_type: PayloadType,
    operation: MatchOperation,
  ) -> Self {
    Self {
      id: Identity::new(),
      payload_to_match: payload_to_match.into(),
      match_query: Arc::new(match_query),
      operation,
      payload_type,
    }
  }
}

impl SpanQuery for SpanPayloadCheckQuery {
  fn get_field(&self) -> Option<&str> {
    self.match_query.get_field()
  }
}

impl QueryBase for SpanPayloadCheckQuery {
  type Weight<IRC, SIM>
    = SpanPayloadCheckWeight<SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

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
    let match_weight = self
      .match_query
      .as_ref()
      .clone()
      .create_weight(searcher, score_mode, boost)?;
    let terms = score_mode
      .needs_scores()
      .then(|| get_term_states(std::slice::from_ref(&match_weight)));
    SpanPayloadCheckWeight::new(self, searcher, terms.as_ref(), match_weight, boost)
  }

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let rewritten = self.match_query.rewrite_query(searcher)?;
    Ok(
      rewritten
        .and_then(SpanQueryEnum::from_query)
        .map(|match_query| {
          Self {
            id: Identity::new(),
            payload_to_match: Arc::clone(&self.payload_to_match),
            match_query: Arc::new(match_query),
            payload_type: self.payload_type,
            operation: self.operation,
          }
          .into()
        }),
    )
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    if visitor.accept_optional_field(self.get_field()) {
      self
        .match_query
        .visit(&mut visitor.get_sub_visitor(Occur::Must, self.into()))?;
    }
    Ok(())
  }

  fn to_string(&self, field: &str) -> Result<String> {
    let mut buffer = String::from("SpanPayloadCheckQuery(");
    buffer.push_str(&self.match_query.to_string(field)?);
    buffer.push_str(", payloadRef: ");
    for bytes in self.payload_to_match.iter() {
      if let Some(bytes) = bytes {
        buffer.push_str(&Term::get_string(bytes)?);
      } else {
        // Render the valid absent-payload expectation in diagnostics.
        buffer.push_str("null");
      }
      buffer.push(';');
    }
    buffer.push_str(&format!(
      ", payloadType:{};, operation:{};)",
      self.payload_type, self.operation
    ));
    Ok(buffer)
  }
}

/// Weight that obtains spans through a `PayloadChecker` acting as a span collector.
pub struct SpanPayloadCheckWeight<SIM: Similarity> {
  weight: SpanWeight<SpanPayloadCheckWeightBase<SIM>, SIM>,
}

impl<SIM: Similarity> SpanPayloadCheckWeight<SIM> {
  fn new<IRC: IndexReaderContext + 'static>(
    query: SpanPayloadCheckQuery,
    searcher: &IndexSearcher<IRC, SIM>,
    term_states: Option<&BTreeMap<Arc<Term>, Arc<TermStates>>>,
    match_weight: SpanQueryWeight<SIM>,
    boost: f32,
  ) -> Result<Self> {
    let base = SpanPayloadCheckWeightBase {
      query,
      match_weight: Box::new(match_weight),
    };
    Ok(Self {
      weight: SpanWeight::new(base, searcher, term_states, boost)?,
    })
  }

  pub(crate) fn get_field(&self) -> Option<&str> {
    self.weight.sub().get_field()
  }

  pub fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {
    self.weight.extract_term_states(contexts);
  }

  pub fn get_spans<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    required_postings: Postings,
  ) -> Result<Option<SpanQuerySpans<LRPosting<LR>>>> {
    self.weight.get_spans(context, required_postings)
  }

  pub fn get_sim_scorer(&self) -> Option<&Arc<SimilaritySimScorer<SIM>>> {
    self.weight.get_sim_scorer()
  }

  pub fn get_query(&self) -> QueryRef<'_> {
    self.weight.get_query()
  }

  pub(crate) fn is_leaf_cacheable<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
  ) -> Result<bool> {
    self.weight.is_leaf_cacheable(context)
  }
}

impl<IRC: IndexReaderContext, SIM: Similarity> SegmentCacheable<IRC>
  for SpanPayloadCheckWeight<SIM>
{
  fn is_cacheable(&self, context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    self.is_leaf_cacheable(context)
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for SpanPayloadCheckWeight<SIM>
{
  type ScorerSupplier = DefaultScorerSupplier<
    SpanScorer<
      SpanQuerySpans<LRPosting<IRCLeafReader<IRC>>>,
      Arc<SimilaritySimScorer<SIM>>,
      LRNormNumericDocValues<IRCLeafReader<IRC>>,
    >,
  >;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>> {
    let Some(field) = self.get_field() else {
      return Ok(None);
    };
    if let Some(terms) = context.reader().terms(field)?
      && !terms.has_positions()
    {
      return Err(LuceneError::illegal_state(format!(
        "field \"{field}\" was indexed without position data; cannot run SpanQuery (query={})",
        self.get_query().to_string("")?,
      )));
    }
    let Some(spans) = self.get_spans(context, Postings::Payloads)? else {
      return Ok(None);
    };
    let norms = context.reader().get_norm_values(field)?;
    let scorer = SpanScorer::new(spans, self.get_sim_scorer().cloned(), norms);
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }

  fn get_query(&self) -> QueryRef<'_> {
    self.get_query()
  }

  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self
      .weight
      .explain_with_scorer(context, doc, self.scorer(context, searcher)?)
  }

  fn matches<'a>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &'a IndexSearcher<IRC, SIM>,
  ) -> Result<Option<QueryWeightMatches<'a, IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.weight.matches(context, doc, searcher)
  }
}

pub(crate) struct SpanPayloadCheckWeightBase<SIM: Similarity> {
  query: SpanPayloadCheckQuery,
  match_weight: Box<SpanQueryWeight<SIM>>,
}

impl<SIM: Similarity> SpanWeightBase for SpanPayloadCheckWeightBase<SIM> {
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
    let collector = PayloadChecker::new(&self.query);
    let match_spans = self
      .match_weight
      .get_spans(context, required_postings.at_least(Postings::Payloads))?;
    Ok(
      match_spans
        .map(|spans| SpanQuerySpans::from_payload_check(FilterSpans::new(spans, collector))),
    )
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }

  fn is_cacheable<LR: LeafReader>(&self, context: &LeafReaderContext<LR>) -> Result<bool> {
    self.match_weight.is_cacheable(context)
  }
}

/// Checks the payloads collected for one candidate span in collection order.
pub(crate) struct PayloadChecker {
  upto: usize,
  matches: bool,
  payload_matcher: PayloadMatcherEnum,
  payload_to_match: Arc<[Option<BytesRef<Vec<u8>>>]>,
}

impl PayloadChecker {
  fn new(query: &SpanPayloadCheckQuery) -> Self {
    Self {
      upto: 0,
      matches: true,
      payload_matcher: create_matcher_for_op_and_type(query.payload_type, query.operation),
      payload_to_match: Arc::clone(&query.payload_to_match),
    }
  }

  fn match_status(&self) -> AcceptStatus {
    if self.matches && self.upto == self.payload_to_match.len() {
      AcceptStatus::Yes
    } else {
      AcceptStatus::No
    }
  }
}

impl SpanCollector for PayloadChecker {
  fn collect_leaf<P: PostingsEnum>(
    &mut self,
    postings: &mut P,
    _position: i32,
    _term: &Term,
  ) -> Result<()> {
    if !self.matches {
      return Ok(());
    }
    let Some(reference) = self.payload_to_match.get(self.upto) else {
      self.matches = false;
      return Ok(());
    };
    let payload = postings.get_payload()?;
    self.matches = match (reference, payload) {
      (None, None) => true,
      (Some(reference), Some(payload)) => self
        .payload_matcher
        .compare_payload(reference, &payload.as_bytes_ref())?,
      _ => false,
    };
    self.upto += 1;
    Ok(())
  }

  fn reset(&mut self) {
    self.upto = 0;
    self.matches = true;
  }
}

impl<S: Spans> SpanAcceptor<S> for PayloadChecker {
  fn accept(&mut self, candidate: &mut S) -> Result<AcceptStatus> {
    self.reset();
    candidate.collect(self)?;
    Ok(self.match_status())
  }
}

impl PartialEq for SpanPayloadCheckQuery {
  // Both operands have the same type. Compare only the query settings.
  fn eq(&self, other: &Self) -> bool {
    self.payload_to_match == other.payload_to_match
      && self.match_query == other.match_query
      && self.operation == other.operation
      && self.payload_type == other.payload_type
  }
}

impl Eq for SpanPayloadCheckQuery {}

impl Hash for SpanPayloadCheckQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.match_query.hash(state);
    self.payload_to_match.hash(state);
    self.operation.hash(state);
    self.payload_type.hash(state);
  }
}

impl Debug for SpanPayloadCheckQuery {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for SpanPayloadCheckQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for SpanPayloadCheckQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
