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

/// The result of checking a candidate span.
pub enum AcceptStatus {
  /// Accept the candidate.
  Yes,
  /// Reject the candidate and continue to the next position.
  No,
  /// Reject the candidate and skip the remaining positions in this document.
  NoMoreInCurrentDoc,
}

/// Supplies the position predicate for a [FilterSpans].
pub trait SpanAcceptor<S: Spans> {
  /// Decide whether to accept the wrapped spans at their current position.
  fn accept(&mut self, candidate: &mut S) -> Result<AcceptStatus>;
}

/// Wraps a spans iterator and filters its matches through an acceptor.
pub struct FilterSpans<S, A> {
  inner: S,
  acceptor: A,
  at_first_in_current_doc: bool,
  start_pos: i32,
}

impl<S: Spans, A: SpanAcceptor<S>> FilterSpans<S, A> {
  /// Wrap the given spans with a position filter.
  pub fn new(inner: S, acceptor: A) -> Self {
    Self {
      inner,
      acceptor,
      at_first_in_current_doc: false,
      start_pos: -1,
    }
  }

  /// Find the first accepted position on the current document.
  fn two_phase_current_doc_matches(&mut self) -> Result<bool> {
    self.at_first_in_current_doc = false;
    self.start_pos = self.inner.next_start_position()?;
    debug_assert_ne!(self.start_pos, NO_MORE_POSITIONS);
    loop {
      match self.acceptor.accept(&mut self.inner)? {
        AcceptStatus::Yes => {
          self.at_first_in_current_doc = true;
          return Ok(true);
        },
        AcceptStatus::No => {
          self.start_pos = self.inner.next_start_position()?;
          if self.start_pos != NO_MORE_POSITIONS {
            continue;
          }
        },
        AcceptStatus::NoMoreInCurrentDoc => {},
      }
      self.start_pos = -1;
      return Ok(false);
    }
  }
}

impl<S: Spans, A: SpanAcceptor<S>> DocIdSetIteratorExtensions for FilterSpans<S, A> {}
impl<S: Spans, A: SpanAcceptor<S>> BitSetIteratorAccess for FilterSpans<S, A> {}

impl<S: Spans, A: SpanAcceptor<S>> DocIdSetIterator for FilterSpans<S, A> {
  fn next_doc(&mut self) -> Result<i32> {
    loop {
      let doc = self.inner.next_doc()?;
      if doc == NO_MORE_DOCS || self.two_phase_current_doc_matches()? {
        return Ok(doc);
      }
    }
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    let mut doc = self.inner.advance(target)?;
    while doc != NO_MORE_DOCS {
      if self.two_phase_current_doc_matches()? {
        break;
      }
      doc = self.inner.next_doc()?;
    }
    Ok(doc)
  }

  fn doc_id(&self) -> i32 {
    self.inner.doc_id()
  }

  fn cost(&self) -> Result<i64> {
    self.inner.cost()
  }
}

// The child's exact cursor supplies the approximation when it has no TPI.
impl<S: Spans, A: SpanAcceptor<S>> ApproximationDISI for FilterSpans<S, A> {
  fn approx_doc_id(&self) -> i32 {
    self.inner.approx_doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.inner.approx_next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.approx_advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.approx_slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.inner.approx_cost()
  }
}

impl<S: Spans, A: SpanAcceptor<S>> ApproximationBitSetAccess for FilterSpans<S, A> {
  fn approx_is_bit_iter(&self) -> bool {
    self.inner.approx_is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.inner.approx_get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.inner.approx_set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.inner.approx_bit_set_length()
  }
}

impl<S: Spans, A: SpanAcceptor<S>> TwoPhaseIterator for FilterSpans<S, A> {
  fn matches(&mut self) -> Result<bool> {
    if self.inner.has_two_phase_iterator() && !self.inner.matches()? {
      return Ok(false);
    }
    self.two_phase_current_doc_matches()
  }

  fn match_cost(&self) -> f32 {
    if self.inner.has_two_phase_iterator() {
      self.inner.match_cost() // Underestimate.
    } else {
      self.inner.positions_cost() // Overestimate.
    }
  }
}

impl<S: Spans, A: SpanAcceptor<S>> Spans for FilterSpans<S, A> {
  fn next_start_position(&mut self) -> Result<i32> {
    if self.at_first_in_current_doc {
      self.at_first_in_current_doc = false;
      return Ok(self.start_pos);
    }

    loop {
      self.start_pos = self.inner.next_start_position()?;
      if self.start_pos == NO_MORE_POSITIONS {
        return Ok(NO_MORE_POSITIONS);
      }
      match self.acceptor.accept(&mut self.inner)? {
        AcceptStatus::Yes => return Ok(self.start_pos),
        AcceptStatus::No => {},
        AcceptStatus::NoMoreInCurrentDoc => {
          // The filter is ahead of the wrapped spans for this document.
          self.start_pos = NO_MORE_POSITIONS;
          return Ok(NO_MORE_POSITIONS);
        },
      }
    }
  }

  fn start_position(&self) -> i32 {
    if self.at_first_in_current_doc {
      -1
    } else {
      self.start_pos
    }
  }

  fn end_position(&self) -> i32 {
    if self.at_first_in_current_doc {
      -1
    } else if self.start_pos != NO_MORE_POSITIONS {
      self.inner.end_position()
    } else {
      NO_MORE_POSITIONS
    }
  }

  fn width(&self) -> i32 {
    self.inner.width()
  }

  fn collect<V: SpanCollector>(&mut self, collector: &mut V) -> Result<()> {
    self.inner.collect(collector)
  }

  fn positions_cost(&self) -> f32 {
    panic_invariant!(
      "positions_cost is only called when as_two_phase_iterator returns None",
      "Filter spans do not expose a positions cost"
    )
  }

  fn has_two_phase_iterator(&self) -> bool {
    true
  }
}

impl<S: Display, A> Display for FilterSpans<S, A> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(f, "Filter({})", self.inner)
  }
}
