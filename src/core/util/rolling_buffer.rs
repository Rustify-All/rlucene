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
/// Reinitializes a position when its slot is returned to a rolling buffer.
pub trait Resettable: Default {
  /// Clear the value so the next position can reuse the slot.
  fn reset(&mut self);
}

/// Stores an expanding range of absolute positions in a circular buffer. Accessing a future
/// position creates the intervening slots. [`Self::free_before`] retires a prefix and makes its
/// storage available for later positions.
pub struct RollingBuffer<T> {
  buffer: Vec<T>,
  // Physical slot to allocate next. The end of the vector wraps to zero.
  next_write: usize,
  // Absolute position of the next slot to allocate.
  next_pos: i32,
  // Number of live positions, including any skipped over by a forward lookup.
  count: usize,
}

impl<T: Resettable> Default for RollingBuffer<T> {
  fn default() -> Self {
    Self::new()
  }
}
impl<T: Resettable> RollingBuffer<T> {
  /// Starts with an empty range and eight reusable slots.
  pub fn new() -> Self {
    Self {
      buffer: std::iter::repeat_with(T::default).take(8).collect(),
      next_write: 0,
      next_pos: 0,
      count: 0,
    }
  }
  /// Resets all live entries and restarts numbering at zero without shrinking the allocation.
  pub fn reset(&mut self) {
    while self.count > 0 {
      if self.next_write == 0 {
        self.next_write = self.buffer.len();
      }
      self.next_write -= 1;
      self.buffer[self.next_write].reset();
      self.count -= 1;
    }
    self.next_write = 0;
    self.next_pos = 0;
  }
  fn in_bounds(&self, pos: i32) -> bool {
    pos < self.next_pos && pos >= self.next_pos - self.count as i32
  }
  // Count backwards from the next write slot, wrapping if the position is in the tail of the
  // vector.
  fn get_index(&self, pos: i32) -> usize {
    let distance = (self.next_pos - pos) as usize;
    if self.next_write < distance {
      self.buffer.len() + self.next_write - distance
    } else {
      self.next_write - distance
    }
  }
  /// Returns the slot for `pos`, extending the live range through that position if needed.
  /// Negative positions, freed positions and `i32::MAX` are invalid.
  pub fn get(&mut self, pos: i32) -> Result<&mut T> {
    if pos == i32::MAX {
      return Err(LuceneError::illegal_argument("position too large"));
    }
    while pos >= self.next_pos {
      if self.count == self.buffer.len() {
        let size = ArrayUtil::oversize(self.count + 1, size_of::<usize>())?;
        // Move the oldest slot to the beginning before appending new slots.
        self.buffer.rotate_left(self.next_write);
        self.next_write = self.buffer.len();
        self.buffer.resize_with(size, T::default);
      }
      if self.next_write == self.buffer.len() {
        self.next_write = 0;
      }
      self.next_write += 1;
      self.next_pos += 1;
      self.count += 1;
    }
    if !self.in_bounds(pos) {
      return Err(LuceneError::illegal_argument(format!(
        "pos={pos} nextPos={} count={}",
        self.next_pos, self.count
      )));
    }
    let index = self.get_index(pos);
    Ok(&mut self.buffer[index])
  }
  /// Highest position requested since the last reset, or -1 if none has been requested. Freeing
  /// entries does not rewind this position.
  pub fn get_max_pos(&self) -> i32 {
    self.next_pos - 1
  }
  /// Number of live positions. The ring can have additional capacity for reuse.
  pub fn get_buffer_size(&self) -> usize {
    self.count
  }
  /// Resets all live slots strictly before `pos`. The boundary may range from the oldest live
  /// position through the position just past the newest one.
  pub fn free_before(&mut self, pos: i32) -> Result<()> {
    let first = self.next_pos - self.count as i32;
    if pos < first || pos > self.next_pos {
      return Err(LuceneError::illegal_argument(format!(
        "pos={pos} nextPos={} count={}",
        self.next_pos, self.count
      )));
    }
    let to_free = (pos - first) as usize;
    let mut index = self.get_index(first);
    for _ in 0..to_free {
      if index == self.buffer.len() {
        index = 0;
      }
      self.buffer[index].reset();
      index += 1;
    }
    self.count -= to_free;
    Ok(())
  }
}
