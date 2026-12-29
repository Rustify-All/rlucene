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
use crate::core::util::priority_queue::{Compare, PriorityQueue};
use crate::queries::span::conjunction_spans::{
  ConjunctionSpans, SpanApproximation, impl_near_spans_base,
};
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::span_query::SpanQuerySpans;
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use std::fmt::{Display, Formatter, Result as FormatResult};

/// The unordered counterpart of `NearSpansOrdered`. Child spans may overlap
/// or appear in any order.
///
/// This is an internal iterator for specialized use. Most callers should
/// construct an unordered `SpanNearQuery`.
pub(super) struct NearSpansUnordered<P: PostingsEnum> {
  base: ConjunctionSpans<P>,
  allowed_slop: i32,
  span_window: SpanTotalLengthEndPositionWindow,
}

impl<P: PostingsEnum> NearSpansUnordered<P> {
  pub(super) fn new(allowed_slop: i32, sub_spans: Vec<SpanQuerySpans<P>>) -> Result<Self> {
    let size = sub_spans.len();
    Ok(Self {
      base: ConjunctionSpans::new(sub_spans)?,
      allowed_slop,
      span_window: SpanTotalLengthEndPositionWindow::new(size)?,
    })
  }
}

/// Maintain the total child span length and the maximum end position.
struct SpanTotalLengthEndPositionWindow {
  queue: PriorityQueue<WindowSpan, WindowSpanComparator>,
  total_span_length: i32,
  max_end_position: i32,
}

impl SpanTotalLengthEndPositionWindow {
  fn new(size: usize) -> Result<Self> {
    Ok(Self {
      queue: PriorityQueue::new(size, WindowSpanComparator)?,
      total_span_length: 0,
      max_end_position: 0,
    })
  }

  fn start_document<P: PostingsEnum>(
    &mut self,
    sub_spans: &mut [SpanApproximation<P>],
  ) -> Result<()> {
    self.queue.clear();
    self.total_span_length = 0;
    self.max_end_position = -1;
    for (index, sub_span) in sub_spans.iter_mut().enumerate() {
      let spans = &mut sub_span.spans;
      debug_assert_eq!(spans.start_position(), -1);
      spans.next_start_position()?;
      let entry = WindowSpan::new(index, spans);
      debug_assert_ne!(entry.start, NO_MORE_POSITIONS);
      let end = entry.end;
      let span_length = end.wrapping_sub(entry.start);
      self.queue.add(entry)?;
      if end > self.max_end_position {
        self.max_end_position = end;
      }
      debug_assert!(span_length >= 0);
      self.total_span_length = self.total_span_length.wrapping_add(span_length);
    }
    Ok(())
  }

  fn next_position<P: PostingsEnum>(
    &mut self,
    sub_spans: &mut [SpanApproximation<P>],
  ) -> Result<bool> {
    let index = self.top().index;
    let spans = &mut sub_spans[index].spans;
    debug_assert_ne!(spans.start_position(), NO_MORE_POSITIONS);
    let span_length = spans.end_position().wrapping_sub(spans.start_position());
    let next_start_pos = spans.next_start_position()?;
    if next_start_pos == NO_MORE_POSITIONS {
      return Ok(false);
    }
    self.total_span_length = self.total_span_length.wrapping_sub(span_length);
    let entry = WindowSpan::new(index, spans);
    let span_length = entry.end.wrapping_sub(entry.start);
    self.total_span_length = self.total_span_length.wrapping_add(span_length);
    if entry.end > self.max_end_position {
      self.max_end_position = entry.end;
    }
    self.queue.update_top_with_new_top(entry)?;
    Ok(true)
  }

  fn at_match(&self, allowed_slop: i32) -> bool {
    self
      .max_end_position
      .wrapping_sub(self.top().start)
      .wrapping_sub(self.total_span_length)
      <= allowed_slop
  }

  fn top(&self) -> &WindowSpan {
    expect_invariant!(
      self.queue.top(),
      "start_document fills the window before matching or reading a position"
    )
  }
}

