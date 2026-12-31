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
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::boolean_clause::Occur;
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions,
};
use crate::core::search::double_values::{DoubleValues, WithDefaultDoubleValues, with_default};
use crate::core::search::double_values_source::{
  DoubleValuesSourceEnum, LeafDoubleValues, LeafValues, QueryDoubleValuesSource,
  QueryDoubleValuesWithEmpty, RewrittenDoubleValuesSource, WeightDoubleValuesSource,
  dispatch_leaf_values, from_query, from_scorer,
};
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{
  Query, QueryBase, QueryRef, QueryWeight, QueryWeightMatches, QueryWeightSs,
};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::accountable::Accountable;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::number::format_java_float;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::core::util::sparse_fixed_bit_set::SparseFixedBitSet;
use std::fmt::{self, Debug, Display, Formatter};
use std::hash::{Hash, Hasher};

/// Wraps a query and uses a [`DoubleValuesSource`](crate::core::search::double_values_source::DoubleValuesSource)
/// to replace or modify its score.
///
/// Documents without a value from the source receive a score of zero.
#[derive(Clone)]
pub struct FunctionScoreQuery {
  in_: Box<Query>,
  source: DoubleValuesSourceEnum,
  id: Identity,
}

impl FunctionScoreQuery {
  /// Creates a query wrapping `in_` with `source` as its source of scores.
  pub fn new(in_: Query, source: DoubleValuesSourceEnum) -> Self {
    Self {
      in_: Box::new(in_),
      source,
      id: Identity::new(),
    }
  }

  /// Returns the wrapped query.
  pub fn get_wrapped_query(&self) -> &Query {
    &self.in_
  }

  /// Returns the underlying value source.
  pub fn get_source(&self) -> &DoubleValuesSourceEnum {
    &self.source
  }

  /// Multiplies the wrapped query's scores by the values from `boost`.
  ///
  /// A document with no boost value retains its original score.
  pub fn boost_by_value(in_: Query, boost: DoubleValuesSourceEnum) -> Self {
    Self::new(
      in_,
      DoubleValuesSourceEnum::MultiplicativeBoost(MultiplicativeBoostValuesSource::new(boost)),
    )
  }

  /// Multiplies the wrapped query's scores by `boost_value` on documents
  /// matching `boost_match`. Other documents retain their original scores.
  ///
  /// A boost between zero and one demotes documents that match the boosting query.
  pub fn boost_by_query(in_: Query, boost_match: Query, boost_value: f32) -> Self {
    let boost = QueryBoostValuesSource::new(from_query(boost_match), boost_value);
    Self::new(
      in_,
      DoubleValuesSourceEnum::MultiplicativeBoost(MultiplicativeBoostValuesSource::new(
        DoubleValuesSourceEnum::QueryBoost(boost),
      )),
    )
  }
}

impl QueryBase for FunctionScoreQuery {
  type Weight<IRC, SIM>
    = QueryWeight<IRC, SIM>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity;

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
    let inner_mode = if score_mode.needs_scores() && self.source.needs_scores() {
      ScoreMode::Complete
    } else {
      ScoreMode::CompleteNoScores
    };
    if !score_mode.needs_scores() {
      return self.in_.create_weight(searcher, &inner_mode, 1.0);
    }

    // The scored weight also keeps the enclosing query for explanations and query identity.
    let inner = self
      .in_
      .as_ref()
      .clone()
      .create_weight(searcher, &inner_mode, 1.0)?;
    let value_source = self.source.rewrite(searcher)?;
    Ok(
      FunctionScoreWeight {
        query: self,
        inner,
        value_source,
        boost,
      }
      .into(),
    )
  }

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self.in_.rewrite(searcher)? {
      Some(rewritten) if rewritten.identity() != self.in_.identity() => {
        Ok(Some(Self::new(rewritten, self.source.clone()).into()))
      },
      _ => Ok(None),
    }
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    let mut visitor = visitor.get_sub_visitor(Occur::Must, self.into());
    self.in_.visit(&mut visitor)
  }

  fn to_string(&self, field: &str) -> Result<String> {
    Ok(format!(
      "FunctionScoreQuery({}, scored by {})",
      self.in_.to_string(field)?,
      self.source,
    ))
  }
}

