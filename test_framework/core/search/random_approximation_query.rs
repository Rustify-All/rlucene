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
use crate::core::search::query::QueryRef;

use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::approximation_disi::ApproximationBitSetAccess;
use crate::core::search::approximation_disi::ApproximationDISI;
use crate::core::search::doc_id_set_iterator::BitSetIteratorAccess;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{IntoBoxQuery, Query, QueryBase, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::two_phase_iterator::{
  TwoPhaseIterator, TwoPhaseIteratorAsDocIdSetIterator,
};
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::test_framework::core::util::lucene_test_case::random_from_seed;
use rand::Rng;
use rand::RngExt;
use rand::prelude::StdRng;
use std::fmt::Debug;
use std::hash::{Hash, Hasher};
/// A Query that adds random approximations to its scorers.
#[derive(Clone, Debug)]
pub struct RandomApproximationQuery {
  id: Identity,
  query: Box<Query>,
  random_seed: u64,
}
impl RandomApproximationQuery {
  pub fn new<Q, R>(query: Q, random: &mut R) -> Self
  where
    Q: IntoBoxQuery,
    R: Rng + ?Sized,
  {
    let query = query.into_box_query();
    let random_seed = random.random();
    Self {
      id: Identity::new(),
      query,
      random_seed,
    }
  }
}
impl Hash for RandomApproximationQuery {
  fn hash<H>(&self, state: &mut H)
  where
    H: Hasher,
  {
    self.query.hash(state);
  }
}
impl Eq for RandomApproximationQuery {}

impl PartialEq for RandomApproximationQuery {
  fn eq(&self, other: &Self) -> bool {
    self.query.eq(&other.query)
  }
}

impl HasIdentity for RandomApproximationQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl QueryBase for RandomApproximationQuery {
  type Weight<IRC, SIM>
    = RandomApproximationWeight<IRC, SIM>
  where
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    self.query.to_string(field)
  }

  fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    IRC: IndexReaderContext + 'static,
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
    Self: Sized,
  {
    let weight = self.query.create_weight(searcher, score_mode, boost)?;
    let mut random = random_from_seed(self.random_seed);
    Ok(RandomApproximationWeight::new(random.random(), weight))
  }

  fn rewrite<IRC, SIM>(&self, _searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    IRC: IndexReaderContext + 'static,
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
    Self: Sized,
  {
    match self.query.rewrite(_searcher)? {
      Some(rewritten) => {
        let mut random = random_from_seed(self.random_seed);
        Ok(Some(
          RandomApproximationQuery::new(rewritten, &mut random).into(),
        ))
      },
      None => Ok(Some(self.query.as_ref().clone())),
    }
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    self.query.visit(visitor)
  }
}

pub struct RandomApproximationWeight<
  LR: IndexReaderContext + 'static,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
{
  random_seed: u64,
  in_: QueryWeight<LR, SIM>,
}
impl<LR, SIM> RandomApproximationWeight<LR, SIM>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  LR: IndexReaderContext + 'static,
  IRCLeafReader<LR>: 'static,
{
  fn new(random_seed: u64, weight: QueryWeight<LR, SIM>) -> Self {
    Self {
      random_seed,
      in_: weight,
    }
  }
}

impl<LR, SIM> SegmentCacheable<LR> for RandomApproximationWeight<LR, SIM>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  LR: IndexReaderContext + 'static,
  IRCLeafReader<LR>: 'static,
{
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<LR>>) -> Result<bool> {
    self.in_.is_cacheable(ctx)
  }
}

impl<LR, SIM> Weight<LR, SIM> for RandomApproximationWeight<LR, SIM>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  LR: IndexReaderContext + 'static,
  IRCLeafReader<LR>: 'static,
{
  fn matches<'a>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<LR>>,
    doc: i32,
    searcher: &'a IndexSearcher<LR, SIM>,
  ) -> Result<Option<crate::core::search::query::QueryWeightMatches<'a, LR, SIM>>>
  where
    crate::core::search::index_searcher::IndexSearcher<LR, SIM>: Sync,
  {
    self.in_.matches(context, doc, searcher)
  }

  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<LR>>,
    doc: i32,
    searcher: &IndexSearcher<LR, SIM>,
  ) -> Result<Explanation>
  where
    crate::core::search::index_searcher::IndexSearcher<LR, SIM>: Sync,
  {
    self.in_.explain(context, doc, searcher)
  }

  fn get_query(&self) -> QueryRef<'_> {
    self.in_.get_query()
  }

  type ScorerSupplier = DefaultScorerSupplier<
    RandomApproximationScorer<crate::core::search::query::QueryWeightSsScorer<LR, SIM>>,
  >;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<LR>>,
    searcher: &IndexSearcher<LR, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    crate::core::search::index_searcher::IndexSearcher<LR, SIM>: Sync,
  {
    let scorer_supplier = self.in_.scorer_supplier(context, searcher)?;

    if let Some(mut scorer_supplier) = scorer_supplier {
      let sub_scorer = scorer_supplier.get(i64::MAX, context, searcher)?;
      let mut random = random_from_seed(self.random_seed);
      let scorer = RandomApproximationScorer::new(random.random(), sub_scorer);

      Ok(Some(DefaultScorerSupplier::new(scorer)))
    } else {
      Ok(None)
    }
  }
}

