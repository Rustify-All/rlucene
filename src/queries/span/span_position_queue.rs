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
use crate::core::util::error::lucene_error::Result;
use crate::core::util::priority_queue::{Compare, PriorityQueue};
use crate::queries::span::spans::Spans;

/// A priority queue of spans ordered by start position, with end position
/// breaking ties. Start with an empty queue and add the matching spans
/// only when the first position is requested for a document.
pub(super) type SpanPositionQueue = PriorityQueue<SpanPosition, SpanPositionComparator>;

/// The child span remains in its wrapper. The queue stores its index and
/// position keys for comparison.
pub(super) struct SpanPosition {
  pub(super) index: usize,
  start: i32,
  end: i32,
}

impl SpanPosition {
  pub(super) fn new<S: Spans>(index: usize, spans: &S) -> Self {
    Self {
      index,
      start: spans.start_position(),
      end: spans.end_position(),
    }
  }
}

pub(super) struct SpanPositionComparator;

impl Compare<SpanPosition> for SpanPositionComparator {
  fn less_than(&self, a: &SpanPosition, b: &SpanPosition) -> Result<bool> {
    let start1 = a.start;
    let start2 = b.start;
    Ok(if start1 < start2 {
      true
    } else if start1 == start2 {
      a.end < b.end
    } else {
      false
    })
  }
}
