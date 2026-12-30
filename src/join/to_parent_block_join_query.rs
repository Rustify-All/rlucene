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
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::bulk_scorer::{BulkScorer, BulkScorerEnum2};
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, NO_MORE_DOCS,
};
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::matches_utils::MatchWithNoTerms;
use crate::core::search::query::{
  IntoBoxQuery, Query, QueryBase, QueryRef, QueryWeight, QueryWeightMatches, QueryWeightSs,
  QueryWeightSsBulkScorer, QueryWeightSsScorer,
};
use crate::core::search::query_bulk_scorer::{BuiltinQueryBulkScorer, CollectorOverlay};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::{ChildScorable, FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode as WeightScoreMode;
use crate::core::search::scorer::{Scorer, ScorerEnum2, TwoPhaseState};
use crate::core::search::scorer_supplier::ScorerSupplier;
use crate::core::search::scorer_types::ScorerTypes;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::two_phase_iterator::{TwoPhaseIterator, as_doc_id_set_iterator};
use crate::core::search::weight::{DefaultBulkScorer, Weight};
use crate::core::util::accountable::Accountable;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::core::util::{CoreHelper, HasIdentity};
use crate::join::{BitSetProducer, QueryBitSetProducer, ScoreMode};
use std::cell::Cell;
use std::hash::{Hash, Hasher};

type ParentBits = <QueryBitSetProducer as BitSetProducer>::BitSet;

/// Joins matching children to their parents. Index each block with
/// `IndexWriter::add_documents` or `IndexWriter::update_documents`, children
/// first and the parent last. The filter must identify all parents in a
/// bit set for each leaf.
///
/// The child query must never match a parent. The join returns parent
/// documents, so it can be combined with other queries on parent fields.
/// The score mode controls how matching child scores contribute to each
/// parent. See [`crate::join::ToChildBlockJoinQuery`] for the reverse join.
#[derive(Clone, Debug)]
pub struct ToParentBlockJoinQuery {
  parents_filter: Box<QueryBitSetProducer>,
  child_query: Box<Query>,
  score_mode: ScoreMode,
  id: Identity,
}

impl ToParentBlockJoinQuery {
  /// Creates a query that aggregates child scores into a single parent score.
  pub fn new<Q: IntoBoxQuery>(
    child_query: Q,
    parents_filter: QueryBitSetProducer,
    score_mode: ScoreMode,
  ) -> Self {
    Self {
      child_query: child_query.into_box_query(),
      parents_filter: Box::new(parents_filter),
      score_mode,
      id: Identity::new(),
    }
  }

  /// Returns the child query.
  pub fn get_child_query(&self) -> &Query {
    &self.child_query
  }
}

impl QueryBase for ToParentBlockJoinQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> = BlockJoinWeight<IRC, SIM>;

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    visitor.visit_leaf(self.into())
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    weight_score_mode: &WeightScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let child_score_mode = if weight_score_mode.needs_scores() {
      self.score_mode
    } else {
      ScoreMode::None
    };
    let child_weight = if child_score_mode == ScoreMode::None {
      // We don't need child scores. A constant-score query can terminate early
      // if the minimum score is positive and the total hit count isn't needed.
      searcher
        .rewrite(ConstantScoreQuery::new(self.child_query.clone()))?
        .create_weight(searcher, weight_score_mode, 0.0)?
    } else {
      // Unless the mode is Max, the child query cannot skip non-competitive
      // documents. needs_scores() is always true here, but keep it for clarity.
      self.child_query.as_ref().clone().create_weight(
        searcher,
        if weight_score_mode.needs_scores() && child_score_mode != ScoreMode::Max {
          &WeightScoreMode::Complete
        } else {
          weight_score_mode
        },
        boost,
      )?
    };
    Ok(BlockJoinWeight::new(self, child_weight, child_score_mode))
  }

  fn rewrite<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    index_searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Query>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    if let Some(child_rewrite) = self.child_query.rewrite(index_searcher)?
      && child_rewrite.identity() != self.child_query.identity()
    {
      Ok(Some(
        Self::new(
          child_rewrite,
          self.parents_filter.as_ref().clone(),
          self.score_mode,
        )
        .into(),
      ))
    } else {
      Ok(None)
    }
  }

  fn to_string(&self, _field: &str) -> Result<String> {
    Ok(format!(
      "ToParentBlockJoinQuery ({})",
      self.child_query.to_string("")?
    ))
  }
}

