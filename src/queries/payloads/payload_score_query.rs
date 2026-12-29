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

use super::average_payload_function::AveragePayloadFunction;
use super::max_payload_function::MaxPayloadFunction;
use super::min_payload_function::MinPayloadFunction;
use super::payload_decoder::{
  CustomPayloadDecoder, FloatPayloadDecoder, PayloadDecoder, PayloadFactorDecoder,
};
use super::payload_function::{CustomPayloadFunction, PayloadFunction, PayloadFunctionEnum};
use super::sum_payload_function::SumPayloadFunction;
use crate::core::index::bytes_ref::BytesRefValue;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::{LRNormNumericDocValues, LRPosting, LeafReader};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::boolean_clause::Occur;
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions,
};
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase, QueryRef, QueryWeight, QueryWeightMatches};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, ScorerEnum2, ScorerEnum4, TwoPhaseState};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::{
  SimScorer, Similarity, SimilaritySimScorer,
};
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::queries::span::filter_spans::{AcceptStatus, FilterSpans, SpanAcceptor};
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::span_query::{SpanQuery, SpanQueryEnum, SpanQuerySpans, SpanQueryWeight};
use crate::queries::span::span_scorer::SpanScorer;
use crate::queries::span::span_weight::{Postings, SpanWeight, SpanWeightBase};
use crate::queries::span::spans::Spans;
use std::collections::BTreeMap;
use std::fmt::{self, Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Uses a [`PayloadFunction`] to modify the score of a wrapped [`SpanQuery`].
/// Payloads are indexed at term positions, so a span query supplies both the
/// matching positions and their payloads. See
/// [`PAYLOADS`](crate::core::index::postings_enum::PAYLOADS).
#[derive(Clone)]
pub struct PayloadScoreQuery {
  id: Identity,
  wrapped_query: Arc<SpanQueryEnum>,
  function: PayloadFunctionEnum,
  decoder: PayloadDecoder,
  include_span_score: bool,
}

impl PayloadScoreQuery {
  /// Scores the payloads collected by `wrapped_query`.
  ///
  /// The `decoder` converts each payload to a float, and `function` combines
  /// the payload scores. When `include_span_score` is set, the query multiplies
  /// that result by the underlying span score.
  pub fn with_span_score<F: Into<PayloadFunctionEnum>>(
    wrapped_query: SpanQueryEnum,
    function: F,
    decoder: PayloadDecoder,
    include_span_score: bool,
  ) -> Self {
    Self {
      id: Identity::new(),
      wrapped_query: Arc::new(wrapped_query),
      function: function.into(),
      decoder,
      include_span_score,
    }
  }

  /// Wraps `wrapped_query` and includes its span score. The `decoder` converts
  /// payloads to floats for `function` to combine into the payload score.
  pub fn new<F: Into<PayloadFunctionEnum>>(
    wrapped_query: SpanQueryEnum,
    function: F,
    decoder: PayloadDecoder,
  ) -> Self {
    Self::with_span_score(wrapped_query, function, decoder, true)
  }
}

impl SpanQuery for PayloadScoreQuery {
  fn get_field(&self) -> Option<&str> {
    self.wrapped_query.get_field()
  }
}

impl QueryBase for PayloadScoreQuery {
  type Weight<IRC, SIM>
    = QueryWeight<IRC, SIM>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity;

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let rewritten = self.wrapped_query.rewrite_query(searcher)?;
    Ok(rewritten.and_then(SpanQueryEnum::from_query).map(|query| {
      Self::with_span_score(
        query,
        self.function.clone(),
        self.decoder.clone(),
        self.include_span_score,
      )
      .into()
    }))
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    self
      .wrapped_query
      .visit(&mut visitor.get_sub_visitor(Occur::Must, self.into()))
  }

  fn to_string(&self, field: &str) -> Result<String> {
    Ok(format!(
      "PayloadScoreQuery({}, function: {}, includeSpanScore: {})",
      self.wrapped_query.to_string(field)?,
      self.function,
      self.include_span_score,
    ))
  }

  fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self
      .create_span_weight(searcher, score_mode, boost)
      .map(SpanQueryWeight::into_query_weight)
  }
}

