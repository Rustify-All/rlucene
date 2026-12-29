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

use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, NO_MORE_DOCS,
};
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use std::fmt::{self, Display, Formatter};

/// Wraps spans with additional assertions.
pub(crate) struct AssertingSpans<S> {
  inner: S,
  doc: i32,
  state: State,
  last_doc: i32,
}

/// Tracks the current state of these spans.
#[derive(Debug, PartialEq, Eq)]
enum State {
  /// Document iteration has not yet begun. `doc_id()` is `-1`.
  DocStart,
  /// Two-phase iteration has moved to a candidate. Wait to use its positions
  /// until `matches()` succeeds. It has either not run or returned `false`.
  DocUnverified,
  /// The document ID is valid, but position iteration has not yet begun.
  /// Both `start_position()` and `end_position()` are `-1`.
  PosStart,
  /// The document ID is valid and `-1 < start_position() < NO_MORE_POSITIONS`.
  Iterating,
  /// Positions in this document are exhausted. Both positions equal `NO_MORE_POSITIONS`.
  PosFinished,
  /// Documents are exhausted. `doc_id()` equals `NO_MORE_DOCS`.
  DocFinished,
}

impl<S: Spans> AssertingSpans<S> {
  pub(crate) fn new(inner: S) -> Self {
    Self {
      inner,
      doc: -1,
      state: State::DocStart,
      last_doc: -1,
    }
  }

  fn check_current_positions(&self) {
    let start = self.inner.start_position();
    let end = self.inner.end_position();

    match self.state {
      State::DocStart | State::DocUnverified | State::PosStart => {
        assert_eq!(start, -1, "invalid start_position (should be -1)");
        assert_eq!(end, -1, "invalid end_position (should be -1)");
      },
      State::PosFinished => {
        assert_eq!(
          start, NO_MORE_POSITIONS,
          "invalid start_position (should be NO_MORE_POSITIONS)"
        );
        assert_eq!(
          end, NO_MORE_POSITIONS,
          "invalid end_position (should be NO_MORE_POSITIONS)"
        );
      },
      State::Iterating | State::DocFinished => {
        assert!(start >= 0, "invalid start_position (negative): {start}");
        assert!(
          start <= end,
          "invalid start_position ({start} > end_position {end})"
        );
      },
    }
  }

  fn set_doc(&mut self, doc: i32, state: State) {
    self.state = if doc == NO_MORE_DOCS {
      State::DocFinished
    } else {
      if state == State::PosStart {
        assert_eq!(
          self.inner.start_position(),
          -1,
          "invalid initial start_position (should be -1)"
        );
        assert_eq!(
          self.inner.end_position(),
          -1,
          "invalid initial end_position (should be -1)"
        );
      }
      state
    };
    self.doc = doc;
  }
}

impl<S: Spans> Spans for AssertingSpans<S> {
  fn next_start_position(&mut self) -> Result<i32> {
    assert_ne!(
      self.state,
      State::DocStart,
      "invalid position access on doc {}",
      self.doc
    );
    assert_ne!(
      self.state,
      State::DocFinished,
      "invalid position access on doc {}",
      self.doc
    );
    assert_ne!(
      self.state,
      State::DocUnverified,
      "invalid position access on doc {}",
      self.doc
    );
    self.check_current_positions();

    // Move to the next position.
    let prev = self.inner.start_position();
    let start = self.inner.next_start_position()?;
    assert!(
      start >= prev,
      "invalid start_position (positions went backwards from {prev} to {start})"
    );
    // Switch states if the positions are exhausted.
    self.state = if start == NO_MORE_POSITIONS {
      State::PosFinished
    } else {
      State::Iterating
    };

    // Check the new positions against the updated state.
    self.check_current_positions();
    Ok(start)
  }

  fn start_position(&self) -> i32 {
    self.check_current_positions();
    self.inner.start_position()
  }

  fn end_position(&self) -> i32 {
    self.check_current_positions();
    self.inner.end_position()
  }

  fn width(&self) -> i32 {
    assert_eq!(self.state, State::Iterating);
    let distance = self.inner.width();
    assert!(distance >= 0);
    distance
  }

  fn collect<V: SpanCollector>(&mut self, collector: &mut V) -> Result<()> {
    assert_eq!(
      self.state,
      State::Iterating,
      "collect() called in an illegal state"
    );
    self.inner.collect(collector)
  }

  fn positions_cost(&self) -> f32 {
    let cost = self.inner.positions_cost();
    assert!(!cost.is_nan(), "positions_cost() should not be NaN");
    assert!(cost > 0.0, "positions_cost() must be positive");
    cost
  }