pub struct BlockJoinWeight<IRC: IndexReaderContext + 'static, SIM: Similarity> {
  query: ToParentBlockJoinQuery,
  child_weight: QueryWeight<IRC, SIM>,
  score_mode: ScoreMode,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> BlockJoinWeight<IRC, SIM> {
  fn new(
    query: ToParentBlockJoinQuery,
    child_weight: QueryWeight<IRC, SIM>,
    score_mode: ScoreMode,
  ) -> Self {
    Self {
      query,
      child_weight,
      score_mode,
    }
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for BlockJoinWeight<IRC, SIM>
{
  type ScorerSupplier = BlockJoinScorerSupplier<IRC, SIM>;

  // The join scorer exposes parent document IDs to the caller.
  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let Some(child_scorer_supplier) = self.child_weight.scorer_supplier(context, searcher)? else {
      return Ok(None);
    };

    // The parent bit set marks block boundaries, including deleted parents.
    // Live-document filtering is separate from this lookup.
    let Some(parents) = self.query.parents_filter.get_bit_set(context, searcher)? else {
      // No matches
      return Ok(None);
    };
    Ok(Some(BlockJoinScorerSupplier {
      child_scorer_supplier,
      parents,
      score_mode: self.score_mode,
    }))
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
    // As in Weight::scorer, but retain the concrete scorer for its explanation.
    if let Some(mut supplier) = self.scorer_supplier(context, searcher)? {
      let mut scorer = supplier.get_block_join_scorer(i64::MAX, context, searcher)?;
      if scorer.advance(doc)? == doc {
        return match scorer {
          ScorerEnum2::A(mut scorer) => {
            scorer.explain(context, &self.child_weight, self.score_mode, searcher)
          },
          ScorerEnum2::B(mut scorer) => {
            scorer.explain(context, &self.child_weight, self.score_mode, searcher)
          },
        };
      }
    }
    Ok(Explanation::no_match_no_details("Not a match".to_owned()))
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
    // FilterWeight would delegate to the child weight. We need to match on the parent.
    let Some(mut scorer) = self.scorer(context, searcher)? else {
      return Ok(None);
    };
    if scorer.has_two_phase_iterator() == TwoPhaseState::No {
      if scorer.advance(doc)? != doc {
        return Ok(None);
      }
    } else if scorer.approx_advance(doc)? != doc || !scorer.matches()? {
      return Ok(None);
    }
    Ok(Some(QueryWeightMatches::MatchWithNoTerms(MatchWithNoTerms)))
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> SegmentCacheable<IRC>
  for BlockJoinWeight<IRC, SIM>
{
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    self.child_weight.is_cacheable(ctx)
  }
}

pub struct BlockJoinScorerSupplier<IRC: IndexReaderContext + 'static, SIM: Similarity> {
  child_scorer_supplier: QueryWeightSs<IRC, SIM>,
  parents: ParentBits,
  score_mode: ScoreMode,
}

type BlockJoinScorers<S> = ScorerEnum2<BlockJoinScorer<S, false>, BlockJoinScorer<S, true>>;

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> BlockJoinScorerSupplier<IRC, SIM> {
  fn get_block_join_scorer(
    &mut self,
    lead_cost: i64,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<BlockJoinScorers<QueryWeightSsScorer<IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let child = self
      .child_scorer_supplier
      .get(lead_cost, context, searcher)?;
    let parents = self.parents.clone();
    // The child owns the shared cursor. Its approximation is exact without a
    // two-phase iterator. Select the concrete parent iterator once per scorer.
    Ok(match child.has_two_phase_iterator() {
      TwoPhaseState::No => ScorerEnum2::A(BlockJoinScorer::new(child, parents, self.score_mode)),
      TwoPhaseState::Yes => ScorerEnum2::B(BlockJoinScorer::new(child, parents, self.score_mode)),
    })
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> ScorerSupplier<IRC, SIM>
  for BlockJoinScorerSupplier<IRC, SIM>
{
  type Scorer = QueryWeightSsScorer<IRC, SIM>;
  type BulkScorer = BulkScorerEnum2<
    DefaultBulkScorer<Self::Scorer>,
    BlockJoinBulkScorer<QueryWeightSsBulkScorer<IRC, SIM>>,
  >;

  fn get(
    &mut self,
    lead_cost: i64,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Scorer>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    // Consume the enum here so iteration never dispatches on its variant.
    Ok(Self::Scorer::new(
      self.get_block_join_scorer(lead_cost, context, searcher)?,
    ))
  }

  fn bulk_scorer(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::BulkScorer>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    if self.score_mode == ScoreMode::None {
      // BlockJoinBulkScorer evaluates every child hit. When the mode is None
      // we need only one hit per parent, so use the default bulk scorer.
      // BlockJoinScorer skips the remaining children in each block.
      return Ok(Some(BulkScorerEnum2::A(
        self.default_bulk_scorer(context, searcher)?,
      )));
    }
    Ok(
      self
        .child_scorer_supplier
        .bulk_scorer(context, searcher)?
        .map(|child| {
          BulkScorerEnum2::B(BlockJoinBulkScorer::new(
            child,
            self.parents.clone(),
            self.score_mode,
          ))
        }),
    )
  }

  fn cost(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i64>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.child_scorer_supplier.cost(context, searcher)
  }

  fn set_top_level_scoring_clause(&mut self) -> Result<()> {
    if self.score_mode == ScoreMode::Max {
      self.child_scorer_supplier.set_top_level_scoring_clause()?;
    }
    Ok(())
  }
}

struct ParentApproximation<S> {
  child_approximation: S,
  parent_bits: ParentBits,
  doc: i32,
}

impl<S> ParentApproximation<S> {
  fn new(child_approximation: S, parent_bits: ParentBits) -> Self {
    Self {
      child_approximation,
      parent_bits,
      doc: -1,
    }
  }
}

impl<S> DocIdSetIteratorExtensions for ParentApproximation<S> {}
impl<S> BitSetIteratorAccess for ParentApproximation<S> {}

impl<S: ApproximationDISI> DocIdSetIterator for ParentApproximation<S> {
  fn doc_id(&self) -> i32 {
    self.doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.advance(self.doc + 1)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    if target >= self.parent_bits.length() as i32 {
      self.doc = NO_MORE_DOCS;
      return Ok(self.doc);
    }
    let first_child_target = if target == 0 {
      0
    } else {
      self
        .parent_bits
        .prev_set_bit((target - 1) as usize)
        .map_or(0, |prev| prev as i32 + 1)
    };
    let mut child_doc = self.child_approximation.approx_doc_id();
    if child_doc < first_child_target {
      child_doc = self
        .child_approximation
        .approx_advance(first_child_target)?;
    }
    if child_doc >= self.parent_bits.length() as i32 - 1 {
      self.doc = NO_MORE_DOCS;
      return Ok(self.doc);
    }
    self.doc = self.parent_bits.next_set_bit((child_doc + 1) as usize) as i32;
    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    self.child_approximation.approx_cost()
  }
}

struct ParentTwoPhase;

impl ParentTwoPhase {
  fn matches<S: TwoPhaseIterator>(
    &self,
    parent_approximation: &mut ParentApproximation<S>,
  ) -> Result<bool> {
    let parent_doc = parent_approximation.doc_id();
    let child_two_phase = &mut parent_approximation.child_approximation;
    debug_assert!(child_two_phase.approx_doc_id() < parent_doc);
    loop {
      if child_two_phase.matches()? {
        return Ok(true);
      }
      if child_two_phase.approx_next_doc()? >= parent_doc {
        return Ok(false);
      }
    }
  }

  fn match_cost(&self, child_two_phase: &impl TwoPhaseIterator) -> f32 {
    // TODO: how could we compute a match cost?
    child_two_phase.match_cost() + 10.0
  }
}

#[derive(Clone, Copy)]
struct Score {
  score_mode: ScoreMode,
  score: f64,
  freq: i32,
}

impl Score {
  fn new(score_mode: ScoreMode) -> Self {
    Self {
      score_mode,
      score: 0.0,
      freq: 0,
    }
  }

  fn reset<S: Scorable + ?Sized>(&mut self, first_child_scorer: &mut S) -> Result<()> {
    self.score = if self.score_mode == ScoreMode::None {
      0.0
    } else {
      f64::from(first_child_scorer.score()?)
    };
    self.freq = 1;
    Ok(())
  }

  fn add_child_score<S: Scorable + ?Sized>(&mut self, child_scorer: &mut S) -> Result<()> {
    let child_score = if self.score_mode == ScoreMode::None {
      0.0
    } else {
      f64::from(child_scorer.score()?)
    };
    self.freq += 1;
    match self.score_mode {
      ScoreMode::Total | ScoreMode::Avg => self.score += child_score,
      ScoreMode::Min => self.score = CoreHelper::min_f64(self.score, child_score),
      ScoreMode::Max => self.score = CoreHelper::max_f64(self.score, child_score),
      ScoreMode::None => {},
    }
    Ok(())
  }
}

impl FixedScore for Score {}
impl Scorable for Score {
  type Child<'a> = crate::core::search::dummy::dummy_scorable::DummyScorable;

  fn score(&mut self) -> Result<f32> {
    debug_assert!(self.freq > 0);
    let mut score = self.score;
    if self.score_mode == ScoreMode::Avg {
      score /= f64::from(self.freq);
    }
    Ok(score as f32)
  }
}

pub(crate) struct BlockJoinScorer<S, const TWO_PHASE: bool> {
  score_mode: ScoreMode,
  parent_approximation: ParentApproximation<S>,
  parent_score: Score,
}

impl<S: Scorer, const TWO_PHASE: bool> BlockJoinScorer<S, TWO_PHASE> {
  fn new(child_scorer: S, parent_bits: ParentBits, score_mode: ScoreMode) -> Self {
    let parent_score = Score::new(score_mode);
    let parent_approximation = ParentApproximation::new(child_scorer, parent_bits);
    Self {
      score_mode,
      parent_approximation,
      parent_score,
    }
  }
}

impl<S, const TWO_PHASE: bool> FixedScore for BlockJoinScorer<S, TWO_PHASE> {}
impl<S: Scorer, const TWO_PHASE: bool> Scorable for BlockJoinScorer<S, TWO_PHASE> {
  type Child<'a>
    = &'a mut S
  where
    Self: 'a;

  fn get_children(&mut self) -> Result<Vec<ChildScorable<Self::Child<'_>>>> {
    Ok(vec![ChildScorable::new(
      &mut self.parent_approximation.child_approximation,
      "BLOCK_JOIN",
    )])
  }

  fn score(&mut self) -> Result<f32> {
    self.score_child_docs()
  }

  fn set_min_competitive_score(&mut self, min_score: f32) -> Result<()> {
    if matches!(self.score_mode, ScoreMode::None | ScoreMode::Max) {
      self
        .parent_approximation
        .child_approximation
        .set_min_competitive_score(min_score)?;
    }
    Ok(())
  }

  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}

impl<S, const TWO_PHASE: bool> DocIdSetIteratorExtensions for BlockJoinScorer<S, TWO_PHASE> {}
impl<S, const TWO_PHASE: bool> BitSetIteratorAccess for BlockJoinScorer<S, TWO_PHASE> {}
impl<S: Scorer, const TWO_PHASE: bool> DocIdSetIterator for BlockJoinScorer<S, TWO_PHASE> {
  fn doc_id(&self) -> i32 {
    self.parent_approximation.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    if !TWO_PHASE {
      self.parent_approximation.next_doc()
    } else {
      as_doc_id_set_iterator(self).next_doc()
    }
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    if !TWO_PHASE {
      self.parent_approximation.advance(target)
    } else {
      as_doc_id_set_iterator(self).advance(target)
    }
  }

  fn cost(&self) -> Result<i64> {
    self.parent_approximation.cost()
  }
}

impl<S: Scorer, const TWO_PHASE: bool> Scorer for BlockJoinScorer<S, TWO_PHASE> {
  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    if TWO_PHASE {
      TwoPhaseState::Yes
    } else {
      TwoPhaseState::No
    }
  }

  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.parent_approximation.doc_id())
  }

  fn get_max_score(&mut self, up_to: i32) -> Result<f32> {
    if self.score_mode == ScoreMode::None {
      return self
        .parent_approximation
        .child_approximation
        .get_max_score(up_to);
    }
    Ok(f32::INFINITY)
  }
}