impl PayloadScoreQuery {
  pub(crate) fn create_span_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<SpanQueryWeight<SIM>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let inner_weight = self
      .wrapped_query
      .as_ref()
      .clone()
      .create_weight(searcher, score_mode, boost)?;
    if !score_mode.needs_scores() {
      return Ok(inner_weight);
    }
    PayloadSpanWeight::new(self, searcher, inner_weight, boost).map(SpanQueryWeight::PayloadScore)
  }
}

impl PartialEq for PayloadScoreQuery {
  fn eq(&self, other: &Self) -> bool {
    self.wrapped_query == other.wrapped_query
      && self.function == other.function
      && self.include_span_score == other.include_span_score
      && self.decoder == other.decoder
  }
}

impl Eq for PayloadScoreQuery {}

impl Hash for PayloadScoreQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.wrapped_query.hash(state);
    self.function.hash(state);
    self.decoder.hash(state);
    self.include_span_score.hash(state);
  }
}

impl Debug for PayloadScoreQuery {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
    formatter.write_str(&self.to_string("").map_err(|_| fmt::Error)?)
  }
}

impl HasIdentity for PayloadScoreQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for PayloadScoreQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

/// Weight that requests payloads and scores them for the wrapped query.
pub struct PayloadSpanWeight<SIM: Similarity> {
  weight: SpanWeight<PayloadSpanWeightBase<SIM>, SIM>,
}

impl<SIM: Similarity> PayloadSpanWeight<SIM> {
  fn new<IRC: IndexReaderContext + 'static>(
    query: PayloadScoreQuery,
    searcher: &IndexSearcher<IRC, SIM>,
    inner_weight: SpanQueryWeight<SIM>,
    boost: f32,
  ) -> Result<Self> {
    let base = PayloadSpanWeightBase {
      query,
      inner_weight: Box::new(inner_weight),
    };
    Ok(Self {
      weight: SpanWeight::new(base, searcher, None, boost)?,
    })
  }

  pub(crate) fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {
    self.weight.extract_term_states(contexts);
  }

  pub(crate) fn get_spans<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    required_postings: Postings,
  ) -> Result<Option<SpanQuerySpans<LRPosting<LR>>>> {
    self.weight.get_spans(context, required_postings)
  }

  pub(crate) fn is_leaf_cacheable<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
  ) -> Result<bool> {
    self.weight.is_leaf_cacheable(context)
  }

  pub(crate) fn get_field(&self) -> Option<&str> {
    self.weight.sub().get_field()
  }

  pub(crate) fn get_sim_scorer(&self) -> Option<&Arc<SimilaritySimScorer<SIM>>> {
    self.weight.get_sim_scorer()
  }

  pub(crate) fn get_query(&self) -> QueryRef<'_> {
    self.weight.get_query()
  }

  fn scorer_for_decoder<LR: LeafReader, D: PayloadFactorDecoder>(
    &self,
    spans: SpanQuerySpans<LRPosting<LR>>,
    norms: Option<LRNormNumericDocValues<LR>>,
    field: &str,
    decoder: D,
  ) -> PayloadAggregationScorer<LR, SIM, D>
  where
    LRPosting<LR>: 'static,
  {
    let base = self.weight.sub();
    let similarity = base.inner_weight.get_sim_scorer().cloned();
    macro_rules! scorer {
      ($function:expr) => {
        PayloadSpanScorer::new(
          PayloadSpans::new(spans, $function, decoder, field),
          similarity,
          norms,
          base.query.include_span_score,
        )
      };
    }
    match &base.query.function {
      PayloadFunctionEnum::Average => {
        ScorerEnum2::A(ScorerEnum4::A(scorer!(AveragePayloadFunction)))
      },
      PayloadFunctionEnum::Min => ScorerEnum2::A(ScorerEnum4::B(scorer!(MinPayloadFunction))),
      PayloadFunctionEnum::Max => ScorerEnum2::A(ScorerEnum4::C(scorer!(MaxPayloadFunction))),
      PayloadFunctionEnum::Sum => ScorerEnum2::A(ScorerEnum4::D(scorer!(SumPayloadFunction))),
      PayloadFunctionEnum::Custom(function) => ScorerEnum2::B(scorer!(Arc::clone(function))),
    }
  }

  fn explain_for_aggregation<IRC, D>(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
    scorer: PayloadAggregationScorer<IRCLeafReader<IRC>, SIM, D>,
  ) -> Result<Explanation>
  where
    IRC: IndexReaderContext + 'static,
    D: PayloadFactorDecoder,
    IndexSearcher<IRC, SIM>: Sync,
  {
    match scorer {
      ScorerEnum2::A(ScorerEnum4::A(scorer)) => self.explain_score(context, doc, searcher, scorer),
      ScorerEnum2::A(ScorerEnum4::B(scorer)) => self.explain_score(context, doc, searcher, scorer),
      ScorerEnum2::A(ScorerEnum4::C(scorer)) => self.explain_score(context, doc, searcher, scorer),
      ScorerEnum2::A(ScorerEnum4::D(scorer)) => self.explain_score(context, doc, searcher, scorer),
      ScorerEnum2::B(scorer) => self.explain_score(context, doc, searcher, scorer),
    }
  }

  fn explain_score<IRC, D, F>(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
    mut scorer: LeafPayloadSpanScorer<IRCLeafReader<IRC>, SIM, D, F>,
  ) -> Result<Explanation>
  where
    IRC: IndexReaderContext + 'static,
    D: PayloadFactorDecoder,
    F: PayloadFunction + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    if scorer.advance(doc)? != doc {
      return Ok(Explanation::no_match_no_details("No match"));
    }

    scorer.score()?; // Force frequency calculation.
    let payload_explanation = scorer.get_payload_explanation();
    let base = self.weight.sub();
    if base.query.include_span_score {
      let inner_explanation = base.inner_weight.explain(context, doc, searcher)?;
      return Ok(Explanation::match_(
        scorer.score_current_doc()?,
        "PayloadSpanQuery, product of:",
        [inner_explanation, payload_explanation],
      ));
    }
    Ok(scorer.get_payload_explanation())
  }
}