impl PartialEq for FunctionScoreQuery {
  fn eq(&self, other: &Self) -> bool {
    self.in_ == other.in_ && self.source == other.source
  }
}

impl Eq for FunctionScoreQuery {}

impl Hash for FunctionScoreQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.in_.hash(state);
    self.source.hash(state);
  }
}

impl Debug for FunctionScoreQuery {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.to_string("").map_err(|_| fmt::Error)?)
  }
}

impl HasIdentity for FunctionScoreQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for FunctionScoreQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

// Bind the concrete values before scoring. A multiplier can wrap any source,
// including another multiplier. Erase only the values below that recursive edge.
macro_rules! dispatch_score_values {
  ($values:expr, |$v:ident| $body:expr) => {
    dispatch_score_values!($values, |$v| $body, |inner| {
      dispatch_score_values!(
        *inner,
        |values| {
          let $v = MultiplicativeBoostValues::new(values);
          $body
        },
        |nested| {
          let nested: Box<dyn DoubleValues> = (*nested).into();
          let values = MultiplicativeBoostValues::new(nested);
          let $v = MultiplicativeBoostValues::new(values);
          $body
        }
      )
    })
  };
  ($values:expr, |$v:ident| $body:expr, |$inner:ident| $multiply:expr) => {
    dispatch_leaf_values!($values, |$v| $body,
      LeafDoubleValues::Scores($v) => $body,
      LeafDoubleValues::Wrapped($v) => $body,
      LeafDoubleValues::MultiplicativeBoost($inner) => $multiply,
    )
  };
}

impl<LR: LeafReader + 'static, S: Scorer + 'static> From<LeafDoubleValues<LR, S>>
  for Box<dyn DoubleValues>
{
  fn from(values: LeafDoubleValues<LR, S>) -> Self {
    dispatch_score_values!(values, |v| Box::new(v), |inner| {
      let inner: Box<dyn DoubleValues> = (*inner).into();
      Box::new(MultiplicativeBoostValues::new(inner))
    })
  }
}

