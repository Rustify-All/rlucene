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
use crate::core::util::error::lucene_error::Result;

/// Returned by [`IntervalIterator::next_interval`] when there are no more matching
/// intervals on the current document.
pub const NO_MORE_INTERVALS: i32 = i32::MAX;

/// A [`DocIdSetIterator`] that also iterates over matching intervals in each document.
///
/// After positioning the iterator on a document with [`DocIdSetIterator::advance`]
/// or [`DocIdSetIterator::next_doc`], call [`next_interval`](Self::next_interval)
/// until it returns [`NO_MORE_INTERVALS`].
///
/// [`start`](Self::start) and [`end`](Self::end) give the bounds of the current
/// interval. Both return `-1` on a new document before the first call to
/// [`next_interval`](Self::next_interval).
///
/// The first call to [`next_interval`](Self::next_interval) on a document may
/// already return [`NO_MORE_INTERVALS`].
pub trait IntervalIterator: DocIdSetIterator {
  /// The start of the current interval.
  ///
  /// Returns `-1` before the first call to [`next_interval`](Self::next_interval)
  /// and [`NO_MORE_INTERVALS`] once the iterator is exhausted.
  fn start(&self) -> Result<i32>;

  /// The end of the current interval.
  ///
  /// Returns `-1` before the first call to [`next_interval`](Self::next_interval)
  /// and [`NO_MORE_INTERVALS`] once the iterator is exhausted.
  fn end(&self) -> Result<i32>;

  /// The number of gaps between the immediate sub-intervals of the current
  /// interval. This excludes gaps inside those sub-intervals.
  ///
  /// Do not call this before [`next_interval`](Self::next_interval) or after
  /// it has returned [`NO_MORE_INTERVALS`].
  fn gaps(&self) -> Result<i32>;

  /// The width of the current interval.
  fn width(&self) -> Result<i32> {
    Ok(self.end()?.wrapping_sub(self.start()?).wrapping_add(1))
  }

  /// Advances to the next interval.
  ///
  /// Do not call this after [`DocIdSetIterator::next_doc`] or
  /// [`DocIdSetIterator::advance`] returns
  /// [`NO_MORE_DOCS`](crate::core::search::doc_id_set_iterator::NO_MORE_DOCS).
  /// Please report existing code that does so. Repeated calls after this
  /// method returns [`NO_MORE_INTERVALS`] on the current document are allowed.
  ///
  /// Returns the start of the next interval, or [`NO_MORE_INTERVALS`] if
  /// there are no more intervals on the current document.
  fn next_interval(&mut self) -> Result<i32>;

  /// An estimate of the average cost of iterating over all intervals in a document.
  ///
  /// See [`TwoPhaseIterator::match_cost`](crate::core::search::two_phase_iterator::TwoPhaseIterator::match_cost).
  fn match_cost(&self) -> f32;
}

// The parent owns the child iterators. A child is popped before it advances,
// so its position stays valid until it leaves the queue.
#[derive(Clone, Copy)]
pub(super) struct IntervalPosition {
  pub(super) ord: usize,
  pub(super) start: i32,
  pub(super) end: i32,
}

impl IntervalPosition {
  pub(super) fn new(ord: usize, it: &impl IntervalIterator) -> Result<Self> {
    Ok(Self {
      ord,
      start: it.start()?,
      end: it.end()?,
    })
  }
}
