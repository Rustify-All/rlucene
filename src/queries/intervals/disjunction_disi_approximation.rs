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
use super::IntervalIteratorEnum;
use super::disi_priority_queue::DisiPriorityQueue;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// An internal disjunction over the child iterators' document approximations.
/// The parent [`DocIdSetIterator`] delegates document traversal here and owns
/// the child cursors it shares with the position queue.
pub(super) struct DisjunctionDISIApproximation {
  pub(super) sub_iterators: DisiPriorityQueue,
  cost: i64,
}

impl DisjunctionDISIApproximation {
  pub(super) fn new(sub_iterators: DisiPriorityQueue) -> Self {
    let mut cost = 0i64;
    for sub in sub_iterators.iter() {
      cost = cost.wrapping_add(sub.cost);
    }
    Self {
      sub_iterators,
      cost,
    }
  }

  pub(super) fn cost(&self) -> i64 {
    self.cost
  }

  pub(super) fn doc_id(&self) -> i32 {
    self.sub_iterators.top().map_or(-1, |top| top.doc)
  }

  pub(super) fn next_doc<P: PostingsEnum>(
    &mut self,
    subs: &mut [IntervalIteratorEnum<P>],
  ) -> Result<i32> {
    let mut top = self
      .sub_iterators
      .top()
      .ok_or_else(|| LuceneError::illegal_state("Empty document queue"))?;
    let doc = top.doc;
    loop {
      top.doc = subs[top.ord].next_doc()?;
      top = self.sub_iterators.update_top_with(top);
      if top.doc != doc {
        return Ok(top.doc);
      }
    }
  }

  pub(super) fn advance<P: PostingsEnum>(
    &mut self,
    subs: &mut [IntervalIteratorEnum<P>],
    target: i32,
  ) -> Result<i32> {
    let mut top = self
      .sub_iterators
      .top()
      .ok_or_else(|| LuceneError::illegal_state("Empty document queue"))?;
    loop {
      top.doc = subs[top.ord].advance(target)?;
      top = self.sub_iterators.update_top_with(top);
      if top.doc >= target {
        return Ok(top.doc);
      }
    }
  }
}
