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
use crate::core::search::disjunction_score_block_boundary_propagator::DisjunctionScoreBlockBoundaryPropagator;
use crate::core::search::disjunction_scorer::DisjunctionScorerBase;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::Scorer;
use crate::core::util::TryIntoInt;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::math_util::MathUtil;

/// Combines the scores of the children matching the current document of a disjunction.
/// Keep one maximum as `f32` and sum the other scores in `f64`. Multiply that sum by the
/// tie breaker, add the maximum and round the result to `f32`.
pub struct DisjunctionMaxScorer {
  disjunction_block_propagator: Option<DisjunctionScoreBlockBoundaryPropagator>,
  // Weight applied to the sum of all scores other than the maximum.
  tie_breaker_multiplier: f32,
}
impl DisjunctionMaxScorer {
  /// Builds the scoring strategy for `sub_scorers`. Only `TopScores` prepares block
  /// boundaries for shallow advances. The tie breaker weights all scores but one maximum.
  pub(crate) fn new<S>(
    tie_breaker_multiplier: f32,
    sub_scorers: &mut [S],
    score_mode: ScoreMode,
  ) -> Result<Self>
  where
    S: Scorer,
  {
    if tie_breaker_multiplier < 0.0 || tie_breaker_multiplier > 1.0 {
      return Err(LuceneError::illegal_argument(
        "tieBreakerMultiplier must be in [0, 1]",
      ));
    }

    let disjunction_block_propagator = if score_mode == ScoreMode::TopScores {
      Some(DisjunctionScoreBlockBoundaryPropagator::new(sub_scorers)?)
    } else {
      None
    };

    Ok(Self {
      tie_breaker_multiplier,
      disjunction_block_propagator,
    })
  }
}
impl DisjunctionScorerBase for DisjunctionMaxScorer {
  fn score<S>(&self, disi_wrapper: &mut [DisiWrapper<S>], top_list: Option<usize>) -> Result<f32>
  where
    S: Scorer,
  {
    let mut score_max: f32 = 0.0;
    let mut other_score_sum: f64 = 0.0;
    let mut w = match top_list {
      Some(idx) => &mut disi_wrapper[idx],
      None => return Ok(0f32),
    };
    loop {
      let sub_score = w.scorer.score()?;

      if sub_score >= score_max {
        other_score_sum += score_max as f64;
        score_max = sub_score;
      } else {
        other_score_sum += sub_score as f64;
      }
      match w.next {
        Some(idx) => {
          w = &mut disi_wrapper[idx];
        },
        None => break,
      }
    }

    Ok((score_max as f64 + other_score_sum * self.tie_breaker_multiplier as f64) as f32)
  }

  fn advance_shallow<S>(&mut self, target: i32, disi_wrapper: &mut [DisiWrapper<S>]) -> Result<i32>
  where
    S: Scorer,
  {
    match self.disjunction_block_propagator {
      Some(ref mut propagator) => propagator.advance_shallow(target, disi_wrapper),
      None => Err(LuceneError::not_implemented("")),
    }
  }

  fn get_max_score<S>(&mut self, upto: i32, disi_wrapper: &mut [DisiWrapper<S>]) -> Result<f32>
  where
    S: Scorer,
  {
    let mut score_max: f32 = 0.0;
    let mut other_score_sum: f64 = 0.0;

    for scorer in disi_wrapper.iter_mut() {
      if (scorer.scorer).scoring_doc_id()? <= upto {
        let sub_score = scorer.scorer.get_max_score(upto)?;

        if sub_score >= score_max {
          other_score_sum += score_max as f64;
          score_max = sub_score;
        } else {
          other_score_sum += sub_score as f64;
        }
      }
    }

    if self.tie_breaker_multiplier == 0.0 {
      Ok(score_max)
    } else {
      // The scoring and bounding loops may sum the other scores in different
      // orders. Allow for rounding in both sums before applying the tie breaker.
      let bound =
        1.0 + 2.0 * MathUtil::sum_relative_error_bound((disi_wrapper.len() - 1).try_convert()?);

      other_score_sum *= bound;

      let result = score_max as f64 + other_score_sum * self.tie_breaker_multiplier as f64;
      Ok(result as f32)
    }
  }

  fn set_min_competitive_score<S>(
    &mut self,
    min_score: f32,
    disi_wrapper: &mut [DisiWrapper<S>],
  ) -> Result<()>
  where
    S: Scorer,
  {
    if let Some(ref mut propagator) = self.disjunction_block_propagator {
      propagator.set_min_competitive_score(min_score);
    }
    if self.tie_breaker_multiplier == 0.0 {
      // TODO: Can the queue drop scorers whose upper bounds fall below the threshold?
      for scorer in disi_wrapper.iter_mut() {
        scorer.scorer.set_min_competitive_score(min_score)?;
      }
    }
    Ok(())
  }
}
