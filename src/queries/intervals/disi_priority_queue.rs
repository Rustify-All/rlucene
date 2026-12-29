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
use super::{IntervalIterator, IntervalIteratorEnum};
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::util::error::lucene_error::Result;

#[derive(Clone, Copy)]
pub(super) struct DisiWrapper {
  // Index of the iterator shared by the document and position queues.
  // The interval iterator itself serves as its document approximation.
  pub(super) ord: usize,
  pub(super) cost: i64,
  // Current document ID used for heap comparisons.
  pub(super) doc: i32,
  // Heap slot of the next entry in the list built by top_list.
  next: Option<usize>,
}

impl DisiWrapper {
  pub(super) fn new<P: PostingsEnum>(
    ord: usize,
    iterator: &IntervalIteratorEnum<P>,
  ) -> Result<Self> {
    let cost = iterator.cost()?;
    // Read the two-phase match cost (zero otherwise) during construction.
    // The interval queues have no further use for this value.
    let _ = iterator.match_cost();
    Ok(Self {
      ord,
      cost,
      doc: -1,
      next: None,
    })
  }
}

/// An internal priority queue that orders [`DocIdSetIterator`] entries
/// by their current document ID.
///
/// A pluggable comparison function in a general-purpose priority queue
/// makes heap rebalancing expensive. This queue compares document IDs directly.
pub(super) struct DisiPriorityQueue {
  heap: Vec<DisiWrapper>,
}

impl DisiPriorityQueue {
  fn left_node(node: usize) -> usize {
    ((node + 1) << 1) - 1
  }

  fn right_node(left_node: usize) -> usize {
    left_node + 1
  }

  fn parent_node(node: usize) -> Option<usize> {
    node.checked_sub(1).map(|node| node >> 1)
  }

  pub(super) fn new(max_size: usize) -> Self {
    Self {
      heap: Vec::with_capacity(max_size),
    }
  }

  fn size(&self) -> usize {
    self.heap.len()
  }

  pub(super) fn top(&self) -> Option<DisiWrapper> {
    self.heap.first().copied()
  }

  /// Returns the indices of iterators on the current document in the order
  /// obtained by prepending matching descendants to the root entry.
  pub(super) fn top_list(&mut self) -> impl Iterator<Item = usize> + '_ {
    let size = self.size();
    let doc = self.heap[0].doc;
    let mut list = 0;
    self.heap[list].next = None;
    if size >= 3 {
      list = self.prepend_matching_subtree(list, doc, size, 1);
      list = self.prepend_matching_subtree(list, doc, size, 2);
    } else if size == 2 && self.heap[1].doc == doc {
      list = self.prepend(1, list);
    }

    let heap = &self.heap;
    std::iter::successors(Some(list), move |&slot| heap[slot].next).map(move |slot| heap[slot].ord)
  }

  // Prepend the iterator at `slot` to the list headed by `list`.
  fn prepend(&mut self, slot: usize, list: usize) -> usize {
    self.heap[slot].next = Some(list);
    slot
  }

  fn prepend_matching_subtree(
    &mut self,
    mut list: usize,
    doc: i32,
    size: usize,
    i: usize,
  ) -> usize {
    if self.heap[i].doc == doc {
      list = self.prepend(i, list);
      let left = Self::left_node(i);
      let right = Self::right_node(left);
      if right < size {
        list = self.prepend_matching_subtree(list, doc, size, left);
        list = self.prepend_matching_subtree(list, doc, size, right);
      } else if left < size && self.heap[left].doc == doc {
        list = self.prepend(left, list);
      }
    }
    list
  }

  pub(super) fn add(&mut self, entry: DisiWrapper) -> DisiWrapper {
    let size = self.size();
    self.heap.push(entry);
    self.up_heap(size);
    self.heap[0]
  }

  #[expect(
    dead_code,
    reason = "Lucene defines pop but the interval disjunctions only update the top"
  )]
  pub(super) fn pop(&mut self) -> DisiWrapper {
    let result = self.heap.swap_remove(0);
    if !self.heap.is_empty() {
      self.down_heap();
    }
    result
  }

  fn update_top(&mut self) -> DisiWrapper {
    self.down_heap();
    self.heap[0]
  }

  pub(super) fn update_top_with(&mut self, top_replacement: DisiWrapper) -> DisiWrapper {
    self.heap[0] = top_replacement;
    self.update_top()
  }

  fn up_heap(&mut self, mut i: usize) {
    let node = self.heap[i];
    while let Some(parent) = Self::parent_node(i) {
      if node.doc >= self.heap[parent].doc {
        break;
      }
      self.heap[i] = self.heap[parent];
      i = parent;
    }
    self.heap[i] = node;
  }

  fn down_heap(&mut self) {
    let size = self.size();
    let node = self.heap[0];
    let mut i = 0;
    let mut j = Self::left_node(i);
    while j < size {
      let right = Self::right_node(j);
      if right < size && self.heap[right].doc < self.heap[j].doc {
        j = right;
      }
      if self.heap[j].doc >= node.doc {
        break;
      }
      self.heap[i] = self.heap[j];
      i = j;
      j = Self::left_node(i);
    }
    self.heap[i] = node;
  }

  pub(super) fn iter(&self) -> impl Iterator<Item = &DisiWrapper> {
    self.heap.iter()
  }
}