// The conjunction owns each child cursor. The window stores child indices and
// snapshots of the positions and refreshes the top snapshot after advancing.
struct WindowSpan {
  index: usize,
  start: i32,
  end: i32,
  #[cfg(debug_assertions)]
  doc: i32,
}

impl WindowSpan {
  fn new<P: PostingsEnum>(index: usize, spans: &SpanQuerySpans<P>) -> Self {
    Self {
      index,
      start: spans.start_position(),
      end: spans.end_position(),
      #[cfg(debug_assertions)]
      doc: spans.doc_id(),
    }
  }
}

struct WindowSpanComparator;

impl Compare<WindowSpan> for WindowSpanComparator {
  fn less_than(&self, first: &WindowSpan, second: &WindowSpan) -> Result<bool> {
    Ok(positions_ordered(first, second))
  }
}

/// Checks whether two spans in the same document are ordered with possible
/// overlap. Returns `true` if `first` starts earlier than `second`, or if
/// both start together and `first` ends earlier.
fn positions_ordered(first: &WindowSpan, second: &WindowSpan) -> bool {
  #[cfg(debug_assertions)]
  debug_assert_eq!(
    first.doc, second.doc,
    "doc1 {} != doc2 {}",
    first.doc, second.doc
  );
  let start1 = first.start;
  let start2 = second.start;
  if start1 == start2 {
    first.end < second.end
  } else {
    start1 < start2
  }
}

impl<P: PostingsEnum> NearSpansUnordered<P> {
  fn two_phase_current_doc_matches(&mut self) -> Result<bool> {
    // The conjunction is on a document with all child spans.
    let sub_spans = self.base.get_sub_spans();
    self.span_window.start_document(sub_spans)?;
    loop {
      if self.span_window.at_match(self.allowed_slop) {
        self.base.at_first_in_current_doc = true;
        self.base.one_exhausted_in_current_doc = false;
        return Ok(true);
      }
      if !self.span_window.next_position(sub_spans)? {
        return Ok(false);
      }
    }
  }
}

impl_near_spans_base!(NearSpansUnordered);

impl<P: PostingsEnum> Spans for NearSpansUnordered<P> {
  fn next_start_position(&mut self) -> Result<i32> {
    let span_window = &mut self.span_window;
    if self.base.at_first_in_current_doc {
      self.base.at_first_in_current_doc = false;
      return Ok(span_window.top().start);
    }
    let sub_spans = self.base.get_sub_spans();
    #[cfg(debug_assertions)]
    {
      let spans = &sub_spans[span_window.top().index].spans;
      debug_assert_ne!(spans.start_position(), -1);
      debug_assert_ne!(spans.start_position(), NO_MORE_POSITIONS);
    }
    loop {
      if !span_window.next_position(sub_spans)? {
        self.base.one_exhausted_in_current_doc = true;
        return Ok(NO_MORE_POSITIONS);
      }
      if span_window.at_match(self.allowed_slop) {
        return Ok(span_window.top().start);
      }
    }
  }

  fn start_position(&self) -> i32 {
    debug_assert!(self.span_window.queue.top().is_some());
    if self.base.at_first_in_current_doc {
      -1
    } else if self.base.one_exhausted_in_current_doc {
      NO_MORE_POSITIONS
    } else {
      self.span_window.top().start
    }
  }

  fn end_position(&self) -> i32 {
    if self.base.at_first_in_current_doc {
      -1
    } else if self.base.one_exhausted_in_current_doc {
      NO_MORE_POSITIONS
    } else {
      self.span_window.max_end_position
    }
  }

  fn width(&self) -> i32 {
    self
      .span_window
      .max_end_position
      .wrapping_sub(self.span_window.top().start)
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

impl<P: PostingsEnum> Display for NearSpansUnordered<P> {
  fn fmt(&self, f: &mut Formatter<'_>) -> FormatResult {
    write!(
      f,
      "NearSpansUnordered(doc={},start={},end={})",
      self.doc_id(),
      self.start_position(),
      self.end_position()
    )
  }
}