/// Weight for the scored form of [`FunctionScoreQuery`].
pub struct FunctionScoreWeight<IRC: IndexReaderContext + 'static, SIM: Similarity> {
  query: FunctionScoreQuery,
  inner: QueryWeight<IRC, SIM>,
  value_source: RewrittenDoubleValuesSource<IRC, SIM>,
  boost: f32,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for FunctionScoreWeight<IRC, SIM>
{
  type ScorerSupplier = QueryWeightSs<IRC, SIM>;

  fn matches<'a>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &'a IndexSearcher<IRC, SIM>,
  ) -> Result<Option<QueryWeightMatches<'a, IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.inner.matches(context, doc, searcher)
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
    let score_explanation = self.inner.explain(context, doc, searcher)?;
    if !score_explanation.is_match() {
      return Ok(score_explanation);
    }

    let mut scorer = self.inner.scorer(context, searcher)?.ok_or_else(|| {
      LuceneError::illegal_state("A matching inner query did not supply a scorer")
    })?;
    let values = self.value_source.get_values(context, searcher)?;
    // Keep the selected values on the stack for this single-document explanation.
    let values: &mut dyn DoubleValues = dispatch_score_values!(values, |v| &mut { v });
    let advanced = scorer.advance(doc)?;
    debug_assert_eq!(advanced, doc);

    let mut value;
    let mut explanation;
    if values.advance_exact(doc)? {
      value = values.double_value(Some(&mut from_scorer(&mut scorer)))?;
      explanation = self
        .value_source
        .explain(context, doc, searcher, score_explanation)?;
      if value < 0.0 {
        value = 0.0;
        explanation = Explanation::match_(
          0,
          "truncated score, max of:",
          [
            Explanation::match_no_details(0.0f32, "minimum score"),
            explanation,
          ],
        );
      } else if value.is_nan() {
        value = 0.0;
        explanation = Explanation::match_(
          0,
          "score, computed as (score == NaN ? 0 : score) since NaN is an illegal score from:",
          [explanation],
        );
      }
    } else {
      value = 0.0;
      explanation = self
        .value_source
        .explain(context, doc, searcher, score_explanation)?;
    }

    if !explanation.is_match() {
      Ok(Explanation::match_(
        0.0f32,
        format!(
          "weight({}) using default score of 0 because the function produced no value:",
          self.query.to_string("")?
        ),
        [explanation],
      ))
    } else if self.boost != 1.0 {
      Ok(Explanation::match_(
        (value * f64::from(self.boost)) as f32,
        format!("weight({}), product of:", self.query.to_string("")?),
        [
          Explanation::match_no_details(self.boost, "boost"),
          explanation,
        ],
      ))
    } else {
      Ok(Explanation::match_(
        explanation.get_value().clone(),
        format!("weight({}), result of:", self.query.to_string("")?),
        [explanation],
      ))
    }
  }

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let Some(inner) = self.inner.scorer(context, searcher)? else {
      return Ok(None);
    };
    let values = self.value_source.get_values(context, searcher);
    // Keep the dispatch temporaries out of the recursive frame in unoptimized builds.
    values.map(|scores| {
      Some(dispatch_score_values!(scores, |scores| {
        let scorer = FunctionScoreScorer {
          inner,
          scores,
          boost: self.boost,
        };
        #[cfg(test)]
        let scorer = crate::core::search::query::QueryWeightSsScorer::<IRC, SIM>::for_test(scorer);
        DefaultScorerSupplier::new(scorer).into()
      }))
    })
  }

  fn count(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i32>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.inner.count(context, searcher)
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> SegmentCacheable<IRC>
  for FunctionScoreWeight<IRC, SIM>
{
  fn is_cacheable(&self, context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(self.inner.is_cacheable(context)? && self.value_source.is_cacheable(context)?)
  }
}

/// Traverses the wrapped scorer's matches and uses the function values
/// to score them with the configured boost.
pub(crate) struct FunctionScoreScorer<S, V> {
  inner: S,
  scores: V,
  boost: f32,
}

impl<S: Scorer, V: DoubleValues> Scorable for FunctionScoreScorer<S, V> {
  type Child<'a>
    = DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    let doc = self.inner.scoring_doc_id()?;
    if self.scores.advance_exact(doc)? {
      let factor = self
        .scores
        .double_value(Some(&mut from_scorer(&mut self.inner)))?;
      if factor >= 0.0 {
        return Ok((factor * f64::from(self.boost)) as f32);
      }
    }
    // Default: missing value, negative value or NaN.
    Ok(0.0)
  }

  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}

impl<S, V> FixedScore for FunctionScoreScorer<S, V> {}

impl<S: DocIdSetIterator, V> DocIdSetIterator for FunctionScoreScorer<S, V> {
  fn doc_id(&self) -> i32 {
    self.inner.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.inner.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.inner.advance(target)
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.slow_advance(target)
  }

  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&self.inner)
  }
}

impl<S: DocIdSetIterator, V> DocIdSetIteratorExtensions for FunctionScoreScorer<S, V> {
  fn or_into_bit_set(&mut self, up_to: i32, words: &mut [u64]) -> Result<Option<i32>> {
    self.inner.or_into_bit_set(up_to, words)
  }

  fn get_fixed_bit_set(&self) -> Option<&FixedBitSet> {
    self.inner.get_fixed_bit_set()
  }

  fn get_sparse_fixed_bit_set(&self) -> Option<&SparseFixedBitSet> {
    self.inner.get_sparse_fixed_bit_set()
  }

  fn get_doc_base_fixed_bit_set(&self) -> Option<(usize, &FixedBitSet)> {
    self.inner.get_doc_base_fixed_bit_set()
  }
}

impl<S: DocIdSetIterator, V> BitSetIteratorAccess for FunctionScoreScorer<S, V> {
  fn is_bit_iter(&self) -> bool {
    self.inner.is_bit_iter()
  }

  fn get(&self, index: usize) -> Result<bool> {
    self.inner.get(index)
  }

