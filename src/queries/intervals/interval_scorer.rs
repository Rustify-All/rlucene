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
use super::interval_score_function::IntervalSimScorer;
use super::*;
use crate::core::search::similarities_impl::similarities::SimScorer;

pub struct IntervalScorer<PE> {
  intervals: IntervalIteratorEnum<PE>,
  sim_scorer: IntervalSimScorer,
  boost: f32,
  min_extent: i32,
  freq: f32,
  last_scored_doc: i32,
}

impl<PE> IntervalScorer<PE> {
  pub(super) fn new(
    intervals: IntervalIteratorEnum<PE>,
    min_extent: i32,
    boost: f32,
    score_function: &IntervalScoreFunctionEnum,
  ) -> Self {
    Self {
      intervals,
      min_extent,
      boost,
      sim_scorer: score_function.scorer(boost),
      freq: 0.0,
      last_scored_doc: -1,
    }
  }
}

impl<PE: PostingsEnum> FixedScore for IntervalScorer<PE> {}

impl<PE> DocIdSetIteratorExtensions for IntervalScorer<PE> {}
impl<PE> BitSetIteratorAccess for IntervalScorer<PE> {}
impl<PE: PostingsEnum> DocIdSetIterator for IntervalScorer<PE> {
  fn doc_id(&self) -> i32 {
    self.intervals.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    as_doc_id_set_iterator(self).next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    as_doc_id_set_iterator(self).advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.intervals.cost()
  }
}

impl<PE: PostingsEnum + 'static> Scorable for IntervalScorer<PE> {
  type Child<'a>
    = DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    self.ensure_freq()?;
    Ok(self.sim_scorer.score(self.freq, 1))
  }

  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }

  #[cfg(test)]
  fn as_any(&mut self) -> &mut dyn std::any::Any {
    self
  }
}

impl<PE: PostingsEnum> IntervalScorer<PE> {
  pub(super) fn freq(&mut self) -> Result<f32> {
    self.ensure_freq()?;
    Ok(self.freq)
  }

  fn ensure_freq(&mut self) -> Result<()> {
    if self.last_scored_doc != self.doc_id() {
      self.last_scored_doc = self.doc_id();
      self.freq = 0.0;
      loop {
        let length = self
          .intervals
          .end()?
          .wrapping_sub(self.intervals.start()?)
          .wrapping_add(1);
        self.freq = (f64::from(self.freq)
          + 1.0 / f64::from(length.wrapping_sub(self.min_extent).wrapping_add(1).max(1)))
          as f32;
        if self.intervals.next_interval()? == NO_MORE_INTERVALS {
          break;
        }
      }
    }
    Ok(())
  }
}

impl<PE: PostingsEnum> ApproximationDISI for IntervalScorer<PE> {
  fn approx_doc_id(&self) -> i32 {
    self.intervals.doc_id()
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    self.intervals.next_doc()
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.intervals.advance(target)
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.intervals.slow_advance(target)
  }
  fn approx_cost(&self) -> Result<i64> {
    self.intervals.cost()
  }
}

impl<PE> ApproximationBitSetAccess for IntervalScorer<PE> {
  fn approx_is_bit_iter(&self) -> bool {
    self.intervals.is_bit_iter()
  }
  fn approx_get(&self, index: usize) -> Result<bool> {
    self.intervals.get(index)
  }
  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.intervals.set_doc_id(doc)
  }
  fn approx_bit_set_length(&self) -> Result<usize> {
    self.intervals.bit_set_length()
  }
}

impl<PE: PostingsEnum> TwoPhaseIterator for IntervalScorer<PE> {
  fn matches(&mut self) -> Result<bool> {
    Ok(self.intervals.next_interval()? != NO_MORE_INTERVALS)
  }
  fn match_cost(&self) -> f32 {
    self.intervals.match_cost()
  }
}

impl<PE: PostingsEnum + 'static> Scorer for IntervalScorer<PE> {
  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.doc_id())
  }
  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    TwoPhaseState::Yes
  }
  fn get_max_score(&mut self, _up_to: i32) -> Result<f32> {
    Ok(self.boost)
  }
}