impl<S: Scorer, const TWO_PHASE: bool> BlockJoinScorer<S, TWO_PHASE> {
  fn score_child_docs(&mut self) -> Result<f32> {
    let parent_doc = self.parent_approximation.doc_id();
    let child = &mut self.parent_approximation.child_approximation;
    if child.approx_doc_id() >= parent_doc {
      return self.parent_score.score();
    }

    let mut score = 0.0;
    if self.score_mode != ScoreMode::None {
      self.parent_score.reset(child)?;
      while child.approx_next_doc()? < parent_doc {
        if !TWO_PHASE || child.matches()? {
          self.parent_score.add_child_score(child)?;
        }
      }
      score = self.parent_score.score()?;
    }

    // TODO: When score mode is None, this check is broken because the child
    // approximation is not advanced and will therefore never match the parent
    // approximation at this point. Fix this error check when score mode is None.
    if child.approx_doc_id() == parent_doc && (!TWO_PHASE || child.matches()?) {
      return Err(LuceneError::illegal_state(format!(
        "Child query must not match same docs with parent filter. Combine them as must clauses (+) to find a problem doc. docId={parent_doc}, {}",
        std::any::type_name::<S>()
      )));
    }

    Ok(score)
  }

  // This explanation needs the context, child weight and effective score mode.
  fn explain<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    child_weight: &QueryWeight<IRC, SIM>,
    score_mode: ScoreMode,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let prev_parent_doc = self
      .parent_approximation
      .parent_bits
      .prev_set_bit((self.parent_approximation.doc_id() - 1) as usize)
      .map_or(-1, |prev| prev as i32);
    let start = context.doc_base as i32 + prev_parent_doc + 1; // +1 because prev_parent_doc is the previous parent
    let end = context.doc_base as i32 + self.parent_approximation.doc_id() - 1; // -1 because the last doc is the parent

