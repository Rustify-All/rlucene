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
use crate::queries::span::span_disi_wrapper::SpanDisiWrapper;

/// A priority queue of document iterators ordered by current document ID.
///
/// This specialization compares document IDs directly during heap rebalancing
/// to avoid a pluggable comparator. The heap stores indices into the vector of
/// span wrappers.
///
/// This is an internal API.
pub(crate) struct SpanDisiPriorityQueue {
  heap: Box<[usize]>,
  size: usize,
}

impl SpanDisiPriorityQueue {
  fn left_node(node: usize) -> usize {
    ((node + 1) << 1) - 1
  }

  fn right_node(left_node: usize) -> usize {
    left_node + 1
  }

  fn parent_node(node: usize) -> Option<usize> {
    // The root has no parent. Java represents this with -1.
    node.checked_sub(1).map(|node| node >> 1)
  }

  pub(crate) fn new(max_size: usize) -> Self {
    Self {
      heap: vec![0; max_size].into_boxed_slice(),
      size: 0,
    }
  }

  pub(crate) fn size(&self) -> usize {
    self.size
  }

  /// Returns the wrapper index at the top of a non-empty queue.
  pub(crate) fn top(&self) -> usize {
    debug_assert!(self.size > 0);
    self.heap[0]
  }

  /// Returns the head of the list of iterators on the current document.
  pub(crate) fn top_list<S>(&self, wrappers: &mut [SpanDisiWrapper<S>]) -> usize {
    let heap = &self.heap;
    let size = self.size;
    let mut list = self.top();
    wrappers[list].next = None;
    if size >= 3 {
      list = self.top_list_at(list, wrappers, 1);
      list = self.top_list_at(list, wrappers, 2);
    } else if size == 2 && wrappers[heap[1]].doc == wrappers[list].doc {
      list = Self::prepend(heap[1], list, wrappers);
    }
    list
  }

  // Prepend the iterator to the list.
  fn prepend<S>(entry: usize, list: usize, wrappers: &mut [SpanDisiWrapper<S>]) -> usize {
    wrappers[entry].next = Some(list);
    entry
  }

  // The recursive topList overload visits the subtree rooted at i.
  fn top_list_at<S>(
    &self,
    mut list: usize,
    wrappers: &mut [SpanDisiWrapper<S>],
    i: usize,
  ) -> usize {
    let entry = self.heap[i];
    // Skip the subtree if its root is already past the current document.
    if wrappers[entry].doc == wrappers[list].doc {
      list = Self::prepend(entry, list, wrappers);
      let left = Self::left_node(i);
      let right = left + 1;
      if right < self.size {
        list = self.top_list_at(list, wrappers, left);
        list = self.top_list_at(list, wrappers, right);
      } else if left < self.size && wrappers[self.heap[left]].doc == wrappers[list].doc {
        list = Self::prepend(self.heap[left], list, wrappers);
      }
    }
    list
  }

  pub(crate) fn add<S>(&mut self, entry: usize, wrappers: &[SpanDisiWrapper<S>]) -> usize {
    let size = self.size;
    self.heap[size] = entry;
    self.up_heap(size, wrappers);
    self.size = size + 1;
    self.heap[0]
  }

  pub(crate) fn update_top<S>(&mut self, wrappers: &[SpanDisiWrapper<S>]) -> usize {
    self.down_heap(self.size, wrappers);
    self.heap[0]
  }

  fn up_heap<S>(&mut self, mut i: usize, wrappers: &[SpanDisiWrapper<S>]) {
    let node = self.heap[i];
    let node_doc = wrappers[node].doc;
    while let Some(parent) = Self::parent_node(i)
      && node_doc < wrappers[self.heap[parent]].doc
    {
      self.heap[i] = self.heap[parent];
      i = parent;
    }
    self.heap[i] = node;
  }

  fn down_heap<S>(&mut self, size: usize, wrappers: &[SpanDisiWrapper<S>]) {
    let mut i = 0;
    let node = self.heap[0];
    let mut child = Self::left_node(i);
    if child < size {
      let mut right = Self::right_node(child);
      if right < size && wrappers[self.heap[right]].doc < wrappers[self.heap[child]].doc {
        child = right;
      }
      if wrappers[self.heap[child]].doc < wrappers[node].doc {
        loop {
          self.heap[i] = self.heap[child];
          i = child;
          child = Self::left_node(i);
          right = Self::right_node(child);
          if right < size && wrappers[self.heap[right]].doc < wrappers[self.heap[child]].doc {
            child = right;
          }
          if child >= size || wrappers[self.heap[child]].doc >= wrappers[node].doc {
            break;
          }
        }
        self.heap[i] = node;
      }
    }
  }

  pub(crate) fn iterator(&self) -> impl Iterator<Item = usize> + '_ {
    self.heap[..self.size].iter().copied()
  }
}