  fn set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.inner.set_doc_id(doc)
  }

  fn bit_set_length(&self) -> Result<usize> {
    self.inner.bit_set_length()
  }
}

impl<S: TwoPhaseIterator, V> ApproximationDISI for FunctionScoreScorer<S, V> {
  fn approx_doc_id(&self) -> i32 {
    self.inner.approx_doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.inner.approx_next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.approx_advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.approx_slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.inner.approx_cost()
  }
}

impl<S: TwoPhaseIterator, V> ApproximationBitSetAccess for FunctionScoreScorer<S, V> {
  fn approx_is_bit_iter(&self) -> bool {
    self.inner.approx_is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.inner.approx_get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.inner.approx_set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.inner.approx_bit_set_length()
  }
}

impl<S: TwoPhaseIterator, V> TwoPhaseIterator for FunctionScoreScorer<S, V> {
  fn matches(&mut self) -> Result<bool> {
    self.inner.matches()
  }

  fn match_cost(&self) -> f32 {
    self.inner.match_cost()
  }
}

impl<S: Scorer, V: DoubleValues> Scorer for FunctionScoreScorer<S, V> {
  fn scoring_doc_id(&mut self) -> Result<i32> {
    self.inner.scoring_doc_id()
  }

  fn get_max_score(&mut self, _up_to: i32) -> Result<f32> {
    Ok(f32::INFINITY)
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    self.inner.has_two_phase_iterator()
  }
}

/// A value source that multiplies the wrapped scorer's score by a boost source.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct MultiplicativeBoostValuesSource<Q = QueryDoubleValuesSource> {
  pub(crate) boost: Box<DoubleValuesSourceEnum<Q>>,
}

impl<Q> MultiplicativeBoostValuesSource<Q> {
  fn new(boost: DoubleValuesSourceEnum<Q>) -> Self {
    Self {
      boost: Box::new(boost),
    }
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity>
  MultiplicativeBoostValuesSource<WeightDoubleValuesSource<IRC, SIM>>
{
  pub(crate) fn get_values(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<LeafValues<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let boost = self.boost.get_values(context, searcher)?;
    Ok(LeafDoubleValues::MultiplicativeBoost(Box::new(boost)))
  }
}

impl<Q> MultiplicativeBoostValuesSource<Q> {
  pub(crate) fn needs_scores(&self) -> bool {
    true
  }
}

impl MultiplicativeBoostValuesSource {
  pub(crate) fn rewrite<IRC, SIM>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<MultiplicativeBoostValuesSource<WeightDoubleValuesSource<IRC, SIM>>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(MultiplicativeBoostValuesSource::new(
      self.boost.rewrite(searcher)?,
    ))
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity>
  MultiplicativeBoostValuesSource<WeightDoubleValuesSource<IRC, SIM>>
{
  pub(crate) fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
    score_explanation: Explanation,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    if !score_explanation.is_match() {
      return Ok(score_explanation);
    }
    let boost_explanation =
      self
        .boost
        .explain(context, doc, searcher, score_explanation.clone())?;
    if !boost_explanation.is_match() {
      return Ok(score_explanation);
    }
    let double_value = |explanation: &Explanation| {
      explanation
        .get_value()
        .to_f64()
        .ok_or_else(|| LuceneError::illegal_state("Expected a numeric score"))
    };
    Ok(Explanation::match_(
      double_value(&score_explanation)? * double_value(&boost_explanation)?,
      "product of:",
      [score_explanation, boost_explanation],
    ))
  }
}

impl<S: Display> Display for MultiplicativeBoostValuesSource<S> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(f, "boost({})", self.boost)
  }
}

impl<IRC: IndexReaderContext, S: SegmentCacheable<IRC>> SegmentCacheable<IRC>
  for MultiplicativeBoostValuesSource<S>
{
  fn is_cacheable(&self, context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    self.boost.is_cacheable(context)
  }
}

/// The values returned by `MultiplicativeBoostValuesSource::get_values`.
pub(crate) struct MultiplicativeBoostValues<V> {
  in_: WithDefaultDoubleValues<V>,
}