    let mut best_child: Option<Explanation> = None;
    let mut worst_child: Option<Explanation> = None;
    let mut matches = 0;
    for child_doc in start..=end {
      let child = child_weight.explain(context, child_doc - context.doc_base as i32, searcher)?;
      if child.is_match() {
        matches += 1;
        if best_child
          .as_ref()
          .is_none_or(|best| child.get_value().to_f64() > best.get_value().to_f64())
        {
          best_child = Some(child.clone());
        }
        if worst_child
          .as_ref()
          .is_none_or(|worst| child.get_value().to_f64() < worst.get_value().to_f64())
        {
          worst_child = Some(child);
        }
      }
    }
    debug_assert!(matches > 0, "No matches should be handled before.");
    let sub_explain = if score_mode == ScoreMode::Min {
      worst_child
    } else {
      best_child
    };
    Ok(Explanation::match_(
      self.score()?,
      self.format_score_explanation(matches, start, end, score_mode),
      sub_explain,
    ))
  }

  fn format_score_explanation(
    &self,
    matches: i32,
    start: i32,
    end: i32,
    score_mode: ScoreMode,
  ) -> String {
    format!(
      "Score based on {matches} child docs in range from {start} to {end}, using score mode {score_mode:?}"
    )
  }
}

impl<S: Scorer, const TWO_PHASE: bool> ApproximationDISI for BlockJoinScorer<S, TWO_PHASE> {
  fn approx_doc_id(&self) -> i32 {
    self.parent_approximation.doc_id()
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    self.parent_approximation.next_doc()
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.parent_approximation.advance(target)
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.parent_approximation.slow_advance(target)
  }
  fn approx_cost(&self) -> Result<i64> {
    self.parent_approximation.cost()
  }
}

