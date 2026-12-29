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
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
/// A min heap that stores `i64` values.
/// This is a primitive priority queue that maintains a partial ordering of
/// elements such that the smallest element can always be found in constant
/// time.
///
/// `push()` and `pop()` require O(log(n)) time complexity.
/// This heap supports both unbounded growth (via `push()`) and bounded-size
/// insertion (via `insert_with_overflow()`).
///
/// The heap is 1-based internally: index 0 is unused.
pub struct LongHeap {
  max_size: usize,
  heap: Vec<i64>,
  size: usize,
}

impl LongHeap {
  /// Create an empty priority queue of the configured initial size.
  ///
  /// # Arguments
  ///
  /// * `max_size` - The maximum size of the heap. Must be > 0 and <
  ///   ArrayUtil::MAX_ARRAY_LENGTH.
  ///
  /// # Errors
  ///
  /// Returns `Err` if `max_size` is invalid to prevent confusing
  /// out-of-memory errors.
  pub fn new(max_size: usize) -> Result<Self> {
    // Reject invalid capacities before allocating the extra slot for one-based indexing.
    if !(1..ArrayUtil::MAX_ARRAY_LENGTH).contains(&max_size) {
      return Err(LuceneError::illegal_argument(format!(
        "max_size must be > 0 and < {}; got: {max_size}",
        ArrayUtil::MAX_ARRAY_LENGTH
      )));
    }
    // We add +1 because index 0 is unused.
    let heap_size = max_size + 1;
    let heap = vec![0i64; heap_size];

    Ok(Self {
      max_size,
      heap,
      size: 0,
    })
  }
  /// Adds a value in O(log(n)) time. Grows unbounded as needed to accommodate
  /// new values. Returns the new top element.
  pub fn push(&mut self, element: i64) -> Result<i64> {
    self.size += 1;
    if self.size == self.heap.len() {
      let new_capacity = (self.size * 3).div_ceil(2);
      debug_assert!(new_capacity <= i32::MAX as usize);
      ArrayUtil::grow_with(&mut self.heap, new_capacity, || 0)?;
    }
    self.heap[self.size] = element;
    self.up_heap(self.size)?;
    Ok(self.heap[1])
  }
  /// Adds a value in O(log(n)) time. If the number of values would exceed
  /// `max_size`, the least value is discarded.
  ///
  /// Returns whether the value was added.
  pub fn insert_with_overflow(&mut self, value: i64) -> Result<bool> {
    if self.size >= self.max_size {
      if value < self.heap[1] {
        return Ok(false);
      }
      self.update_top(value);
      return Ok(true);
    }
    self.push(value)?;
    Ok(true)
  }
  /// Returns the least element of the heap in constant time.
  /// The caller must ensure the heap is not empty.
  pub fn top(&self) -> i64 {
    self.heap[1]
  }

  /// Removes and returns the least element of the heap in O(log(n)) time.
  ///
  /// # Errors
  ///
  /// Returns error if the heap is empty.
  pub fn pop(&mut self) -> Result<i64> {
    if self.size > 0 {
      // Save the minimum before replacing it with the last element and restoring heap
      // order.
      let result = self.heap[1];
      self.heap[1] = self.heap[self.size];
      self.size -= 1;
      self.down_heap(1);
      Ok(result)
    } else {
      Err(LuceneError::illegal_state("The heap is empty"))
    }
  }
  /// Replaces the top of the heap with `new_top`.
  /// This is faster than calling `pop()` followed by `push()`.
  /// Does not add an element if the heap is empty.
  pub fn update_top(&mut self, value: i64) -> i64 {
    self.heap[1] = value;
    self.down_heap(1);
    self.heap[1]
  }

  /// Returns the number of elements currently stored in the heap.
  pub fn size(&self) -> usize {
    self.size
  }

  /// Removes all entries from the heap.
  pub fn clear(&mut self) {
    self.size = 0;
  }
  fn up_heap(&mut self, i: usize) -> Result<()> {
    let (mut slot, mut parents) = self
      .heap
      .get_mut(..=i)
      .and_then(|heap| heap.split_last_mut())
      .ok_or_else(|| LuceneError::illegal_state("Heap slot is out of bounds"))?;
    let value = *slot; // save bottom value
    while parents.len() > 1 {
      let parent_index = parents.len() >> 1;
      let (head, tail) = parents.split_at_mut(parent_index);
      let parent = &mut tail[0];
      if value >= *parent {
        break;
      }
      *slot = *parent; // shift parent down
      slot = parent;
      parents = head;
    }
    // Place the saved value in the gap left by the last parent moved down.
    *slot = value;
    Ok(())
  }

  fn down_heap(&mut self, mut i: usize) {
    // Keep the original value aside while moving the smaller child up at each level.
    let value = self.heap[i];
    while i <= self.size / 2 {
      let left = i << 1;
      let right = left + 1;
      let child = if right <= self.size && self.heap[right] < self.heap[left] {
        right
      } else {
        left
      };
      if value <= self.heap[child] {
        break;
      }
      self.heap[i] = self.heap[child];
      i = child;
    }

    // The saved value now fits between its parent and both children.
    self.heap[i] = value;
  }
  /// Pushes all elements from another heap into this heap.
  pub fn push_all(&mut self, other: &LongHeap) -> Result<()> {
    for &value in &other.heap[1..=other.size] {
      self.push(value)?;
    }
    Ok(())
  }

  /// Returns the element at the ith location in the heap array.
  /// Valid indices are in [1, size].
  pub fn get(&self, i: usize) -> i64 {
    self.heap[i]
  }

  /// Returns the internal heap array.
  #[cfg(test)]
  pub fn get_heap_array(&self) -> &[i64] {
    &self.heap
  }
}
