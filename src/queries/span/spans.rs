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
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_collector::SpanCollector;

/// Iterates over ranges of term positions in each document. Each span
/// has a start position and an exclusive end position. Spans are ordered
/// by increasing document ID, then start position, then end position.
pub trait Spans: DocIdSetIterator + TwoPhaseIterator {
  /// Returns the next start position in the current document. Every matching
  /// document has at least one span. After the last span, this returns
  /// [`NO_MORE_POSITIONS`].
  fn next_start_position(&mut self) -> Result<i32>;

  /// Returns the current start position, `-1` before the first call to
  /// [`Self::next_start_position`] on this document, or [`NO_MORE_POSITIONS`]
  /// after the last span.
  fn start_position(&self) -> i32;

  /// Returns the end position for the current start position, `-1` before
  /// the first call to [`Self::next_start_position`] on this document, or
  /// [`NO_MORE_POSITIONS`] after the last span.
  fn end_position(&self) -> i32;

  /// Returns the match width used to calculate sloppy frequency. Call this
  /// only on a valid document while positioned on a match. Smaller widths
  /// indicate better matches. The width must be nonnegative. A single term
  /// or an exact ordered match can have width zero.
  fn width(&self) -> i32;

  /// Collects postings data from the leaves of the current spans into
  /// the supplied [`SpanCollector`], `collector`.
  ///
  /// This method should only be called after
  /// [`next_start_position`](Spans::next_start_position), and before
  /// [`NO_MORE_POSITIONS`] has been reached.
  ///
  /// This API is experimental.
  fn collect<V>(&mut self, collector: &mut V) -> Result<()>
  where
    V: SpanCollector;

  /// Estimates the cost of using these spans' positions for one document.
  /// Call this only after [`Self::as_two_phase_iterator`] has returned `None`.
  /// The estimate is independent of the current document.
  ///
  /// This API is experimental.
  fn positions_cost(&self) -> f32;

  /// Returns a [`TwoPhaseIterator`] view of these spans. A return value of
  /// `None` indicates that two-phase iteration is unsupported.
  ///
  /// The view may borrow an iterator stored in these spans. Candidate advancement,
  /// match confirmation, and position iteration share the document cursor.
  ///
  /// See also [`Scorer::has_two_phase_iterator`](crate::core::search::scorer::Scorer::has_two_phase_iterator).
  fn as_two_phase_iterator(&mut self) -> Option<impl TwoPhaseIterator + '_>
  where
    Self: Sized,
  {
    self.has_two_phase_iterator().then_some(self)
  }

  /// Reports whether [`Spans::as_two_phase_iterator`] returns a view without
  /// mutably borrowing the cursor.
  fn has_two_phase_iterator(&self) -> bool {
    false
  }

  /// Called before the current document's frequency is calculated.
  fn do_start_current_doc(&mut self) -> Result<()> {
    Ok(())
  }

  /// Called each time the scorer advances these spans during frequency
  /// calculation.
  fn do_current_spans(&mut self) -> Result<()> {
    Ok(())
  }
}
pub const NO_MORE_POSITIONS: i32 = i32::MAX;