impl<S, const TWO_PHASE: bool> ApproximationBitSetAccess for BlockJoinScorer<S, TWO_PHASE> {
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

impl<S: Scorer, const TWO_PHASE: bool> TwoPhaseIterator for BlockJoinScorer<S, TWO_PHASE> {
  fn matches(&mut self) -> Result<bool> {
    if TWO_PHASE {
      ParentTwoPhase.matches(&mut self.parent_approximation)
    } else {
      Ok(true)
    }
  }
  fn match_cost(&self) -> f32 {
    if TWO_PHASE {
      ParentTwoPhase.match_cost(&self.parent_approximation.child_approximation)
    } else {
      0.0
    }
  }
}

// A child bulk scorer borrows the collector one call at a time. Keep the
// current batch on the stack so nested joins can borrow their outer batch.
pub(crate) struct JoinBatch<'a> {
  outer: CollectorOverlay<'a>,
  parents: &'a ParentBits,
  current_parent_score: Cell<Score>,
  current_parent: Cell<i32>,
  min_score: Cell<Option<f32>>,
  child_bulk_scorer_type: &'static str,
}

pub(crate) struct BatchAwareLeafCollector<'a, C> {
  collector: &'a mut C,
  batch: &'a JoinBatch<'a>,
}

impl<'a, C: LeafCollector> BatchAwareLeafCollector<'a, C> {
  pub(crate) fn new(collector: &'a mut C, batch: &'a JoinBatch<'a>) -> Self {
    Self { collector, batch }
  }