pub struct RandomApproximationScorer<S> {
  disi: TwoPhaseIteratorAsDocIdSetIterator<RandomTwoPhaseView<ScorerDISI<S>>>,
}
impl<S> RandomApproximationScorer<S>
where
  S: Scorer,
{
  pub fn new(random_seed: u64, scorer: S) -> Self {
    let disi = ScorerDISI::new(scorer);
    let mut random = random_from_seed(random_seed);
    let two_phase_view = RandomTwoPhaseView::new(&mut random, disi);
    Self {
      disi: TwoPhaseIteratorAsDocIdSetIterator::new(two_phase_view),
    }
  }
}

impl<S> Scorable for RandomApproximationScorer<S>
where
  S: Scorer + 'static,
{
  type Child<'a>
    = crate::core::search::dummy::dummy_scorable::DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    self.disi.two_phase_iterator.disi_mut().scorer.score()
  }

  fn cost(&self) -> Result<i64> {
    crate::core::search::doc_id_set_iterator::DocIdSetIterator::cost(&self)
  }
}

impl<S> crate::core::search::scorable::FixedScore for RandomApproximationScorer<S> where
  S: Scorer + 'static
{
}

impl<S> DocIdSetIterator for RandomApproximationScorer<S>
where
  S: Scorer + 'static,
{
  fn doc_id(&self) -> i32 {
    DocIdSetIterator::doc_id(&self.disi)
  }
  fn next_doc(&mut self) -> Result<i32> {
    DocIdSetIterator::next_doc(&mut self.disi)
  }
  fn advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::advance(&mut self.disi, target)
  }
  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::slow_advance(&mut self.disi, target)
  }
  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&self.disi)
  }
}
impl<S> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for RandomApproximationScorer<S>
where
  S: Scorer + 'static,
{
}
impl<S> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for RandomApproximationScorer<S>
where
  S: Scorer + 'static,
{
}
impl<S> ApproximationDISI for RandomApproximationScorer<S>
where
  S: Scorer + 'static,
{
  fn approx_doc_id(&self) -> i32 {
    self.disi.two_phase_iterator.approx_doc_id()
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    self.disi.two_phase_iterator.approx_next_doc()
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.disi.two_phase_iterator.approx_advance(target)
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.disi.two_phase_iterator.approx_slow_advance(target)
  }
  fn approx_cost(&self) -> Result<i64> {
    self.disi.two_phase_iterator.approx_cost()
  }
}
impl<S> ApproximationBitSetAccess for RandomApproximationScorer<S>
where
  S: Scorer + 'static,
{
  fn approx_is_bit_iter(&self) -> bool {
    self.disi.two_phase_iterator.approx_is_bit_iter()
  }
  fn approx_get(&self, index: usize) -> Result<bool> {
    self.disi.two_phase_iterator.approx_get(index)
  }
  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.disi.two_phase_iterator.approx_set_doc_id(doc)
  }
  fn approx_bit_set_length(&self) -> Result<usize> {
    self.disi.two_phase_iterator.approx_bit_set_length()
  }
}

impl<S> TwoPhaseIterator for RandomApproximationScorer<S>
where
  S: Scorer + 'static,
{
  fn matches(&mut self) -> Result<bool> {
    self.disi.two_phase_iterator.matches()
  }
  fn match_cost(&self) -> f32 {
    self.disi.two_phase_iterator.match_cost()
  }
}

impl<S> Scorer for RandomApproximationScorer<S>
where
  S: Scorer + 'static,
{
  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.disi.two_phase_iterator.approx_doc_id())
  }

  fn advance_shallow(&mut self, mut target: i32) -> Result<i32> {
    let scorer_doc = self.disi.two_phase_iterator.disi().doc_id();
    let approx_doc = self.disi.two_phase_iterator.approx_doc_id();
    if scorer_doc > target && approx_doc != scorer_doc {
      // The random approximation can return doc ids that are not present in the underlying
      // scorer. These additional doc ids are always *before* the next matching doc so we
      // cannot use them to shallow advance the main scorer which is already ahead.
      target = scorer_doc;
    }
    self
      .disi
      .two_phase_iterator
      .disi_mut()
      .scorer
      .advance_shallow(target)
  }

  fn get_max_score(&mut self, up_to: i32) -> Result<f32> {
    self
      .disi
      .two_phase_iterator
      .disi_mut()
      .scorer
      .get_max_score(up_to)
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    TwoPhaseState::Yes
  }
}

