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
use crate::core::util::allocator_byte::AllocatorByte;
use crate::core::util::{BYTE_BLOCK_SIZE, Counter, SharedCounter, new_counter};
use std::mem;
use std::sync::Arc;

/// An [`AllocatorByte`] that buffers unused byte blocks and reuses them in subsequent
/// calls to [`get_byte_block`](AllocatorByte::get_byte_block).
///
/// Allocation and recycling require exclusive access to the allocator.
///
/// # Internal
/// This is an internal API.
#[derive(Debug)]
pub struct RecyclingByteBlockAllocator {
  free_byte_blocks: Vec<Vec<u8>>,
  max_buffered_blocks: usize,
  bytes_used: SharedCounter,
}

impl RecyclingByteBlockAllocator {
  pub const DEFAULT_BUFFERED_BLOCKS: usize = 64;

  /// Creates an allocator that buffers at most `max_buffered_blocks` byte blocks.
  /// The supplied counter tracks the bytes allocated internally.
  pub fn with_counter(max_buffered_blocks: usize, bytes_used: SharedCounter) -> Self {
    Self {
      free_byte_blocks: Vec::with_capacity(max_buffered_blocks),
      max_buffered_blocks,
      bytes_used,
    }
  }

  /// Creates an allocator that buffers at most `max_buffered_blocks` byte blocks.
  pub fn with_max_buffered_blocks(max_buffered_blocks: usize) -> Self {
    Self::with_counter(max_buffered_blocks, Arc::new(new_counter(false)))
  }

  /// Creates an allocator with blocks of [`BYTE_BLOCK_SIZE`] bytes and a limit of
  /// [`DEFAULT_BUFFERED_BLOCKS`](Self::DEFAULT_BUFFERED_BLOCKS) (64) buffered blocks.
  pub fn new() -> Self {
    Self::with_counter(Self::DEFAULT_BUFFERED_BLOCKS, Arc::new(new_counter(false)))
  }
}

impl AllocatorByte for RecyclingByteBlockAllocator {
  fn get_byte_block(&mut self) -> Vec<u8> {
    let Some(block) = self.free_byte_blocks.pop() else {
      self.bytes_used.add_and_get(i64::from(BYTE_BLOCK_SIZE));
      return vec![0; BYTE_BLOCK_SIZE as usize];
    };
    block
  }

  fn recycle_byte_blocks(&mut self, blocks: &mut [Vec<u8>], start: usize, end: usize) {
    let num_blocks = (self.max_buffered_blocks - self.free_byte_blocks.len()).min(end - start);
    let stop = start + num_blocks;
    for block in &mut blocks[start..stop] {
      self.free_byte_blocks.push(mem::take(block));
    }
    for block in &mut blocks[stop..end] {
      *block = Vec::new();
    }
    self
      .bytes_used
      .add_and_get(-((end - stop) as i64) * i64::from(BYTE_BLOCK_SIZE));
    debug_assert!(self.bytes_used.get() >= 0);
  }

  fn get_block_size(&self) -> usize {
    BYTE_BLOCK_SIZE as usize
  }
}

impl RecyclingByteBlockAllocator {
  /// Returns the number of currently buffered blocks.
  pub fn num_buffered_blocks(&self) -> usize {
    self.free_byte_blocks.len()
  }

  /// Returns the number of bytes currently allocated by this allocator.
  pub fn bytes_used(&self) -> i64 {
    self.bytes_used.get()
  }

  /// Returns the maximum number of buffered byte blocks.
  pub fn max_buffered_blocks(&self) -> usize {
    self.max_buffered_blocks
  }

  /// Removes up to `num` byte blocks from the buffer and returns the number actually removed.
  pub fn free_blocks(&mut self, num: usize) -> usize {
    let free_blocks = self.free_byte_blocks.len();
    let (stop, count) = if num > free_blocks {
      (0, free_blocks)
    } else {
      (free_blocks - num, num)
    };
    self.free_byte_blocks.truncate(stop);
    self
      .bytes_used
      .add_and_get(-(count as i64) * i64::from(BYTE_BLOCK_SIZE));
    debug_assert!(self.bytes_used.get() >= 0);
    count
  }
}

impl Default for RecyclingByteBlockAllocator {
  fn default() -> Self {
    Self::new()
  }
}