  fn end_batch<ST: ScorerTypes>(&mut self, child: &mut BuiltinQueryBulkScorer<ST>) -> Result<()> {
    if self.batch.current_parent.get() >= 0 {
      self.collect_parent(|min_score| child.set_min_competitive_score(min_score))?;
    }
    Ok(())
  }

  fn collect_parent(&mut self, set_min_score: impl FnOnce(f32) -> Result<()>) -> Result<()> {
    let mut scorable = ParentScorable::new(self.batch);
    let result = self.batch.outer.collect(
      self.collector,
      self.batch.current_parent.get(),
      &mut scorable,
    );
    if let Some(min_score) = self.batch.min_score.take() {
      set_min_score(min_score)?;
    }
    result
  }
}

impl<C: LeafCollector> std::fmt::Display for BatchAwareLeafCollector<'_, C> {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(f, "FilterLeafCollector({})", self.collector)
  }
}

impl<C: LeafCollector> LeafCollector for BatchAwareLeafCollector<'_, C> {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn set_scorer<S: Scorable + ?Sized>(&mut self, scorer: &mut S) -> Result<()> {
    let mut scorable = ParentScorable::new(self.batch);
    let result = self.batch.outer.set_scorer(self.collector, &mut scorable);
    if let Some(min_score) = self.batch.min_score.take() {
      scorer.set_min_competitive_score(min_score)?;
    }
    result
  }

  fn collect<S: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut S) -> Result<()> {
    let current_parent = self.batch.current_parent.get();
    let mut current_parent_score = self.batch.current_parent_score.get();
    if doc > current_parent {
      // Emit the current parent and set up scoring for the next parent.
      if current_parent >= 0 {
        self.collect_parent(|min_score| scorer.set_min_competitive_score(min_score))?;
      }

      self
        .batch
        .current_parent
        .set(self.batch.parents.next_set_bit(doc as usize) as i32);
      current_parent_score.reset(scorer)?;
    } else if doc == current_parent {
      return Err(LuceneError::illegal_state(format!(
        "Child query must not match same docs with parent filter. Combine them as must clauses (+) to find a problem doc. docId={doc}, {}",
        self.batch.child_bulk_scorer_type
      )));
    } else {
      current_parent_score.add_child_score(scorer)?;
    }
    self.batch.current_parent_score.set(current_parent_score);
    Ok(())
  }

  fn finish(&mut self) -> Result<()> {
    self.collector.finish()
  }
}

struct ParentScorable<'a> {
  batch: &'a JoinBatch<'a>,
}

impl<'a> ParentScorable<'a> {
  fn new(batch: &'a JoinBatch<'a>) -> Self {
    Self { batch }
  }
}

impl FixedScore for ParentScorable<'_> {}
impl Scorable for ParentScorable<'_> {
  type Child<'a>
    = crate::core::search::dummy::dummy_scorable::DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    self.batch.current_parent_score.get().score()
  }

  fn set_min_competitive_score(&mut self, min_score: f32) -> Result<()> {
    if matches!(
      self.batch.current_parent_score.get().score_mode,
      ScoreMode::None | ScoreMode::Max
    ) {
      self.batch.min_score.set(Some(min_score));
    }
    Ok(())
  }
}

pub struct BlockJoinBulkScorer<BS> {
  child_bulk_scorer: BS,
  score_mode: ScoreMode,
  parents: ParentBits,
  parents_length: i32,
}

