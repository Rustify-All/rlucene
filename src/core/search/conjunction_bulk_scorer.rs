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

use crate::core::search::bulk_scorer::BulkScorer;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::scorable::{ChildScorable, Scorable};
use crate::core::search::scorer::Scorer;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use smallvec::SmallVec;
/// Bulk scorer for a conjunction of at least two single-phase scorers. It intersects their
/// [`DocIdSetIterator`]s directly. For clauses that require
/// [`TwoPhaseIterator`](crate::core::search::two_phase_iterator::TwoPhaseIterator) checks,
/// use [`ConjunctionScorer`](crate::core::search::conjunction_scorer::ConjunctionScorer).
pub struct ConjunctionBulkScorer<S> {
  // The first two scorers in cost order drive the intersection. The input-to-sorted
  // index map preserves the original order for scoring and child access.
  all_scores: Box<[S]>,
  required_scoring_len: usize,
  all_scores_input_idx: Box<[usize]>,
}
impl<S> ConjunctionBulkScorer<S>
where
  S: Scorer,
{
  pub(crate) fn new(required_scoring: Vec<S>, required_no_scoring: Vec<S>) -> Result<Self> {
    let required_scoring_len = required_scoring.len();
    let num_clauses = required_scoring_len + required_no_scoring.len();
    if num_clauses <= 1 {
      return Err(LuceneError::illegal_argument(format!(
        "Expected 2 or more clauses, got {num_clauses}"
      )));
    }
    let mut costs: SmallVec<(i64, usize), 8> = SmallVec::with_capacity(num_clauses);
    let mut i = 0usize;
    let mut tmp_all_scores = Vec::with_capacity(num_clauses);
    for scorer in required_scoring.into_iter() {
      costs.push((DocIdSetIterator::cost(&scorer)?, i));
      tmp_all_scores.push(Some(scorer));
      i += 1;
    }

    for scorer in required_no_scoring.into_iter() {
      costs.push((DocIdSetIterator::cost(&scorer)?, i));
      tmp_all_scores.push(Some(scorer));
      i += 1;
    }

    costs.sort_by_key(|a| a.0);

    let mut all_scores = Vec::with_capacity(num_clauses);
    let mut all_scores_input_idx = vec![0; num_clauses].into_boxed_slice();
    for (_, idx) in costs {
      let scorer = tmp_all_scores[idx]
        .take()
        .ok_or_else(|| LuceneError::illegal_state("scorer is missing"))?;
      all_scores_input_idx[idx] = all_scores.len();
      all_scores.push(scorer);
    }

    Ok(Self {
      all_scores: all_scores.into_boxed_slice(),
      required_scoring_len,
      all_scores_input_idx,
    })
  }

  fn score_with_accept_docs<CLC: LeafCollector>(
    &mut self,
    collector: &mut CLC,
    accepts: impl Fn(i32) -> Result<bool>,
    min: i32,
    max: i32,
  ) -> Result<i32> {
    let (mut lead1_doc_id, lead2_doc_id) = {
      let (first, rest) = self.all_scores.split_at_mut(1);
      let lead1 = &mut first[0];

      let (second, _) = rest.split_at_mut(1);
      let lead2 = &mut second[0];
      debug_assert!({ DocIdSetIterator::doc_id(&lead1) >= DocIdSetIterator::doc_id(&lead2) });

      if DocIdSetIterator::doc_id(&lead1) < min {
        lead1.advance(min)?;
      }
      if DocIdSetIterator::doc_id(&lead1) >= max {
        return Ok(DocIdSetIterator::doc_id(&lead1));
      }
      (
        DocIdSetIterator::doc_id(&lead1),
        DocIdSetIterator::doc_id(&lead2),
      )
    };
    collector.set_scorer(&mut ScorableImpl::new(self))?;
    let has_competitive_iterator = collector.competitive_iterator()?.is_some();

    // The main loop needs lead1 strictly ahead of lead2 so it can advance lead2 directly.
    // At a window boundary the leads may already agree. Test that document separately
    // and move lead1 forward before entering the loop.
    if lead1_doc_id == lead2_doc_id {
      let doc = lead1_doc_id;
      if accepts(doc)? {
        let mut matched = true;
        {
          let (first, rest) = self.all_scores.split_at_mut(1);
          let lead1 = &mut first[0];
          let (_, other_scorers) = rest.split_at_mut(1);

          let competitive_iterator = if has_competitive_iterator {
            collector.competitive_iterator()?
          } else {
            None
          };
          for it in other_scorers {
            if DocIdSetIterator::doc_id(&it) < doc {
              let next = it.advance(doc)?;
              if next != doc {
                lead1.advance(next)?;
                matched = false;
                break;
              }
            }
            debug_assert!(DocIdSetIterator::doc_id(&it) == doc);
          }
          if matched && let Some(mut it) = competitive_iterator {
            if it.doc_id() < doc {
              let next = it.advance(doc)?;
              if next != doc {
                lead1.advance(next)?;
                matched = false;
              }
            }
            debug_assert!(!matched || it.doc_id() == doc);
          }
          lead1_doc_id = DocIdSetIterator::doc_id(&lead1);
        }

        if matched {
          collector.collect(doc, &mut ScorableImpl::new(self))?;
          let (first, _) = self.all_scores.split_at_mut(1);
          let lead1 = &mut first[0];
          lead1.next_doc()?;
          lead1_doc_id = DocIdSetIterator::doc_id(&lead1);
        }
      } else {
        let (first, _) = self.all_scores.split_at_mut(1);
        let lead1 = &mut first[0];
        lead1.next_doc()?;
        lead1_doc_id = DocIdSetIterator::doc_id(&lead1);
      }
    }

    let mut doc = lead1_doc_id;
    // A new scoring window may start with an extra iterator already on doc.
    let mut others_behind = false;

    'advance_head: while doc < max {
      {
        let (first, rest) = self.all_scores.split_at_mut(1);
        let lead1 = &mut first[0];
        let (second, other_scorers) = rest.split_at_mut(1);
        let lead2 = &mut second[0];

        debug_assert!(DocIdSetIterator::doc_id(&lead2) < doc);

        if !accepts(doc)? {
          doc = lead1.next_doc()?;
          continue;
        }
        // The second lead is strictly behind doc, so advance without a position check.
        let next2 = lead2.advance(doc)?;
        if next2 != doc {
          doc = lead1.advance(next2)?;
          if doc != next2 {
            continue;
          } else if doc >= max {
            break;
          } else if !accepts(doc)? {
            doc = lead1.next_doc()?;
            continue;
          }
        }
        debug_assert!(DocIdSetIterator::doc_id(&lead2) == doc);

        let competitive_iterator = if has_competitive_iterator {
          collector.competitive_iterator()?
        } else {
          None
        };
        for it in other_scorers {
          if others_behind || DocIdSetIterator::doc_id(&it) < doc {
            let next = it.advance(doc)?;
            if next != doc {
              others_behind = false;
              doc = lead1.advance(next)?;
              continue 'advance_head;
            }
          }
          debug_assert!(DocIdSetIterator::doc_id(&it) == doc);
        }
        if let Some(mut it) = competitive_iterator {
          if it.doc_id() < doc {
            let next = it.advance(doc)?;
            if next != doc {
              doc = lead1.advance(next)?;
              continue 'advance_head;
            }
          }
          debug_assert!(it.doc_id() == doc);
        }
      }
      collector.collect(doc, &mut ScorableImpl::new(self))?;
      let (first, _) = self.all_scores.split_at_mut(1);
      let lead1 = &mut first[0];
      doc = lead1.next_doc()?;
      // All other scorers were on the collected document.
      others_behind = true;
    }
    let (first, _) = self.all_scores.split_at_mut(1);
    let lead1 = &mut first[0];
    Ok(DocIdSetIterator::doc_id(&lead1))
  }
}

