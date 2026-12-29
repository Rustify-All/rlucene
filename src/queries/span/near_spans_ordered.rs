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
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions,
};
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::conjunction_spans::{ConjunctionSpans, impl_near_spans_base};
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::span_query::SpanQuerySpans;
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use std::fmt::{Display, Formatter, Result as FormatResult};

/// Forms ordered matches for a `SpanNearQuery` from non-overlapping child
/// spans within a maximum slop.
///
/// Each match uses the minimum slop for its first child span. Slop is the
/// sum of the distances between successive children. Successive matches use
/// successive child spans.
///
/// The resulting matches can overlap when slop is at least one. For example,
/// querying `t1 t2 t3` can match twice in this fragment.
///
/// ```text
/// t1 t2 t1 t3 t2 t3
/// t1 t2 .. t3
///       t1 .. t2 t3
/// ```
///
/// This is an internal iterator for specialized use. Most callers should
/// construct a `SpanNearQuery` and let its weight choose the iterator.
pub(super) struct NearSpansOrdered<P: PostingsEnum> {
  base: ConjunctionSpans<P>,
  match_start: i32,
  match_end: i32,
  match_width: i32,
  allowed_slop: i32,
}

impl<P: PostingsEnum> NearSpansOrdered<P> {
  pub(super) fn new(allowed_slop: i32, sub_spans: Vec<SpanQuerySpans<P>>) -> Result<Self> {
    Ok(Self {
      base: ConjunctionSpans::new(sub_spans)?,
      // Both positions start at -1, including when the document ID is -1.
      match_start: -1,
      match_end: -1,
      match_width: -1,
      allowed_slop,
    })
  }

  fn two_phase_current_doc_matches(&mut self) -> Result<bool> {
    debug_assert!(
      self
        .base
        .get_sub_spans()
        .iter()
        .all(|span| span.spans.start_position() == -1)
    );
    self.base.one_exhausted_in_current_doc = false;
    while self.base.get_sub_spans()[0].spans.next_start_position()? != NO_MORE_POSITIONS
      && !self.base.one_exhausted_in_current_doc
    {
      if self.stretch_to_order()? && self.match_width <= self.allowed_slop {
        self.base.at_first_in_current_doc = true;
        return Ok(true);
      }
    }
    Ok(false)
  }

  /// Orders the child spans in the current document by advancing each child
  /// after the first as little as necessary. Returns `true` if they can be
  /// ordered without overlap and `false` if any child runs out of positions.
  fn stretch_to_order(&mut self) -> Result<bool> {
    let (first, rest) = self.base.get_sub_spans().split_at_mut(1);
    let mut previous = &first[0].spans;
    self.match_start = previous.start_position();
    debug_assert_ne!(
      previous.start_position(),
      NO_MORE_POSITIONS,
      "prevSpans no start position"
    );
    debug_assert_ne!(previous.end_position(), NO_MORE_POSITIONS);
    self.match_width = 0;
    for span in rest {
      let span = &mut span.spans;
      debug_assert_ne!(span.start_position(), NO_MORE_POSITIONS);
      debug_assert_ne!(span.end_position(), NO_MORE_POSITIONS);
      let previous_end = previous.end_position();
      if Self::advance_position(span, previous_end)? == NO_MORE_POSITIONS {
        self.base.one_exhausted_in_current_doc = true;
        return Ok(false);
      }
      let distance = span.start_position().wrapping_sub(previous_end);
      self.match_width = self.match_width.wrapping_add(distance);
      previous = span;
    }
    self.match_end = previous.end_position();
    Ok(true) // All child spans are ordered and non-overlapping.
  }

  fn advance_position(span: &mut SpanQuerySpans<P>, position: i32) -> Result<i32> {
    if let Some(gap) = span.as_gap_mut() {
      return Ok(gap.skip_to_position(position));
    }
    while span.start_position() < position {
      span.next_start_position()?;
    }
    Ok(span.start_position())
  }
}

impl_near_spans_base!(NearSpansOrdered);

impl<P: PostingsEnum> Spans for NearSpansOrdered<P> {
  fn next_start_position(&mut self) -> Result<i32> {
    if self.base.at_first_in_current_doc {
      self.base.at_first_in_current_doc = false;
      return Ok(self.match_start);
    }
    self.base.one_exhausted_in_current_doc = false;
    while self.base.get_sub_spans()[0].spans.next_start_position()? != NO_MORE_POSITIONS
      && !self.base.one_exhausted_in_current_doc
    {
      if self.stretch_to_order()? && self.match_width <= self.allowed_slop {
        return Ok(self.match_start);
      }
    }
    self.match_end = NO_MORE_POSITIONS;
    self.match_start = self.match_end;
    Ok(self.match_start)
  }

  fn start_position(&self) -> i32 {
    if self.base.at_first_in_current_doc {
      -1
    } else {
      self.match_start
    }
  }

  fn end_position(&self) -> i32 {
    if self.base.at_first_in_current_doc {
      -1
    } else {
      self.match_end
    }
  }

  fn width(&self) -> i32 {
    self.match_width
  }

  fn collect<V: SpanCollector>(&mut self, collector: &mut V) -> Result<()> {
    self.base.collect(collector)
  }

  fn positions_cost(&self) -> f32 {
    self.base.positions_cost()
  }

  fn has_two_phase_iterator(&self) -> bool {
    true
  }
}

impl<P: PostingsEnum> Display for NearSpansOrdered<P> {
  fn fmt(&self, f: &mut Formatter<'_>) -> FormatResult {
    write!(
      f,
      "NearSpansOrdered(doc={},start={},end={})",
      DocIdSetIterator::doc_id(self),
      self.start_position(),
      self.end_position()
    )
  }
}