/// Preserves the wrapped iterator's exact matches while introducing
/// random false positives that require two-phase verification.
pub struct RandomTwoPhaseView<DISI> {
  approximation: RandomApproximation<StdRng, DISI>,
  last_doc: i32,
  random_match_cost: f32,
}
impl<DISI> RandomTwoPhaseView<DISI>
where
  DISI: DocIdSetIterator,
{
  pub fn new<R>(random: &mut R, disi: DISI) -> Self
  where
    R: Rng + ?Sized,
  {
    let seed = random.random();
    let new_random = random_from_seed(seed);
    let random_approximation = RandomApproximation::new(new_random, disi);
    Self {
      approximation: random_approximation,
      last_doc: -1,
      // Vary the estimated cost between zero and 200.
      random_match_cost: random.random::<f32>() * 200f32,
    }
  }
  pub fn disi(&self) -> &DISI {
    &self.approximation.disi
  }
  pub fn disi_mut(&mut self) -> &mut DISI {
    &mut self.approximation.disi
  }
}
impl<DISI> ApproximationDISI for RandomTwoPhaseView<DISI>
where
  DISI: DocIdSetIterator,
{
  fn approx_doc_id(&self) -> i32 {
    self.approximation.doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.approximation.next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.approximation.advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.approximation.slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.approximation.cost()
  }
}
impl<DISI> ApproximationBitSetAccess for RandomTwoPhaseView<DISI>
where
  DISI: DocIdSetIterator,
{
  fn approx_is_bit_iter(&self) -> bool {
    self.approximation.is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.approximation.get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.approximation.set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.approximation.bit_set_length()
  }
}

impl<DISI> TwoPhaseIterator for RandomTwoPhaseView<DISI>
where
  DISI: DocIdSetIterator,
{
  fn matches(&mut self) -> Result<bool> {
    let approx_doc = self.approximation.doc_id();

    if approx_doc == -1 || approx_doc == NO_MORE_DOCS {
      return Err(LuceneError::illegal_state(format!(
        "matches() should not be called on doc ID {}",
        approx_doc
      )));
    }

    if self.last_doc == approx_doc {
      return Err(LuceneError::illegal_state(format!(
        "matches() has been called twice on doc ID {}",
        approx_doc
      )));
    }
    self.last_doc = approx_doc;
    Ok(approx_doc == self.approximation.disi.doc_id())
  }

  fn match_cost(&self) -> f32 {
    self.random_match_cost
  }
}

pub struct RandomApproximation<RNG, DISI> {
  random: RNG,
  disi: DISI,
  doc: i32,
}

impl<RNG, DISI> RandomApproximation<RNG, DISI>
where
  RNG: Rng,
  DISI: DocIdSetIterator,
{
  pub fn new(random: RNG, disi: DISI) -> Self {
    Self {
      random,
      disi,
      doc: -1,
    }
  }
}

impl<RNG, DISI> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for RandomApproximation<RNG, DISI>
where
  RNG: Rng,
  DISI: DocIdSetIterator,
{
}
impl<RNG, DISI> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for RandomApproximation<RNG, DISI>
where
  RNG: Rng,
  DISI: DocIdSetIterator,
{
}

impl<RNG, DISI> DocIdSetIterator for RandomApproximation<RNG, DISI>
where
  RNG: Rng,
  DISI: DocIdSetIterator,
{
  fn doc_id(&self) -> i32 {
    self.doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.advance(self.doc + 1)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    if self.disi.doc_id() < target {
      self.disi.advance(target)?;
    }
    let disi_doc = self.disi.doc_id();
    if disi_doc == NO_MORE_DOCS {
      self.doc = NO_MORE_DOCS;
      return Ok(self.doc);
    }

    let picked = self.random.random_range(target..=disi_doc);
    self.doc = picked;
    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    self.disi.cost()
  }
}

pub struct ScorerDISI<S> {
  scorer: S,
}
impl<S> ScorerDISI<S>
where
  S: Scorer,
{
  pub fn new(scorer: S) -> Self {
    Self { scorer }
  }
}
impl<S> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions for ScorerDISI<S> where
  S: Scorer
{
}
impl<S> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for ScorerDISI<S> where
  S: Scorer
{
}

impl<S> DocIdSetIterator for ScorerDISI<S>
where
  S: Scorer,
{
  fn doc_id(&self) -> i32 {
    self.scorer.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.scorer.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.scorer.advance(target)
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    self.scorer.slow_advance(target)
  }

  fn cost(&self) -> Result<i64> {
    crate::core::search::doc_id_set_iterator::DocIdSetIterator::cost(&self.scorer)
  }
}

impl crate::core::util::accountable::Accountable for RandomApproximationQuery {
  fn ram_bytes_used(&self) -> crate::core::util::error::lucene_error::Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

use crate::core::search::scorer_supplier::ScorerSupplier;
