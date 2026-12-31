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
use crate::core::analysis::reader::Reader;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Presents an expanding sequence of UTF-16 units with absolute indices. The circular buffer
/// grows as needed, so there is no fixed lookbehind limit. Call `free_before` periodically to
/// release unneeded history.
#[derive(Clone, Debug)]
pub struct RollingCharBuffer<R> {
  reader: Option<R>,
  window: RollingCharWindow,
}

// A filter already owns its reader. Borrow it for refills instead of storing it twice.
#[derive(Clone, Debug)]
pub(crate) struct RollingCharWindow {
  pending_low: Option<u16>,
  buffer: Vec<u16>,
  // Next array index to write to in the buffer.
  next_write: usize,
  // Next absolute position to read from the reader.
  next_pos: usize,
  // Number of valid units, including any wrapped portion.
  count: usize,
  // True once a refill reaches the end of the reader.
  end: bool,
}

impl<R: Reader> Default for RollingCharBuffer<R> {
  fn default() -> Self {
    Self::new()
  }
}

impl<R: Reader> RollingCharBuffer<R> {
  pub fn new() -> Self {
    Self {
      reader: None,
      window: RollingCharWindow::new(true),
    }
  }

  /// Switches readers and clears all retained history, starting again at position zero.
  pub fn reset(&mut self, reader: R) {
    self.reader = Some(reader);
    self.window.rewind();
  }

  /// Reads a retained unit or the next unread unit, returning -1 at EOF. Call `reset` first. You
  /// can look back as far as the last `free_before` position, but you cannot skip beyond the next
  /// unread position.
  pub fn get(&mut self, pos: usize) -> Result<i32> {
    let reader = self
      .reader
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("reset must precede get"))?;
    self.window.get(reader, pos)
  }

  /// Copies a range already read and not yet freed.
  pub fn get_range(&self, pos_start: usize, length: usize) -> Vec<u16> {
    self.window.get_range(pos_start, length)
  }

  /// Allows the ring to reuse space occupied by units strictly before `pos`.
  pub fn free_before(&mut self, pos: usize) {
    self.window.free_before(pos)
  }
}

impl RollingCharWindow {
  pub(crate) fn new(buffered: bool) -> Self {
    Self {
      pending_low: None,
      buffer: vec![0; if buffered { 512 } else { 0 }],
      next_write: 0,
      next_pos: 0,
      count: 0,
      end: false,
    }
  }

  pub(crate) fn rewind(&mut self) {
    self.pending_low = None;
    self.next_pos = 0;
    self.next_write = 0;
    self.count = 0;
    self.end = false;
  }

  pub(crate) fn get<R: Reader>(&mut self, reader: &mut R, pos: usize) -> Result<i32> {
    if pos == self.next_pos {
      if self.end {
        return Ok(-1);
      }
      if self.count == self.buffer.len() {
        // Grow and unwrap the ring.
        let mut new_buffer = vec![0; ArrayUtil::oversize(1 + self.count, size_of::<u16>())?];
        let first = self.buffer.len() - self.next_write;
        new_buffer[..first].copy_from_slice(&self.buffer[self.next_write..]);
        new_buffer[first..self.buffer.len()].copy_from_slice(&self.buffer[..self.next_write]);
        self.next_write = self.buffer.len();
        self.buffer = new_buffer;
      }
      if self.next_write == self.buffer.len() {
        self.next_write = 0;
      }
      let to_read = self.buffer.len() - self.count.max(self.next_write);
      let read_count = reader.read_utf16(
        &mut self.buffer[self.next_write..self.next_write + to_read],
        &mut self.pending_low,
      )?;
      if read_count == -1 {
        self.end = true;
        return Ok(-1);
      }
      let read_count = read_count as usize;
      let ch = self.buffer[self.next_write];
      self.next_write += read_count;
      self.count += read_count;
      self.next_pos += read_count;
      Ok(i32::from(ch))
    } else {
      // Cannot read from the future or from the already freed past.
      debug_assert!(self.in_bounds(pos));
      Ok(i32::from(self.buffer[self.get_index(pos)]))
    }
  }

  // Check the retained interval for debug assertions.
  fn in_bounds(&self, pos: usize) -> bool {
    pos < self.next_pos && pos >= self.next_pos - self.count
  }
  fn get_index(&self, pos: usize) -> usize {
    let distance = self.next_pos - pos;
    if self.next_write < distance {
      // The requested unit lies across the wrap point.
      self.next_write + self.buffer.len() - distance
    } else {
      self.next_write - distance
    }
  }

  fn get_range(&self, pos_start: usize, length: usize) -> Vec<u16> {
    debug_assert!(length > 0);
    debug_assert!(self.in_bounds(pos_start));
    debug_assert!(pos_start + length <= self.next_pos);
    let start_index = self.get_index(pos_start);
    let end_index = self.get_index(pos_start + length);
    let mut result = Vec::with_capacity(length);
    if end_index >= start_index && length < self.buffer.len() {
      result.extend_from_slice(&self.buffer[start_index..end_index]);
    } else {
      // Wrapped.
      let part1 = self.buffer.len() - start_index;
      result.extend_from_slice(&self.buffer[start_index..]);
      result.extend_from_slice(&self.buffer[..length - part1]);
    }
    result
  }

  pub(crate) fn free_before(&mut self, pos: usize) {
    debug_assert!(pos <= self.next_pos);
    let new_count = self.next_pos - pos;
    debug_assert!(new_count <= self.count);
    debug_assert!(new_count <= self.buffer.len());
    self.count = new_count;
  }
}