impl<BS> BlockJoinBulkScorer<BS> {
  fn new(child_bulk_scorer: BS, parents: ParentBits, score_mode: ScoreMode) -> Self {
    let parents_length = parents.length() as i32;
    Self {
      child_bulk_scorer,
      score_mode,
      parents,
      parents_length,
    }
  }
}

impl<ST: ScorerTypes> BulkScorer for BlockJoinBulkScorer<BuiltinQueryBulkScorer<ST>> {
  fn score<C: LeafCollector, AB: Bits + ?Sized>(
    &mut self,
    collector: &mut C,
    accept_docs: Option<&AB>,
    min: i32,
    max: i32,
  ) -> Result<i32> {
    self.score_with_overlay(
      collector,
      accept_docs,
      min,
      max,
      CollectorOverlay::default(),
    )
  }

  fn cost(&mut self) -> Result<i64> {
    self.child_bulk_scorer.cost()
  }
}

impl<ST: ScorerTypes> BlockJoinBulkScorer<BuiltinQueryBulkScorer<ST>> {
  pub(crate) fn set_min_competitive_score(&mut self, min_score: f32) -> Result<()> {
    if matches!(self.score_mode, ScoreMode::None | ScoreMode::Max) {
      self
        .child_bulk_scorer
        .set_min_competitive_score(min_score)?;
    }
    Ok(())
  }

  pub(crate) fn score_with_overlay<C: LeafCollector, AB: Bits + ?Sized>(
    &mut self,
    collector: &mut C,
    accept_docs: Option<&AB>,
    min: i32,
    max: i32,
    overlay: CollectorOverlay<'_>,
  ) -> Result<i32> {
    if min == max {
      return Ok(self.scoring_complete_check(max, max));
    }

    // Subtract one because max is exclusive for score but inclusive for prev_set_bit.
    let last_parent = self
      .parents
      .prev_set_bit((self.parents_length.min(max) - 1) as usize)
      .map_or(-1, |doc| doc as i32);
    let prev_parent = if min == 0 {
      -1
    } else {
      self
        .parents
        .prev_set_bit((min - 1) as usize)
        .map_or(-1, |doc| doc as i32)
    };
    if last_parent == prev_parent {
      // No parent docs in this range.
      return Ok(self.scoring_complete_check(max, max));
    }

    let batch = Self::wrap_collector(overlay, &self.parents, self.score_mode);
    // Pass the acceptance mask to the child bulk scorer before the batch
    // collector combines the child hits into parent hits.
    self.child_bulk_scorer.score_with_overlay(
      collector,
      accept_docs,
      prev_parent + 1,
      last_parent + 1,
      CollectorOverlay::with_parent(&batch),
    )?;
    BatchAwareLeafCollector::new(collector, &batch).end_batch(&mut self.child_bulk_scorer)?;

    Ok(self.scoring_complete_check(last_parent + 1, max))
  }

  fn scoring_complete_check(&self, inner_max: i32, returned_max: i32) -> i32 {
    // Scoring the last parent in the bit set completes the leaf.
    if inner_max >= self.parents_length {
      NO_MORE_DOCS
    } else {
      returned_max
    }
  }

  fn wrap_collector<'a>(
    outer: CollectorOverlay<'a>,
    parents: &'a ParentBits,
    score_mode: ScoreMode,
  ) -> JoinBatch<'a> {
    JoinBatch {
      outer,
      parents,
      current_parent_score: Cell::new(Score::new(score_mode)),
      current_parent: Cell::new(-1),
      min_score: Cell::new(None),
      child_bulk_scorer_type: std::any::type_name::<BuiltinQueryBulkScorer<ST>>(),
    }
  }
}

impl PartialEq for ToParentBlockJoinQuery {
  fn eq(&self, other: &Self) -> bool {
    self.equals_to(other)
  }
}

impl ToParentBlockJoinQuery {
  fn equals_to(&self, other: &Self) -> bool {
    self.child_query == other.child_query
      && self.parents_filter == other.parents_filter
      && self.score_mode == other.score_mode
  }
}

impl Eq for ToParentBlockJoinQuery {}

impl Hash for ToParentBlockJoinQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    std::any::type_name::<Self>().hash(state);
    self.child_query.hash(state);
    self.score_mode.hash(state);
    self.parents_filter.hash(state);
  }
}

impl HasIdentity for ToParentBlockJoinQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for ToParentBlockJoinQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
