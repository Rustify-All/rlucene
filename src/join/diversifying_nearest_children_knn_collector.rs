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
use crate::core::search::abstract_knn_collector::{AbstractKnnCollector, AbstractKnnCollectorBase};
use crate::core::search::knn_collector::KnnCollector;
use crate::core::search::score_doc::ScoreDoc;
use crate::core::search::top_docs::TopDocs;
use crate::core::search::total_hits::{Relation, TotalHits};
use crate::core::util::TryIntoInt;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::bit_set::BitSet;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::numeric_utils::NumericUtils;
use std::borrow::Borrow;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;

/// Collects the nearest child vectors, returning at most one child per parent
/// identified by the supplied parent filter.
pub struct DiversifyingNearestChildrenKnnCollector<B, P = B> {
  base: AbstractKnnCollectorBase,
  parent_bit_set: P,
  _bits: PhantomData<fn() -> B>,
  heap: NodeIdCachingHeap,
}

impl<B: BitSet> DiversifyingNearestChildrenKnnCollector<B> {
  /// Creates a collector for the nearest child documents in a leaf.
  ///
  /// * `k` - the number of joined parent documents to collect
  /// * `visit_limit` - how many child vectors can be visited
  /// * `parent_bit_set` - the leaf's parent bit set
  pub fn new(k: usize, visit_limit: usize, parent_bit_set: B) -> Result<Self> {
    Self::with_parent_bit_set(k, visit_limit, parent_bit_set)
  }
}

impl<B: BitSet, P: Borrow<B>> DiversifyingNearestChildrenKnnCollector<B, P> {
  // The manager can borrow the concrete bit set for the duration of a leaf search.
  pub(super) fn with_parent_bit_set(
    k: usize,
    visit_limit: usize,
    parent_bit_set: P,
  ) -> Result<Self> {
    Ok(Self {
      base: AbstractKnnCollectorBase::new(k, visit_limit),
      parent_bit_set,
      _bits: PhantomData,
      heap: NodeIdCachingHeap::new(k)?,
    })
  }
}

impl<B: BitSet, P: Borrow<B>> KnnCollector for DiversifyingNearestChildrenKnnCollector<B, P> {
  fn early_terminated(&self) -> bool {
    AbstractKnnCollector::early_terminated(self)
  }

  fn inc_visited_count(&mut self, count: usize) {
    AbstractKnnCollector::inc_visited_count(self, count)
  }

  fn visited_count(&self) -> usize {
    AbstractKnnCollector::visited_count(self)
  }

  fn visit_limit(&self) -> usize {
    AbstractKnnCollector::visit_limit(self)
  }

  fn k(&self) -> usize {
    AbstractKnnCollector::k(self)
  }

  /// Adds a node and score if the heap is not full. When full, replaces the
  /// top element if the new node is more competitive.
  ///
  /// If the parent is already present, only a higher score replaces its child.
  fn collect(&mut self, doc_id: usize, node_score: f32) -> Result<bool> {
    let parent_bit_set: &B = self.parent_bit_set.borrow();
    debug_assert!(!parent_bit_set.get(doc_id)?);
    let parent_node = parent_bit_set.next_set_bit(doc_id);
    self
      .heap
      .insert_with_overflow(doc_id, parent_node, node_score)
  }

  fn min_competitive_similarity(&self) -> Result<f32> {
    if self.heap.size >= AbstractKnnCollector::k(self) {
      Ok(self.heap.top_score())
    } else {
      Ok(f32::NEG_INFINITY)
    }
  }

  fn top_docs(&mut self) -> Result<TopDocs<ScoreDoc>> {
    debug_assert!(
      self.heap.size() <= AbstractKnnCollector::k(self),
      "Tried to collect more results than the maximum number allowed"
    );
    while self.heap.size() > AbstractKnnCollector::k(self) {
      self.heap.pop_to_drain()?;
    }
    // The least competitive child comes out first. Fill the results from the end.
    let mut score_docs = vec![ScoreDoc::default(); self.heap.size()];
    for i in 1..=score_docs.len() {
      let index = score_docs.len() - i;
      score_docs[index] = ScoreDoc::new(self.heap.top_node().try_convert()?, self.heap.top_score());
      self.heap.pop_to_drain()?;
    }

    // Total hits counts visited vectors. Early termination makes this a lower bound.
    let relation = if AbstractKnnCollector::early_terminated(self) {
      Relation::GreaterThanOrEqualTo
    } else {
      Relation::EqualTo
    };
    Ok(TopDocs::new(
      TotalHits::new(AbstractKnnCollector::visited_count(self), relation),
      score_docs,
    ))
  }
}