impl<S> BulkScorer for ConjunctionBulkScorer<S>
where
  S: Scorer,
{
  fn score<CLC: LeafCollector, AB: Bits + ?Sized>(
    &mut self,
    collector: &mut CLC,
    accept_docs: Option<&AB>,
    min: i32,
    max: i32,
  ) -> Result<i32> {
    match accept_docs {
      Some(bits) => self.score_with_accept_docs(collector, |doc| bits.get(doc as usize), min, max),
      None => self.score_with_accept_docs(collector, |_| Ok(true), min, max),
    }
  }

  fn cost(&mut self) -> Result<i64> {
    DocIdSetIterator::cost(&self.all_scores[0])
  }
}

struct ScorableImpl<'a, S> {
  base: &'a mut ConjunctionBulkScorer<S>,
}
impl<'a, S> ScorableImpl<'a, S> {
  fn new(base: &'a mut ConjunctionBulkScorer<S>) -> Self {
    Self { base }
  }
}
impl<S> Scorable for ScorableImpl<'_, S>
where
  S: Scorer,
{
  type Child<'a>
    = &'a mut S
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    let mut score = 0f64;
    // Read the scoring prefix in original input order through the index map. Filters
    // participate in matching but do not contribute to the sum.
    let all_scores = self.base.all_scores.as_mut();
    for scorer in &self.base.all_scores_input_idx[..self.base.required_scoring_len] {
      score += all_scores[*scorer].score()? as f64;
    }
    Ok(score as f32)
  }

  fn get_children(&mut self) -> Result<Vec<ChildScorable<Self::Child<'_>>>> {
    let mut scorers: SmallVec<_, 8> = SmallVec::with_capacity(self.base.all_scores.len());
    scorers.extend(self.base.all_scores.iter_mut().map(Some));
    self
      .base
      .all_scores_input_idx
      .iter()
      .map(|&idx| {
        let scorer = scorers[idx]
          .take()
          .ok_or_else(|| LuceneError::illegal_state("duplicate conjunction child"))?;
        Ok(ChildScorable::new(scorer, "MUST"))
      })
      .collect()
  }

  fn cost(&self) -> Result<i64> {
    Err(LuceneError::unsupported_operation(""))
  }
}

impl<S> crate::core::search::scorable::FixedScore for ScorableImpl<'_, S> {}
