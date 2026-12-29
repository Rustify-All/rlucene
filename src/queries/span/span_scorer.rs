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

use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::search::approximation_disi::ApproximationBitSetAccess;
use crate::core::search::approximation_disi::ApproximationDISI;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::similarities_impl::similarities::SimScorer;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::span::spans;
use crate::queries::span::spans::Spans;

/// A basic [`Scorer`] over [`Spans`].
///
/// This API is experimental.
pub struct SpanScorer<S, SS, N> {
  spans: S,
  scorer: Option<SS>,
  norms: Option<N>,
  /// Accumulated sloppy frequency, computed in `set_freq_current_doc`.
  freq: f32,
  /// Last document for which `set_freq_current_doc` was called.
  last_scored_doc: i32,
}

impl<S, SS, N> SpanScorer<S, SS, N> {
  /// Sole constructor.
  pub fn new(spans: S, scorer: Option<SS>, norms: Option<N>) -> Self {
    SpanScorer {
      spans,
      scorer,
      norms,
      freq: 0.0,
      last_scored_doc: -1,
    }
  }

  /// Returns the [`Spans`] for this scorer.
  pub fn get_spans(&self) -> &S {
    &self.spans
  }
}

impl<S, SS, N> SpanScorer<S, SS, N>
where
  S: Spans,
  SS: SimScorer,
  N: NumericDocValues,
{
  /// Scores the current document using the similarity and the accumulated
  /// slop-adjusted frequency. Each match contributes `1 / (1 + width)`,
  /// where [`Spans::width`] measures how closely the spans match.
  pub fn score_current_doc(&mut self) -> Result<f32> {
    let mut norm: i64 = 1;
    if let Some(ref mut norms) = self.norms
      && norms.advance_exact(self.spans.doc_id())?
    {
      norm = norms.long_value()?;
    }
    let scorer = self
      .scorer
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("scorer is None"))?;
    Ok(scorer.score(self.freq, norm))
  }

  /// Sets [`freq`](SpanScorer::freq) for the current document.
  ///
  /// This will be called at most once per document.
  fn set_freq_current_doc(&mut self) -> Result<()> {
    self.freq = 0.0;

    self.spans.do_start_current_doc()?;

    debug_assert_eq!(self.spans.start_position(), -1);
    debug_assert_eq!(self.spans.end_position(), -1);
    let mut prev_start_pos = -1;
    let mut prev_end_pos = -1;

    let mut start_pos = self.spans.next_start_position()?;
    debug_assert_ne!(start_pos, spans::NO_MORE_POSITIONS);
    while start_pos != spans::NO_MORE_POSITIONS {
      debug_assert!(start_pos >= prev_start_pos);
      let end_pos = self.spans.end_position();
      debug_assert_ne!(end_pos, spans::NO_MORE_POSITIONS);
      // A strict end-position comparison fails for some SpanOrQuery clauses on the same term.
      // Equal end positions are valid when start positions are equal.
      debug_assert!((start_pos != prev_start_pos) || (end_pos >= prev_end_pos));
      if self.scorer.is_none() {
        // Scores are unnecessary. Stop as soon as one match is known.
        self.freq = 1.0;
        return Ok(());
      }
      self.freq = (self.freq as f64 + 1.0 / (1.0 + self.spans.width() as f64)) as f32;
      self.spans.do_current_spans()?;
      prev_start_pos = start_pos;
      prev_end_pos = end_pos;
      start_pos = self.spans.next_start_position()?;
    }

    debug_assert_eq!(self.spans.start_position(), spans::NO_MORE_POSITIONS);
    debug_assert_eq!(self.spans.end_position(), spans::NO_MORE_POSITIONS);
    Ok(())
  }

  /// Ensures `set_freq_current_doc` is called once for the current document.
  fn ensure_freq(&mut self) -> Result<()> {
    let current_doc = self.spans.doc_id();
    if self.last_scored_doc != current_doc {
      self.set_freq_current_doc()?;
      self.last_scored_doc = current_doc;
    }
    Ok(())
  }

  /// Returns the intermediate sloppy frequency adjusted for edit distance.
  ///
  /// This API is for internal use.
  pub fn sloppy_freq(&mut self) -> Result<f32> {
    self.ensure_freq()?;
    Ok(self.freq)
  }
}

impl<S, SS, N> FixedScore for SpanScorer<S, SS, N> {}