impl<B: BitSet, P: Borrow<B>> AbstractKnnCollector
  for DiversifyingNearestChildrenKnnCollector<B, P>
{
  fn num_collected(&self) -> usize {
    self.heap.size()
  }

  fn base(&self) -> &AbstractKnnCollectorBase {
    &self.base
  }

  fn base_mut(&mut self) -> &mut AbstractKnnCollectorBase {
    &mut self.base
  }
}

impl<B: BitSet, P: Borrow<B>> fmt::Display for DiversifyingNearestChildrenKnnCollector<B, P> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "ToParentJoinKnnCollector[k={}, size={}]",
      AbstractKnnCollector::k(self),
      self.heap.size()
    )
  }
}

/// Min-heap of parent, child and score triples. The index maps each parent
/// to its only entry so a better child can replace the current one in place.
struct NodeIdCachingHeap {
  max_size: usize,
  heap_nodes: Vec<ParentChildScore>,
  size: usize,
  // Track parent node ID -> heap position to update scores efficiently.
  node_id_heap_index: HashMap<usize, usize>,
  closed: bool,
}

impl NodeIdCachingHeap {
  fn new(max_size: usize) -> Result<Self> {
    if !(1..ArrayUtil::MAX_ARRAY_LENGTH).contains(&max_size) {
      // Reject invalid capacities before allocating the heap and its index.
      return Err(LuceneError::illegal_argument(format!(
        "maxSize must be > 0 and < {}; got: {max_size}",
        ArrayUtil::MAX_ARRAY_LENGTH - 1
      )));
    }
    // Add one because the heap is 1-based. Slot 0 is unused.
    let heap_size = max_size + 1;
    Ok(Self {
      max_size,
      node_id_heap_index: HashMap::with_capacity(max_size),
      heap_nodes: vec![ParentChildScore::default(); heap_size],
      size: 0,
      closed: false,
    })
  }

  fn top_node(&self) -> usize {
    self.heap_nodes[1].child
  }

  fn top_score(&self) -> f32 {
    self.heap_nodes[1].score
  }

  fn push_in(&mut self, node_id: usize, parent_id: usize, score: f32) -> Result<()> {
    self.size += 1;
    if self.size == self.heap_nodes.len() {
      ArrayUtil::grow_with(
        &mut self.heap_nodes,
        (self.size * 3).div_ceil(2),
        ParentChildScore::default,
      )?;
    }
    self.heap_nodes[self.size] = ParentChildScore::new(node_id, parent_id, score);
    self.up_heap(self.size);
    Ok(())
  }

  fn update_element(&mut self, heap_index: usize, node_id: usize, parent_id: usize, score: f32) {
    let old_value = self.heap_nodes[heap_index];
    debug_assert!(
      old_value.parent == parent_id,
      "attempted to update heap element value but with a different node id"
    );
    let old_score = self.heap_nodes[heap_index].score;
    self.heap_nodes[heap_index] = ParentChildScore::new(node_id, parent_id, score);
    // In a min-heap a smaller value needs to bubble up.
    if score < old_score {
      self.up_heap(heap_index);
    } else {
      self.down_heap(heap_index);
    }
  }

  /// Adds a value in O(log(size)) time. If the number of values would exceed
  /// the maximum size, the least competitive value is discarded.
  ///
  /// Returns whether the value was added or updated.
  fn insert_with_overflow(&mut self, node: usize, parent_node: usize, score: f32) -> Result<bool> {
    if self.closed {
      return Err(LuceneError::illegal_state(""));
    }
    // For the same parent, keep the first child seen at the highest score.
    if let Some(&previous_node_index) = self.node_id_heap_index.get(&parent_node) {
      if self.heap_nodes[previous_node_index].score < score {
        self.update_element(previous_node_index, node, parent_node, score);
        return Ok(true);
      }
      return Ok(false);
    }
    // For different parents, a lower child ID breaks a tie at the cutoff.
    if self.size >= self.max_size {
      if score < self.heap_nodes[1].score
        || (score == self.heap_nodes[1].score && node > self.heap_nodes[1].child)
      {
        return Ok(false);
      }
      self.update_top(node, parent_node, score);
      return Ok(true);
    }
    self.push_in(node, parent_node, score)?;
    Ok(true)
  }

