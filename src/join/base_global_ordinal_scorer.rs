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
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions,
};
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::two_phase_iterator::{TwoPhaseIterator, as_doc_id_set_iterator};
use crate::core::util::error::lucene_error::Result;

pub(crate) struct BaseGlobalOrdinalScorer<S, D, M> {
  values: D,
  approximation: S,
  boost: f32,
  score: f32,
  matcher: M,
}

impl<S, D, M> BaseGlobalOrdinalScorer<S, D, M> {
  pub(crate) fn new(values: D, approximation: S, boost: f32, score: f32, matcher: M) -> Self {
    Self {
      values,
      approximation,
      boost,
      score,
      matcher,
    }
  }
}

impl<S: Scorer, D, M> Scorable for BaseGlobalOrdinalScorer<S, D, M> {
  type Child<'a>
    = DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    Ok(self.score * self.boost)
  }

  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&self.approximation)
  }
}

impl<S, D, M> FixedScore for BaseGlobalOrdinalScorer<S, D, M> {}

impl<S: Scorer, D: SortedDocValues, M: GlobalOrdinalMatcher> Scorer
  for BaseGlobalOrdinalScorer<S, D, M>
{
  fn get_max_score(&mut self, _up_to: i32) -> Result<f32> {
    Ok(f32::INFINITY)
  }

  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.approximation.doc_id())
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    TwoPhaseState::Yes
  }
}

impl<S: Scorer, D: SortedDocValues, M: GlobalOrdinalMatcher> DocIdSetIterator
  for BaseGlobalOrdinalScorer<S, D, M>
{
  fn doc_id(&self) -> i32 {
    self.approximation.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    as_doc_id_set_iterator(self).next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    as_doc_id_set_iterator(self).advance(target)
  }

  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&self.approximation)
  }
}

impl<S, D, M> DocIdSetIteratorExtensions for BaseGlobalOrdinalScorer<S, D, M> {}
impl<S, D, M> BitSetIteratorAccess for BaseGlobalOrdinalScorer<S, D, M> {}

// The approximation is the to-query scorer's exact iterator, including any
// two-phase checks of its own.
impl<S: Scorer, D, M> ApproximationDISI for BaseGlobalOrdinalScorer<S, D, M> {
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
    DocIdSetIterator::cost(&self.approximation)
  }
}

impl<S: Scorer, D, M> ApproximationBitSetAccess for BaseGlobalOrdinalScorer<S, D, M> {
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

impl<S: Scorer, D: SortedDocValues, M: GlobalOrdinalMatcher> TwoPhaseIterator
  for BaseGlobalOrdinalScorer<S, D, M>
{
  fn matches(&mut self) -> Result<bool> {
    self.matcher.matches(
      &mut self.values,
      self.approximation.doc_id(),
      &mut self.score,
    )
  }

  fn match_cost(&self) -> f32 {
    self.matcher.match_cost()
  }
}

// Implemented by the per-leaf matchers created by the two query weights.
pub(crate) trait GlobalOrdinalMatcher {
  fn matches<D: SortedDocValues>(&self, values: &mut D, doc: i32, score: &mut f32) -> Result<bool>;
  fn match_cost(&self) -> f32;
}