impl<IRC: IndexReaderContext, SIM: Similarity> SegmentCacheable<IRC> for PayloadSpanWeight<SIM> {
  fn is_cacheable(&self, context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    self.is_leaf_cacheable(context)
  }
}

type LeafPayloadSpanScorer<LR, SIM, D, F> =
  PayloadSpanScorer<LRPosting<LR>, Arc<SimilaritySimScorer<SIM>>, LRNormNumericDocValues<LR>, D, F>;

type PayloadAggregationScorer<LR, SIM, D> = ScorerEnum2<
  ScorerEnum4<
    LeafPayloadSpanScorer<LR, SIM, D, AveragePayloadFunction>,
    LeafPayloadSpanScorer<LR, SIM, D, MinPayloadFunction>,
    LeafPayloadSpanScorer<LR, SIM, D, MaxPayloadFunction>,
    LeafPayloadSpanScorer<LR, SIM, D, SumPayloadFunction>,
  >,
  LeafPayloadSpanScorer<LR, SIM, D, CustomPayloadFunction>,
>;

pub type PayloadSpanWeightScorer<LR, SIM> = ScorerEnum2<
  PayloadAggregationScorer<LR, SIM, FloatPayloadDecoder>,
  PayloadAggregationScorer<LR, SIM, CustomPayloadDecoder>,
