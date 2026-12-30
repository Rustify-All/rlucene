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
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::{BYTE_BLOCK_SIZE, ByteBlockPool};

/// Allocates slices for interleaved postings and term-vector streams in shared
/// fixed-size byte blocks. The first slice occupies five bytes, the next 14,
/// and subsequent sizes follow the level table.
///
/// Each slice starts with zeroed space and ends in a nonzero level marker. A
/// writer can detect the end by inspecting the next unwritten byte. On reaching
/// the marker, move the last three data bytes to the next slice and replace
/// those bytes and the marker with a four-byte forwarding address. This lets
/// the writer continue without keeping a separate length for every stream.
#[derive(Default)]
pub(crate) struct ByteSlicePool;
impl ByteSlicePool {
  /// An array holding the level sizes for byte slices. The first slice is 5
  /// bytes, the second is 14, and so on.
  pub(crate) const LEVEL_SIZE_ARRAY: [i32; 10] = [5, 14, 20, 30, 40, 40, 80, 80, 120, 200];

  /// An array holding indexes for the LEVEL_SIZE_ARRAY, to quickly navigate
  /// to the next slice level. These are encoded on 4 bits in the slice,
  /// so the values in this array should be less than 16.
  ///
  /// `NEXT_LEVEL_ARRAY[x] == x + 1`, except for the last element, where
  /// `NEXT_LEVEL_ARRAY[x] == x`, pointing at the maximum slice size.
  pub(crate) const NEXT_LEVEL_ARRAY: [usize; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 9];

  /// The first level size for new slices.
  pub(crate) const FIRST_LEVEL_SIZE: i32 = Self::LEVEL_SIZE_ARRAY[0];

  /// Allocates a level-zero slice of the requested size and returns its starting
  /// offset within the current block.
  #[inline]
  pub fn new_slice(&mut self, size: i32, pool: &mut ByteBlockPool) -> Result<i32> {
    if size > BYTE_BLOCK_SIZE {
      return Err(LuceneError::illegal_argument(format!(
        "Slice size {} should be less than the block size {}",
        size, BYTE_BLOCK_SIZE
      )));
    }

    if pool.byte_upto > BYTE_BLOCK_SIZE - size {
      pool.next_buffer()?;
    }
    let upto = pool.byte_upto;
    pool.byte_upto += size;
    let buffer_upto = pool.buffer_upto()?;
    let byte_upto = pool.byte_upto as usize;
    pool.get_buffer_mut(buffer_upto)[byte_upto - 1] = 16; // This codifies level 0.
    Ok(upto)
  }

  /// Extends the slice whose end marker is at `upto` in buffer `slice_index` of
  /// `pool`. Returns the offset in the new buffer at which writing can resume,
  /// after the three bytes displaced by the forwarding address.
  pub fn alloc_slice(
    &self,
    slice_index: usize,
    upto: usize,
    pool: &mut ByteBlockPool,
  ) -> Result<usize> {
    Ok((self.alloc_known_size_slice(slice_index, upto, pool)? >> 8) as usize)
  }
  /// Links a new slice to the one ending at `upto` in block `slice_index`. The old
  /// slice receives the absolute pool address of the new slice. The high 24 bits of
  /// the result give the block-relative offset after the three relocated bytes. The
  /// low eight bits count the remaining bytes, including the final level marker.
  /// Subtract one from this length to get the space available for new data.
  pub fn alloc_known_size_slice(
    &self,
    slice_index: usize,
    upto: usize,
    pool: &mut ByteBlockPool,
  ) -> Result<i32> {
    let level;
    {
      let slice = pool.get_buffer(slice_index);
      level = slice[upto] & 15; // The last 4 bits codify the level.
    }
    let new_level = Self::NEXT_LEVEL_ARRAY[level as usize];
    let new_size = Self::LEVEL_SIZE_ARRAY[new_level];
    // Switch blocks if the complete next slice would not fit.
    if pool.byte_upto > BYTE_BLOCK_SIZE - new_size {
      pool.next_buffer()?;
    }

    let new_upto = pool.byte_upto;
    let offset = new_upto + pool.byte_offset;
    pool.byte_upto += new_size;

    // Move the three bytes that the forwarding address will overwrite to the new slice.
    // Read four bytes at once and mask out the old slice marker.
    let past3_bytes;
    {
      let slice = pool.get_buffer(slice_index);
      past3_bytes = (BitUtil::get_i32_le(slice, upto - 3)) & 0xFFFFFF;
    }
    // The four-byte store also writes a zero just after the copied bytes.
    // Check that the new slice already contains zero there.
    let buffer_upto = pool.buffer_upto()?;
    {
      let current_buffer = pool.get_buffer_mut(buffer_upto);
      let new_upto = new_upto as usize;
      debug_assert!(current_buffer[new_upto + 3] == 0);
      BitUtil::set_i32_le(current_buffer, new_upto, past3_bytes);
    }

    // Write the absolute address in little-endian order over the old tail and marker.
    {
      let slice = pool.get_buffer_mut(slice_index);
      BitUtil::set_i32_le(slice, upto - 3, offset);
    }

    // Keep the marker nonzero and encode the new level in its low four bits.
    let byte_upto = pool.byte_upto as usize;
    let current_buffer = pool.get_buffer_mut(buffer_upto);
    current_buffer[byte_upto - 1] = (16 | new_level) as u8;

    Ok(((new_upto + 3) << 8) | (new_size - 3))
  }
}
