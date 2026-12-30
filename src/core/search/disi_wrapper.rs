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
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::scorer::Scorer;
use crate::core::util::error::lucene_error::{LuceneError, Result};
/// Internal scorer state used by the disjunction priority queue.
#[derive(Default)]
pub struct DisiWrapper<S> {
  // A scorer, or just its cursor when the parent scores the union itself.
  pub(crate) scorer: S,
  // Index of the next wrapper on the same document, as linked by top_list.
  pub(crate) next: Option<usize>,
  // Current document ID used for queue ordering.
  pub(crate) doc: i32,
  pub(crate) cost: i64,
  // Estimated two-phase verification cost reported by the scorer.
  pub(crate) match_cost: f32,
  // WAND uses this scaled bound to sum score contributions without rounding down.
  pub(crate) scaled_max_score: i64,
  // Maximum score for this clause in the current MaxScore bulk-scoring window.
  pub(crate) max_window_score: f32,
}
impl<S> DisiWrapper<S> {
  /// Capture the scorer's costs before transferring its cursor to the queue.
  pub(crate) fn from_scorer<T, F>(scorer: T, into_cursor: F) -> Result<Self>
  where
    T: Scorer,
    F: FnOnce(T) -> S,
  {
    let cost = DocIdSetIterator::cost(&scorer)?;
    let match_cost = scorer.match_cost();
    Ok(Self {
      scorer: into_cursor(scorer),
      next: None,
      doc: -1,
      cost,
      match_cost,
      scaled_max_score: 0,
      max_window_score: 0.0,
    })
  }
}
impl<S: Scorer> DisiWrapper<S> {
  pub fn new(scorer: S) -> Result<Self> {
    Self::from_scorer(scorer, |scorer| scorer)
  }

  pub fn matches(&mut self) -> Result<bool> {
    if self.scorer.has_two_phase_iterator() == crate::core::search::scorer::TwoPhaseState::No {
      return Err(LuceneError::illegal_state(
        "this scorer does not support two-phase iteration",
      ));
    }
    self.scorer.matches()
  }
  pub fn matches_may_none(&mut self) -> Result<bool> {
    self.scorer.matches()
  }
}