>;

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for PayloadSpanWeight<SIM>
{
  type ScorerSupplier = DefaultScorerSupplier<PayloadSpanWeightScorer<IRCLeafReader<IRC>, SIM>>;

  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let Some(scorer) = self.scorer(context, searcher)? else {
      return Ok(Explanation::no_match_no_details("No match"));
    };
    match scorer {
      ScorerEnum2::A(scorer) => self.explain_for_aggregation(context, doc, searcher, scorer),
      ScorerEnum2::B(scorer) => self.explain_for_aggregation(context, doc, searcher, scorer),
    }
  }

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>> {
    let Some(spans) = self.get_spans(context, Postings::Payloads)? else {
      return Ok(None);
    };
    let field = self
      .get_field()
      .ok_or_else(|| LuceneError::illegal_state("payload scoring spans have no field"))?;
    let norms = context.reader().get_norm_values(field)?;
    // Select the decoder and aggregation types once for this leaf.
    let scorer = match &self.weight.sub().query.decoder {
      PayloadDecoder::Float => ScorerEnum2::A(self.scorer_for_decoder::<IRCLeafReader<IRC>, _>(
        spans,
        norms,
        field,
        FloatPayloadDecoder,
      )),
      PayloadDecoder::Custom(decoder) => ScorerEnum2::B(
        self.scorer_for_decoder::<IRCLeafReader<IRC>, _>(spans, norms, field, Arc::clone(decoder)),
      ),
    };
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }

  fn get_query(&self) -> QueryRef<'_> {
    self.get_query()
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

pub(crate) struct PayloadSpanWeightBase<SIM: Similarity> {
  query: PayloadScoreQuery,
  inner_weight: Box<SpanQueryWeight<SIM>>,
}

impl<SIM: Similarity> SpanWeightBase for PayloadSpanWeightBase<SIM> {
  type Spans<LR: LeafReader> = SpanQuerySpans<LRPosting<LR>>;

  fn get_field(&self) -> Option<&str> {
    self.query.get_field()
  }

  fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {
    self.inner_weight.extract_term_states(contexts);
  }

  fn get_spans<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    required_postings: Postings,
  ) -> Result<Option<Self::Spans<LR>>> {
    self
      .inner_weight
      .get_spans(context, required_postings.at_least(Postings::Payloads))
  }

  fn is_cacheable<LR: LeafReader>(&self, context: &LeafReaderContext<LR>) -> Result<bool> {
    self.inner_weight.is_cacheable(context)
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }
}

// PayloadSpans and PayloadSpanScorer share the exact and approximation cursors
// of their wrapped types.
macro_rules! forward_payload_cursor {
  ($name:ident<$p:ident $(, $parameter:ident: $bound:path)*>, $inner:ident) => {
    impl<$p: PostingsEnum + 'static, D: PayloadFactorDecoder, F: PayloadFunction + 'static $(, $parameter: $bound)*>
      DocIdSetIteratorExtensions for $name<$p $(, $parameter)*, D, F> {}
    impl<$p: PostingsEnum + 'static, D: PayloadFactorDecoder, F: PayloadFunction + 'static $(, $parameter: $bound)*>
      BitSetIteratorAccess for $name<$p $(, $parameter)*, D, F> {}

    impl<$p: PostingsEnum + 'static, D: PayloadFactorDecoder, F: PayloadFunction + 'static $(, $parameter: $bound)*>
      DocIdSetIterator for $name<$p $(, $parameter)*, D, F>
    {
      fn doc_id(&self) -> i32 {
        self.$inner.doc_id()
      }

      fn next_doc(&mut self) -> Result<i32> {
        self.$inner.next_doc()
      }

      fn advance(&mut self, target: i32) -> Result<i32> {
        self.$inner.advance(target)
      }

      fn slow_advance(&mut self, target: i32) -> Result<i32> {
        self.$inner.slow_advance(target)
      }

      fn cost(&self) -> Result<i64> {
        DocIdSetIterator::cost(&self.$inner)
      }
    }

    impl<$p: PostingsEnum + 'static, D: PayloadFactorDecoder, F: PayloadFunction + 'static $(, $parameter: $bound)*>
      ApproximationDISI for $name<$p $(, $parameter)*, D, F>
    {
      fn approx_doc_id(&self) -> i32 {
        self.$inner.approx_doc_id()
      }

      fn approx_next_doc(&mut self) -> Result<i32> {
        self.$inner.approx_next_doc()
      }

      fn approx_advance(&mut self, target: i32) -> Result<i32> {
        self.$inner.approx_advance(target)
      }

      fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
        self.$inner.approx_slow_advance(target)
      }

      fn approx_cost(&self) -> Result<i64> {
        self.$inner.approx_cost()
      }
    }

    impl<$p: PostingsEnum + 'static, D: PayloadFactorDecoder, F: PayloadFunction + 'static $(, $parameter: $bound)*>
      ApproximationBitSetAccess for $name<$p $(, $parameter)*, D, F>
    {
      fn approx_is_bit_iter(&self) -> bool {
        self.$inner.approx_is_bit_iter()
      }

      fn approx_get(&self, index: usize) -> Result<bool> {
        self.$inner.approx_get(index)
      }

      fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
        self.$inner.approx_set_doc_id(doc)
      }

      fn approx_bit_set_length(&self) -> Result<usize> {
        self.$inner.approx_bit_set_length()
      }
    }

    impl<$p: PostingsEnum + 'static, D: PayloadFactorDecoder, F: PayloadFunction + 'static $(, $parameter: $bound)*>
      TwoPhaseIterator for $name<$p $(, $parameter)*, D, F>
    {
      fn matches(&mut self) -> Result<bool> {
        self.$inner.matches()
      }

      fn match_cost(&self) -> f32 {
        self.$inner.match_cost()
      }
    }
  };
}

