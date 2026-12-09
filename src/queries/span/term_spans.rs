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

use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, NO_MORE_DOCS,
};
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use std::fmt::{self, Display, Formatter};
use std::sync::Arc;

/// Expert: Public for extension only. This does not work correctly for terms
/// indexed at position `i32::MAX`.
pub struct TermSpans<P> {
  postings: P,
  term: Arc<Term>,
  doc: i32,
  freq: i32,
  count: i32,
  position: i32,
  positions_cost: f32,
}

impl<P: PostingsEnum> TermSpans<P> {
  pub fn new(postings: P, term: Arc<Term>, positions_cost: f32) -> Self {
    debug_assert!(positions_cost > 0.0); // Otherwise the TermSpans should not be created.
    Self {
      postings,
      term,
      doc: -1,
      freq: 0,
      count: 0,
      position: -1,
      positions_cost,
    }
  }
}

impl<P: PostingsEnum> DocIdSetIterator for TermSpans<P> {
  fn next_doc(&mut self) -> Result<i32> {
    self.doc = self.postings.next_doc()?;
    if self.doc != NO_MORE_DOCS {
      self.freq = self.postings.freq()?;
      debug_assert!(self.freq >= 1);
      self.count = 0;
    }
    self.position = -1;
    Ok(self.doc)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    debug_assert!(target > self.doc);
    self.doc = self.postings.advance(target)?;
    if self.doc != NO_MORE_DOCS {
      self.freq = self.postings.freq()?;
      debug_assert!(self.freq >= 1);
      self.count = 0;
    }
    self.position = -1;
    Ok(self.doc)
  }

  fn doc_id(&self) -> i32 {
    self.doc
  }

  fn cost(&self) -> Result<i64> {
    self.postings.cost()
  }
}

impl<P: PostingsEnum> DocIdSetIteratorExtensions for TermSpans<P> {}

impl<P: PostingsEnum> BitSetIteratorAccess for TermSpans<P> {}

// Term postings are exact. The approximation methods use the same cursor
// while Spans::as_two_phase_iterator still returns None.
impl<P: PostingsEnum> ApproximationDISI for TermSpans<P> {
  fn approx_doc_id(&self) -> i32 {
    self.doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.cost()
  }
}

impl<P: PostingsEnum> ApproximationBitSetAccess for TermSpans<P> {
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

impl<P: PostingsEnum> TwoPhaseIterator for TermSpans<P> {
  fn matches(&mut self) -> Result<bool> {
    Ok(true)
  }

  fn match_cost(&self) -> f32 {
    0.0
  }
}

impl<P: PostingsEnum> Spans for TermSpans<P> {
  fn next_start_position(&mut self) -> Result<i32> {
    if self.count == self.freq {
      debug_assert_ne!(self.position, NO_MORE_POSITIONS);
      self.position = NO_MORE_POSITIONS;
      return Ok(self.position);
    }
    let prev_position = self.position;
    self.position = self.postings.next_position()?;
    debug_assert!(
      self.position >= prev_position,
      "prevPosition={prev_position} > position={}",
      self.position
    );
    debug_assert_ne!(self.position, NO_MORE_POSITIONS); // An i32 end position is not possible.
    self.count += 1;
    Ok(self.position)
  }

  fn start_position(&self) -> i32 {
    self.position
  }

  fn end_position(&self) -> i32 {
    match self.position {
      -1 => -1,
      NO_MORE_POSITIONS => NO_MORE_POSITIONS,
      position => position + 1,
    }
  }

  fn width(&self) -> i32 {
    0
  }

  fn collect<V: SpanCollector>(&mut self, collector: &mut V) -> Result<()> {
    collector.collect_leaf(&mut self.postings, self.position, &self.term)
  }

  fn positions_cost(&self) -> f32 {
    self.positions_cost
  }
}

impl<P> Display for TermSpans<P> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(f, "spans({})@", self.term)?;
    match self.doc {
      -1 => f.write_str("START"),
      NO_MORE_DOCS => f.write_str("ENDDOC"),
      doc if self.position == NO_MORE_POSITIONS => write!(f, "{doc} - ENDPOS"),
      doc => write!(f, "{doc} - {}", self.position),
    }
  }
}

impl<P: PostingsEnum> TermSpans<P> {
  pub fn get_postings(&mut self) -> &mut P {
    &mut self.postings
  }
}
