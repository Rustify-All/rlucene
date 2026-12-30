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

use crate::core::util::recycling_byte_block_allocator::RecyclingByteBlockAllocator;
use crate::core::util::{BYTE_BLOCK_SIZE, Counter, SharedCounter};
use crate::impl_from_for_enum;

/// Allocates fresh zeroed blocks. Recycling drops their storage and subtracts
/// their payload bytes from the shared counter without keeping a free list.
#[derive(Debug)]
pub struct DirectTrackingAllocatorByte {
  pub(crate) byte_used: SharedCounter,
}

impl DirectTrackingAllocatorByte {
  /// Uses `byte_used` to track the total size of outstanding blocks.
  pub fn new(byte_used: SharedCounter) -> Self {
    DirectTrackingAllocatorByte { byte_used }
  }
  pub fn allocator_enum(byte_used: SharedCounter) -> DirectTrackingAllocatorByte {
    DirectTrackingAllocatorByte::new(byte_used)
  }
}

impl AllocatorByte for DirectTrackingAllocatorByte {
  fn get_byte_block(&mut self) -> Vec<u8> {
    self.byte_used.add_and_get(i64::from(BYTE_BLOCK_SIZE));
    vec![0; BYTE_BLOCK_SIZE as usize]
  }

  fn recycle_byte_blocks(&mut self, blocks: &mut [Vec<u8>], start: usize, end: usize) {
    // Compute the byte delta in i64 so recycling more than 2 GiB at once
    // cannot overflow a 32-bit intermediate and increase the tracked usage.
    let delta = (end - start) as i64 * i64::from(BYTE_BLOCK_SIZE);
    self.byte_used.add_and_get(-delta);
    for block in &mut blocks[start..end] {
      *block = Vec::new();
    }
  }

  fn get_block_size(&self) -> usize {
    BYTE_BLOCK_SIZE as usize
  }
}

/// Allocates and releases byte blocks.
pub trait AllocatorByte {
  /// Offers the blocks in `start..end` for recycling when supported.
  fn recycle_byte_blocks(&mut self, blocks: &mut [Vec<u8>], start: usize, end: usize);
  /// Returns a block of the configured size.
  fn get_byte_block(&mut self) -> Vec<u8>;
  /// Size in bytes of a single block. The allocator can support custom sizes,
  /// but the byte pool computes block positions using `BYTE_BLOCK_SIZE`.
  fn get_block_size(&self) -> usize;
}

/// Allocates fresh zeroed blocks. Recycling is a no-op, so the caller retains
/// the supplied vectors until it replaces or drops them.
#[derive(Debug)]
pub struct DirectAllocatorByte {
  // ByteBlockPool uses a fixed shift and mask to address blocks. An allocator used with
  // that pool must return BYTE_BLOCK_SIZE bytes per block.
  block_size: usize,
}

impl Default for DirectAllocatorByte {
  fn default() -> Self {
    Self::new()
  }
}

impl DirectAllocatorByte {
  /// Creates an allocator that supplies blocks of `BYTE_BLOCK_SIZE` bytes.
  pub fn new() -> Self {
    DirectAllocatorByte {
      block_size: BYTE_BLOCK_SIZE as usize,
    }
  }

  #[cfg(test)]
  pub(crate) fn with_block_size(block_size: usize) -> Self {
    DirectAllocatorByte { block_size }
  }
}

impl AllocatorByte for DirectAllocatorByte {
  fn recycle_byte_blocks(&mut self, _blocks: &mut [Vec<u8>], _start: usize, _end: usize) {}

  fn get_byte_block(&mut self) -> Vec<u8> {
    vec![0; self.block_size]
  }

  fn get_block_size(&self) -> usize {
    self.block_size
  }
}

#[derive(Debug)]
pub enum AllocatorByteEnum {
  DA(DirectAllocatorByte),
  DTA(DirectTrackingAllocatorByte),
  // Keep the free list out of the inline storage of every direct ByteBlockPool.
  RBA(Box<RecyclingByteBlockAllocator>),
}
impl_from_for_enum!(
    AllocatorByteEnum,
    DirectAllocatorByte=> DA,
    DirectTrackingAllocatorByte=> DTA,
);
impl From<RecyclingByteBlockAllocator> for AllocatorByteEnum {
  fn from(allocator: RecyclingByteBlockAllocator) -> Self {
    Self::RBA(Box::new(allocator))
  }
}
impl AllocatorByteEnum {
  pub fn get_used(&self) -> i64 {
    match self {
      AllocatorByteEnum::DA(_da) => 0,
      AllocatorByteEnum::DTA(dta) => dta.byte_used.get(),
      AllocatorByteEnum::RBA(rba) => rba.bytes_used(),
    }
  }
}
impl AllocatorByte for AllocatorByteEnum {
  fn recycle_byte_blocks(&mut self, blocks: &mut [Vec<u8>], start: usize, end: usize) {
    match self {
      AllocatorByteEnum::DA(da) => da.recycle_byte_blocks(blocks, start, end),
      AllocatorByteEnum::DTA(dta) => dta.recycle_byte_blocks(blocks, start, end),
      AllocatorByteEnum::RBA(rba) => rba.recycle_byte_blocks(blocks, start, end),
    }
  }
  fn get_byte_block(&mut self) -> Vec<u8> {
    match self {
      AllocatorByteEnum::DA(da) => da.get_byte_block(),
      AllocatorByteEnum::DTA(dta) => dta.get_byte_block(),
      AllocatorByteEnum::RBA(rba) => rba.get_byte_block(),
    }
  }
  fn get_block_size(&self) -> usize {
    match self {
      AllocatorByteEnum::DA(da) => da.get_block_size(),
      AllocatorByteEnum::DTA(dta) => dta.get_block_size(),
      AllocatorByteEnum::RBA(rba) => rba.get_block_size(),
    }
  }
}