struct AcceptAllSpans;

impl<S: Spans> SpanAcceptor<S> for AcceptAllSpans {
  fn accept(&mut self, _candidate: &mut S) -> Result<AcceptStatus> {
    Ok(AcceptStatus::Yes)
  }
}

struct PayloadSpans<P: PostingsEnum, D, F> {
  inner: FilterSpans<SpanQuerySpans<P>, AcceptAllSpans>,
  collector: PayloadSpanCollector<D, F>,
}

impl<P: PostingsEnum, D, F> PayloadSpans<P, D, F> {
  fn new(spans: SpanQuerySpans<P>, function: F, decoder: D, field: &str) -> Self {
    Self {
      inner: FilterSpans::new(spans, AcceptAllSpans),
      collector: PayloadSpanCollector {
        function,
        decoder,
        field: field.into(),
        doc: -1,
        start: -1,
        end: -1,
        payloads_seen: 0,
        payload_score: 0.0,
      },
    }
  }
}

forward_payload_cursor!(PayloadSpans<P>, inner);

impl<P: PostingsEnum + 'static, D: PayloadFactorDecoder, F: PayloadFunction + 'static> Spans
  for PayloadSpans<P, D, F>
{
  fn next_start_position(&mut self) -> Result<i32> {
    self.inner.next_start_position()
  }

  fn start_position(&self) -> i32 {
    self.inner.start_position()
  }

  fn end_position(&self) -> i32 {
    self.inner.end_position()
  }

  fn width(&self) -> i32 {
    self.inner.width()
  }

  fn collect<V: SpanCollector>(&mut self, collector: &mut V) -> Result<()> {
    self.inner.collect(collector)
  }

  fn positions_cost(&self) -> f32 {
    self.inner.positions_cost()
  }

  fn has_two_phase_iterator(&self) -> bool {
    self.inner.has_two_phase_iterator()
  }

  fn do_start_current_doc(&mut self) -> Result<()> {
    self.collector.payload_score = 0.0;
    self.collector.payloads_seen = 0;
    Ok(())
  }

  fn do_current_spans(&mut self) -> Result<()> {
    self.collector.doc = self.inner.doc_id();
    self.collector.start = self.inner.start_position();
    self.collector.end = self.inner.end_position();
    self.inner.collect(&mut self.collector)
  }
}

struct PayloadSpanCollector<D, F> {
  function: F,
  decoder: D,
  field: Box<str>,
  doc: i32,
  start: i32,
  end: i32,
  payloads_seen: i32,
  payload_score: f32,
}