  fn has_two_phase_iterator(&self) -> bool {
    self.inner.has_two_phase_iterator()
  }
}

impl<S: Spans> DocIdSetIteratorExtensions for AssertingSpans<S> {}
impl<S: Spans> BitSetIteratorAccess for AssertingSpans<S> {}

impl<S: Spans> DocIdSetIterator for AssertingSpans<S> {
  fn doc_id(&self) -> i32 {
    let doc = self.inner.doc_id();
    assert_eq!(
      doc, self.doc,
      "doc_id differs from the document last returned by next_doc or advance"
    );
    doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    assert_ne!(
      self.state,
      State::DocFinished,
      "next_doc() called after NO_MORE_DOCS"
    );
    let doc = self.inner.next_doc()?;
    assert!(
      doc > self.doc,
      "backwards next_doc from {} to {doc}",
      self.doc
    );
    self.set_doc(doc, State::PosStart);
    Ok(self.doc_id())
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    assert_ne!(
      self.state,
      State::DocFinished,
      "advance() called after NO_MORE_DOCS"
    );
    assert!(
      target > self.doc,
      "target must be > doc_id(), got {target} <= {}",
      self.doc
    );
    let doc = self.inner.advance(target)?;
    assert!(doc >= target, "backwards advance from {target} to {doc}");
    self.set_doc(doc, State::PosStart);
    Ok(self.doc_id())
  }

  fn cost(&self) -> Result<i64> {
    self.inner.cost()
  }
}

// The approximation and two-phase methods share the owning spans cursor.
impl<S: Spans> ApproximationDISI for AssertingSpans<S> {
  fn approx_doc_id(&self) -> i32 {
    if !self.has_two_phase_iterator() {
      return self.doc_id();
    }
    let doc = self.inner.approx_doc_id();
    assert_eq!(doc, self.doc_id());
    doc
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    if !self.has_two_phase_iterator() {
      return self.next_doc();
    }
    assert_ne!(
      self.state,
      State::DocFinished,
      "next_doc() called after NO_MORE_DOCS"
    );
    let doc = self.inner.approx_next_doc()?;
    assert!(
      doc > self.doc,
      "backwards next_doc from {} to {doc}",
      self.doc
    );
    self.set_doc(doc, State::DocUnverified);
    Ok(self.approx_doc_id())
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    if !self.has_two_phase_iterator() {
      return self.advance(target);
    }
    assert_ne!(
      self.state,
      State::DocFinished,
      "advance() called after NO_MORE_DOCS"
    );
    assert!(
      target > self.doc,
      "target must be > doc_id(), got {target} <= {}",
      self.doc
    );
    let doc = self.inner.approx_advance(target)?;
    assert!(doc >= target, "backwards advance from {target} to {doc}");
    self.set_doc(doc, State::DocUnverified);
    Ok(self.approx_doc_id())
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    assert!(self.approx_doc_id() < target);
    loop {
      let doc = self.approx_next_doc()?;
      if doc >= target {
        return Ok(doc);
      }
    }
  }

  fn approx_cost(&self) -> Result<i64> {
    if self.has_two_phase_iterator() {
      self.inner.approx_cost()
    } else {
      self.cost()
    }
  }
}

impl<S: Spans> ApproximationBitSetAccess for AssertingSpans<S> {
  fn approx_is_bit_iter(&self) -> bool {
    self.is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.bit_set_length()
  }
}

impl<S: Spans> TwoPhaseIterator for AssertingSpans<S> {
  fn matches(&mut self) -> Result<bool> {
    if !self.has_two_phase_iterator() {
      return Ok(true);
    }
    let doc = self.approx_doc_id();
    assert!(
      doc != -1 && doc != NO_MORE_DOCS,
      "matches() should not be called on doc ID {doc}"
    );
    assert_ne!(
      self.last_doc, doc,
      "matches() has been called twice on doc ID {doc}"
    );
    self.last_doc = doc;
    let matched = self.inner.matches()?;
    if matched {
      self.state = State::PosStart;
    }
    Ok(matched)
  }

  fn match_cost(&self) -> f32 {
    if !self.has_two_phase_iterator() {
      return 0.0;
    }
    let cost = self.inner.match_cost();
    assert!(
      !cost.is_nan(),
      "match_cost()={cost} should not be NaN on doc ID {}",
      self.approx_doc_id()
    );
    assert!(
      cost >= 0.0,
      "match_cost()={cost} should be nonnegative on doc ID {}",
      self.approx_doc_id()
    );
    cost
  }
}

impl<S: Display> Display for AssertingSpans<S> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(f, "Asserting({})", self.inner)
  }
}