impl<S, SS, N> Scorable for SpanScorer<S, SS, N>
where
  S: Spans,
  SS: SimScorer,
  N: NumericDocValues,
{
  type Child<'a>
    = crate::core::search::dummy::dummy_scorable::DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    self.ensure_freq()?;
    self.score_current_doc()
  }

  fn cost(&self) -> Result<i64> {
    self.spans.cost()
  }
}

impl<S, SS, N> DocIdSetIterator for SpanScorer<S, SS, N>
where
  S: Spans + 'static,
  SS: SimScorer,
  N: NumericDocValues,
{
  fn doc_id(&self) -> i32 {
    DocIdSetIterator::doc_id(&self.spans)
  }
  fn next_doc(&mut self) -> Result<i32> {
    DocIdSetIterator::next_doc(&mut self.spans)
  }
  fn advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::advance(&mut self.spans, target)
  }
  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::slow_advance(&mut self.spans, target)
  }
  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&self.spans)
  }
}
impl<S, SS, N> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for SpanScorer<S, SS, N>
where
  S: Spans + 'static,
  SS: SimScorer,
  N: NumericDocValues,
{
  fn get_fixed_bit_set(&self) -> Option<&crate::core::util::fixed_bit_set::FixedBitSet> {
    crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions::get_fixed_bit_set(
      &self.spans,
    )
  }
  fn get_sparse_fixed_bit_set(
    &self,
  ) -> Option<&crate::core::util::sparse_fixed_bit_set::SparseFixedBitSet> {
    crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions::get_sparse_fixed_bit_set(
      &self.spans,
    )
  }
  fn get_doc_base_fixed_bit_set(
    &self,
  ) -> Option<(usize, &crate::core::util::fixed_bit_set::FixedBitSet)> {
    crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions::get_doc_base_fixed_bit_set(
      &self.spans,
    )
  }
}
impl<S, SS, N> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for SpanScorer<S, SS, N>
where
  S: Spans + 'static,
  SS: SimScorer,
  N: NumericDocValues,
{
  fn is_bit_iter(&self) -> bool {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::is_bit_iter(&self.spans)
  }
  fn get(&self, index: usize) -> Result<bool> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::get(&self.spans, index)
  }
  fn set_doc_id(&mut self, doc: i32) -> Result<()> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::set_doc_id(&mut self.spans, doc)
  }
  fn bit_set_length(&self) -> Result<usize> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::bit_set_length(&self.spans)
  }
}
// Forward both approximation and match confirmation to the same spans cursor.
impl<S, SS, N> ApproximationDISI for SpanScorer<S, SS, N>
where
  S: Spans + 'static,
  SS: SimScorer,
  N: NumericDocValues,
{
  fn approx_doc_id(&self) -> i32 {
    self.spans.approx_doc_id()
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    self.spans.approx_next_doc()
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.spans.approx_advance(target)
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.spans.approx_slow_advance(target)
  }
  fn approx_cost(&self) -> Result<i64> {
    self.spans.approx_cost()
  }
}
impl<S, SS, N> ApproximationBitSetAccess for SpanScorer<S, SS, N>
where
  S: Spans + 'static,
  SS: SimScorer,
  N: NumericDocValues,
{
  fn approx_is_bit_iter(&self) -> bool {
    self.spans.approx_is_bit_iter()
  }
  fn approx_get(&self, index: usize) -> Result<bool> {
    self.spans.approx_get(index)
  }
  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.spans.approx_set_doc_id(doc)
  }
  fn approx_bit_set_length(&self) -> Result<usize> {
    self.spans.approx_bit_set_length()
  }
}

impl<S, SS, N> TwoPhaseIterator for SpanScorer<S, SS, N>
where
  S: Spans + 'static,
  SS: SimScorer,
  N: NumericDocValues,
{
  fn matches(&mut self) -> Result<bool> {
    self.spans.matches()
  }
  fn match_cost(&self) -> f32 {
    self.spans.match_cost()
  }
}

impl<S, SS, N> Scorer for SpanScorer<S, SS, N>
where
  S: Spans + 'static,
  SS: SimScorer,
  N: NumericDocValues,
{
  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.spans.doc_id())
  }

  fn get_max_score(&mut self, _upto: i32) -> Result<f32> {
    Ok(f32::INFINITY)
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    if self.spans.has_two_phase_iterator() {
      TwoPhaseState::Yes
    } else {
      TwoPhaseState::No
    }
  }
}
