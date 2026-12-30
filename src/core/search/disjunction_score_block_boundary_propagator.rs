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
use crate::core::search::disi_wrapper::DisiWrapper;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::search::scorer::Scorer;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
/// Chooses an inclusive block end for a disjunction. Taking the shortest block
/// across all clauses can force frequent recalculation even when weak clauses
/// no longer drive iteration. Order clauses by increasing global maximum score,
/// breaking ties by iteration cost. Start at the first competitive clause, keeping
/// the last clause as the lead even if all maxima fall below the threshold.
pub struct DisjunctionScoreBlockBoundaryPropagator {
  cost: smallvec::SmallVec<Cost, 4>,
  lead_index: usize,
}
impl DisjunctionScoreBlockBoundaryPropagator {
  pub(crate) fn new<S>(scorers: &mut [S]) -> Result<Self>
  where
    S: Scorer,
  {
    let mut cost = smallvec::SmallVec::<Cost, 4>::with_capacity(scorers.len());
    for (i, scorer) in scorers.iter_mut().enumerate() {
      scorer.advance_shallow(0)?;
      let max_score = scorer.get_max_score(NO_MORE_DOCS)?;
      let iter_cost = scorer.cost()?;
      cost.push(Cost::new(max_score, i, iter_cost));
    }
    cost.sort_by(|a, b| {
      CoreHelper::compare_f32(a.max_score, b.max_score).then_with(|| a.iter_cost.cmp(&b.iter_cost))
    });
    Ok(Self {
      cost,
      lead_index: 0,
    })
  }
  /// Propagates a shallow advance where needed and returns the inclusive block end.
  /// The lead starts at the greater of `target` and its current document.
  pub(crate) fn advance_shallow<S>(
    &mut self,
    target: i32,
    scorers: &mut [DisiWrapper<S>],
  ) -> Result<i32>
  where
    S: Scorer,
  {
    // Advance lagging clauses below the lead without using their block ends.
    for i in 0..self.lead_index {
      let s = &mut scorers[self.cost[i].idx].scorer;
      if (s).scoring_doc_id()? < target {
        s.advance_shallow(target)?;
      }
    }

    // Start with the lead block. Tighten its end with the later clauses that
    // have not yet passed the target.
    let lead_idx = self.lead_index;
    let lead_scorer = &mut scorers[self.cost[lead_idx].idx];
    let doc_id = (lead_scorer.scorer).scoring_doc_id()?;
    let mut upto = lead_scorer
      .scorer
      .advance_shallow(std::cmp::max(doc_id, target))?;

    for i in (lead_idx + 1)..self.cost.len() {
      let scorer = &mut scorers[self.cost[i].idx];
      if (scorer.scorer).scoring_doc_id()? <= target {
        let v = scorer.scorer.advance_shallow(target)?;
        upto = std::cmp::min(v, upto);
      }
    }

    // For the trailing run of high-scoring clauses already past the target,
    // stop just before their earliest document. Their scores can then be
    // excluded from the upper bound for this block.
    let mut i = self.cost.len() - 1;
    while i > self.lead_index {
      let scorer = &mut scorers[self.cost[i].idx];
      let doc = (scorer.scorer).scoring_doc_id()?;
      if doc > target {
        upto = std::cmp::min(upto, doc - 1);
      } else {
        break;
      }
      i -= 1;
    }

    Ok(upto)
  }

  /// Moves the lead forward past uncompetitive clauses, keeping at least one clause.
  pub(crate) fn set_min_competitive_score(&mut self, min_score: f32) {
    // A maximum equal to the threshold is still competitive.
    while (self.lead_index + 1 < self.cost.len())
      && min_score > self.cost[self.lead_index].max_score
    {
      self.lead_index += 1;
    }
  }
}
struct Cost {
  max_score: f32,
  idx: usize,
  iter_cost: i64,
}
impl Cost {
  fn new(max_score: f32, idx: usize, iter_cost: i64) -> Self {
    Self {
      max_score,
      idx,
      iter_cost,
    }
  }
}
