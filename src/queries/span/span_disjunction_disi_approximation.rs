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
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions,
};
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_disi_priority_queue::SpanDisiPriorityQueue;
use crate::queries::span::span_disi_wrapper::SpanDisiWrapper;
use crate::queries::span::spans::Spans;

/// A [`DocIdSetIterator`] that takes the disjunction of the approximations of
/// the provided span iterators.
///
/// This is an internal API.
pub(crate) struct SpanDisjunctionDISIApproximation<'a, S> {
  sub_iterators: &'a mut SpanDisiPriorityQueue,
  wrappers: &'a mut [SpanDisiWrapper<S>],
  cost: i64,
}

impl<'a, S> SpanDisjunctionDISIApproximation<'a, S> {
  /// Borrows the document queue and child spans. The owner sums the wrapper
  /// costs during construction and passes that sum to each borrowed view.
  pub(crate) fn new(
    sub_iterators: &'a mut SpanDisiPriorityQueue,
    wrappers: &'a mut [SpanDisiWrapper<S>],
    cost: i64,
  ) -> Self {
    debug_assert!(sub_iterators.size() > 0);
    Self {
      sub_iterators,
      wrappers,
      cost,
    }
  }
}

impl<S> DocIdSetIteratorExtensions for SpanDisjunctionDISIApproximation<'_, S> {}
impl<S> BitSetIteratorAccess for SpanDisjunctionDISIApproximation<'_, S> {}

impl<S: Spans> DocIdSetIterator for SpanDisjunctionDISIApproximation<'_, S> {
  fn cost(&self) -> Result<i64> {
    Ok(self.cost)
  }

  fn doc_id(&self) -> i32 {
    self.wrappers[self.sub_iterators.top()].doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    let mut top_index = self.sub_iterators.top();
    let doc = self.wrappers[top_index].doc;
    // Move every approximation that is still on the current document.
    loop {
      let top = &mut self.wrappers[top_index];
      top.doc = if top.has_two_phase {
        top.spans.approx_next_doc()?
      } else {
        top.spans.next_doc()?
      };
      top_index = self.sub_iterators.update_top(self.wrappers);
      let next_doc = self.wrappers[top_index].doc;
      if next_doc != doc {
        return Ok(next_doc);
      }
    }
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    let mut top_index = self.sub_iterators.top();
    // Advance the queue head until every approximation is at or beyond target.
    loop {
      let top = &mut self.wrappers[top_index];
      top.doc = if top.has_two_phase {
        top.spans.approx_advance(target)?
      } else {
        top.spans.advance(target)?
      };
      top_index = self.sub_iterators.update_top(self.wrappers);
      let next_doc = self.wrappers[top_index].doc;
      if next_doc >= target {
        return Ok(next_doc);
      }
    }
  }
}