  fn pop_to_drain(&mut self) -> Result<()> {
    // Draining disables further inserts, so heap moves can skip index updates.
    self.closed = true;
    if self.size > 0 {
      self.heap_nodes[1] = self.heap_nodes[self.size]; // move last to first
      self.size -= 1;
      self.down_heap_without_cache_update(1); // adjust heap
      Ok(())
    } else {
      Err(LuceneError::illegal_state("The heap is empty"))
    }
  }

  fn update_top(&mut self, node_id: usize, parent_id: usize, score: f32) {
    self.node_id_heap_index.remove(&self.heap_nodes[1].parent);
    self.heap_nodes[1] = ParentChildScore::new(node_id, parent_id, score);
    self.down_heap(1);
  }

  /// Returns the number of elements currently stored in the priority queue.
  fn size(&self) -> usize {
    self.size
  }

  fn up_heap(&mut self, orig_pos: usize) {
    let mut i = orig_pos;
    let bottom_node = self.heap_nodes[i];
    let mut j = i >> 1;
    while j > 0 && bottom_node.compare_to(&self.heap_nodes[j]).is_lt() {
      self.heap_nodes[i] = self.heap_nodes[j];
      self.node_id_heap_index.insert(self.heap_nodes[i].parent, i);
      i = j;
      j >>= 1;
    }
    self.node_id_heap_index.insert(bottom_node.parent, i);
    self.heap_nodes[i] = bottom_node;
  }

  fn down_heap(&mut self, mut i: usize) -> usize {
    let node = self.heap_nodes[i];
    let mut j = i << 1; // find smaller child
    let mut k = j + 1;
    if k <= self.size && self.heap_nodes[k].compare_to(&self.heap_nodes[j]).is_lt() {
      j = k;
    }
    while j <= self.size && self.heap_nodes[j].compare_to(&node).is_lt() {
      self.heap_nodes[i] = self.heap_nodes[j];
      self.node_id_heap_index.insert(self.heap_nodes[i].parent, i);
      i = j;
      j = i << 1;
      k = j + 1;
      if k <= self.size && self.heap_nodes[k].compare_to(&self.heap_nodes[j]).is_lt() {
        j = k;
      }
    }
    self.node_id_heap_index.insert(node.parent, i);
    self.heap_nodes[i] = node; // install saved value
    i
  }

  fn down_heap_without_cache_update(&mut self, mut i: usize) -> usize {
    let node = self.heap_nodes[i];
    let mut j = i << 1; // find smaller child
    let mut k = j + 1;
    if k <= self.size && self.heap_nodes[k].compare_to(&self.heap_nodes[j]).is_lt() {
      j = k;
    }
    while j <= self.size && self.heap_nodes[j].compare_to(&node).is_lt() {
      self.heap_nodes[i] = self.heap_nodes[j];
      i = j;
      j = i << 1;
      k = j + 1;
      if k <= self.size && self.heap_nodes[k].compare_to(&self.heap_nodes[j]).is_lt() {
        j = k;
      }
    }
    self.heap_nodes[i] = node; // install saved value
    i
  }
}

/// Keeps track of the child node, parent node and stored score.
#[derive(Clone, Copy, Default)]
struct ParentChildScore {
  child: usize,
  parent: usize,
  score: f32,
}

impl ParentChildScore {
  fn new(child: usize, parent: usize, score: f32) -> Self {
    Self {
      child,
      parent,
      score,
    }
  }

  fn compare_to(&self, other: &Self) -> Ordering {
    let fc = NumericUtils::float_to_sortable_int(self.score)
      .cmp(&NumericUtils::float_to_sortable_int(other.score));
    if fc.is_eq() {
      // Lower IDs win ties.
      return other.child.cmp(&self.child);
    }
    fc
  }
}