impl<D: PayloadFactorDecoder, F: PayloadFunction> SpanCollector for PayloadSpanCollector<D, F> {
  fn collect_leaf<P: PostingsEnum>(
    &mut self,
    postings: &mut P,
    _position: i32,
    _term: &Term,
  ) -> Result<()> {
    let payload = postings.get_payload()?;
    let reference = payload.as_ref().map(BytesRefValue::as_bytes_ref);
    let payload_factor = self.decoder.compute_payload_factor(reference.as_ref())?;
    self.payload_score = self.function.current_score(
      self.doc,
      &self.field,
      self.start,
      self.end,
      self.payloads_seen,
      self.payload_score,
      payload_factor,
    );
    self.payloads_seen = self.payloads_seen.wrapping_add(1);
    Ok(())
  }

  fn reset(&mut self) {}
}

/// Scores a matching document using its payloads and optionally its span score.
pub struct PayloadSpanScorer<P: PostingsEnum, SS, N, D, F> {
  scorer: SpanScorer<PayloadSpans<P, D, F>, SS, N>,
  include_span_score: bool,
}

impl<P, SS, N, D, F> PayloadSpanScorer<P, SS, N, D, F>
where
  P: PostingsEnum + 'static,
  SS: SimScorer,
  N: NumericDocValues,
  D: PayloadFactorDecoder,
  F: PayloadFunction + 'static,
{
  fn new(
    spans: PayloadSpans<P, D, F>,
    scorer: Option<SS>,
    norms: Option<N>,
    include_span_score: bool,
  ) -> Self {
    Self {
      scorer: SpanScorer::new(spans, scorer, norms),
      include_span_score,
    }
  }

  fn get_payload_score(&self) -> f32 {
    let collector = &self.scorer.get_spans().collector;
    let score = collector.function.doc_score(
      self.doc_id(),
      &collector.field,
      collector.payloads_seen,
      collector.payload_score,
    );
    if score >= 0.0 { score } else { 0.0 }
  }

  fn get_payload_explanation(&self) -> Explanation {
    let collector = &self.scorer.get_spans().collector;
    let explanation = collector.function.explain(
      self.doc_id(),
      &collector.field,
      collector.payloads_seen,
      collector.payload_score,
    );
    let value = explanation.get_value().to_f32().unwrap_or_default();
    if value < 0.0 {
      Explanation::match_(
        0,
        "truncated score, max of:",
        [
          Explanation::match_no_details(0.0f32, "minimum score"),
          explanation,
        ],
      )
    } else if value.is_nan() {
      Explanation::match_(
        0,
        "payload score, computed as (score == NaN ? 0 : score) since NaN is an illegal score from:",
        [explanation],
      )
    } else {
      explanation
    }
  }

  fn get_span_score(&mut self) -> Result<f32> {
    self.scorer.score_current_doc()
  }

  fn score_current_doc(&mut self) -> Result<f32> {
    if self.include_span_score {
      Ok(self.get_span_score()? * self.get_payload_score())
    } else {
      Ok(self.get_payload_score())
    }
  }
}

forward_payload_cursor!(PayloadSpanScorer<P, SS: SimScorer, N: NumericDocValues>, scorer);

impl<P: PostingsEnum, SS, N, D, F> FixedScore for PayloadSpanScorer<P, SS, N, D, F> {}

impl<P, SS, N, D, F> Scorable for PayloadSpanScorer<P, SS, N, D, F>
where
  P: PostingsEnum + 'static,
  SS: SimScorer,
  N: NumericDocValues,
  D: PayloadFactorDecoder,
  F: PayloadFunction + 'static,
{
  type Child<'a>
    = DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    self.scorer.sloppy_freq()?;
    self.score_current_doc()
  }

  fn cost(&self) -> Result<i64> {
    Scorable::cost(&self.scorer)
  }
}

impl<P, SS, N, D, F> Scorer for PayloadSpanScorer<P, SS, N, D, F>
where
  P: PostingsEnum + 'static,
  SS: SimScorer,
  N: NumericDocValues,
  D: PayloadFactorDecoder,
  F: PayloadFunction + 'static,
{
  fn scoring_doc_id(&mut self) -> Result<i32> {
    self.scorer.scoring_doc_id()
  }

  fn get_max_score(&mut self, _upto: i32) -> Result<f32> {
    Ok(f32::INFINITY)
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    self.scorer.has_two_phase_iterator()
  }
}