impl<V: DoubleValues> MultiplicativeBoostValues<V> {
  fn new(boost: V) -> Self {
    Self {
      in_: with_default(boost, 1.0),
    }
  }
}

impl<V: DoubleValues> DoubleValues for MultiplicativeBoostValues<V> {
  fn double_value(&mut self, scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    let scores =
      scores.ok_or_else(|| LuceneError::illegal_state("Multiplicative boost requires scores"))?;
    let score = scores.double_value(None)?;
    Ok(score * self.in_.double_value(Some(scores))?)
  }

  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    self.in_.advance_exact(doc)
  }
}

/// A fixed boost for documents matching a separate query.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct QueryBoostValuesSource<S = QueryDoubleValuesSource> {
  query: S,
  boost: f32,
}

impl<S> QueryBoostValuesSource<S> {
  fn new(query: S, boost: f32) -> Self {
    Self { query, boost }
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity>
  QueryBoostValuesSource<WeightDoubleValuesSource<IRC, SIM>>
{
  pub(crate) fn get_values(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<LeafValues<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let boost = self.boost;
    Ok(match self.query.get_values(context, searcher)? {
      QueryDoubleValuesWithEmpty::Values(in_) => {
        LeafDoubleValues::QueryBoost(with_default(QueryBoostDoubleValues { in_, boost }, 1.0))
      },
      QueryDoubleValuesWithEmpty::TwoPhase(in_) => LeafDoubleValues::TwoPhaseQueryBoost(
        with_default(QueryBoostDoubleValues { in_, boost }, 1.0),
      ),
      QueryDoubleValuesWithEmpty::Empty(in_) => {
        LeafDoubleValues::EmptyQueryBoost(with_default(QueryBoostDoubleValues { in_, boost }, 1.0))
      },
    })
  }
}

impl QueryBoostValuesSource {
  pub(crate) fn needs_scores(&self) -> bool {
    false
  }

  pub(crate) fn rewrite<IRC, SIM>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<QueryBoostValuesSource<WeightDoubleValuesSource<IRC, SIM>>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(QueryBoostValuesSource::new(
      self.query.rewrite(searcher)?,
      self.boost,
    ))
  }
}

impl<S: PartialEq> PartialEq for QueryBoostValuesSource<S> {
  fn eq(&self, other: &Self) -> bool {
    BitUtil::float_to_int_bits(self.boost) == BitUtil::float_to_int_bits(other.boost)
      && self.query == other.query
  }
}

impl<S: Eq> Eq for QueryBoostValuesSource<S> {}

impl<S: Hash> Hash for QueryBoostValuesSource<S> {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.query.hash(state);
    BitUtil::float_to_int_bits(self.boost).hash(state);
  }
}

impl<S: Display> Display for QueryBoostValuesSource<S> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "queryboost({})^{}",
      self.query,
      format_java_float(self.boost)
    )
  }
}

impl<IRC: IndexReaderContext, S: SegmentCacheable<IRC>> SegmentCacheable<IRC>
  for QueryBoostValuesSource<S>
{
  fn is_cacheable(&self, context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    self.query.is_cacheable(context)
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity>
  QueryBoostValuesSource<WeightDoubleValuesSource<IRC, SIM>>
{
  pub(crate) fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
    score_explanation: Explanation,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let inner = self
      .query
      .explain(context, doc, searcher, score_explanation)?;
    if !inner.is_match() {
      return Ok(inner);
    }
    Ok(Explanation::match_no_details(
      self.boost,
      format!("Matched boosting query {}", self.query),
    ))
  }
}

/// The wrapped values returned by `QueryBoostValuesSource::get_values`.
pub(crate) type QueryBoostValues<V> = WithDefaultDoubleValues<QueryBoostDoubleValues<V>>;

pub(crate) struct QueryBoostDoubleValues<V> {
  in_: V,
  boost: f32,
}

impl<V: DoubleValues> DoubleValues for QueryBoostDoubleValues<V> {
  fn double_value(&mut self, _scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    Ok(f64::from(self.boost))
  }

  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    self.in_.advance_exact(doc)
  }
}
