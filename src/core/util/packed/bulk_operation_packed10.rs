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
// Keep the bit layout in sync with Lucene's generated BulkOperationPacked10.
//! Efficient sequential reads and writes of packed 10-bit integers.

use crate::core::util::error::lucene_error::Result;
use crate::core::util::packed::Decoder;
use crate::core::util::packed::bulk_operation::BulkOperation;
use crate::core::util::packed::bulk_operation_packed::{
  define_bulk_operation_packed_specialized, delegate_bulk_operation_packed_decoder_counts,
  impl_bulk_operation_packed_encoder,
};

define_bulk_operation_packed_specialized!(BulkOperationPacked10, 10);
impl Decoder for BulkOperationPacked10 {
  delegate_bulk_operation_packed_decoder_counts!();
  /// Decodes blocks of type `u64` into `i64` values.
  #[allow(clippy::collapsible_if, clippy::chunks_exact_to_as_chunks)]
  fn decode_u64_to_i64(
    &self,
    blocks: &[u64],
    mut blocks_offset: usize,
    values: &mut [i64],
    mut values_offset: usize,
    iterations: usize,
  ) {
    macro_rules! decode_group {
      ($input:ident, $bi:ident, $output:ident, $vi:ident) => {{
        let block0 = $input[$bi];
        $bi += 1;
        $output[$vi] = (block0 >> 54) as i64;
        $vi += 1;
        $output[$vi] = ((block0 >> 44) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block0 >> 34) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block0 >> 24) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block0 >> 14) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block0 >> 4) & 1023) as i64;
        $vi += 1;

        let block1 = $input[$bi];
        $bi += 1;
        $output[$vi] = (((block0 & 15) << 6) | (block1 >> 58)) as i64;
        $vi += 1;
        $output[$vi] = ((block1 >> 48) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block1 >> 38) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block1 >> 28) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block1 >> 18) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block1 >> 8) & 1023) as i64;
        $vi += 1;

        let block2 = $input[$bi];
        $bi += 1;
        $output[$vi] = (((block1 & 255) << 2) | (block2 >> 62)) as i64;
        $vi += 1;
        $output[$vi] = ((block2 >> 52) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block2 >> 42) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block2 >> 32) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block2 >> 22) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block2 >> 12) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block2 >> 2) & 1023) as i64;
        $vi += 1;

        let block3 = $input[$bi];
        $bi += 1;
        $output[$vi] = (((block2 & 3) << 8) | (block3 >> 56)) as i64;
        $vi += 1;
        $output[$vi] = ((block3 >> 46) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block3 >> 36) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block3 >> 26) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block3 >> 16) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block3 >> 6) & 1023) as i64;
        $vi += 1;

        let block4 = $input[$bi];
        $bi += 1;
        $output[$vi] = (((block3 & 63) << 4) | (block4 >> 60)) as i64;
        $vi += 1;
        $output[$vi] = ((block4 >> 50) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block4 >> 40) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block4 >> 30) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block4 >> 20) & 1023) as i64;
        $vi += 1;
        $output[$vi] = ((block4 >> 10) & 1023) as i64;
        $vi += 1;
        $output[$vi] = (block4 & 1023) as i64;
        $vi += 1;
      }};
    }

    if let (Some(blocks_end), Some(values_end)) = (
      iterations
        .checked_mul(5)
        .and_then(|n| blocks_offset.checked_add(n)),
      iterations
        .checked_mul(32)
        .and_then(|n| values_offset.checked_add(n)),
    ) {
      if let (Some(blocks), Some(values)) = (
        blocks.get(blocks_offset..blocks_end),
        values.get_mut(values_offset..values_end),
      ) {
        for (blocks, values) in blocks.chunks_exact(5).zip(values.chunks_exact_mut(32)) {
          let mut blocks_offset = 0;
          let mut values_offset = 0;
          decode_group!(blocks, blocks_offset, values, values_offset);
          let _ = (blocks_offset, values_offset);
        }
        return;
      }
    }

    for _ in 0..iterations {
      decode_group!(blocks, blocks_offset, values, values_offset);
    }
  }
  /// Decodes blocks of type `u8` into `i64` values.
  fn decode_u8_to_i64(
    &self,
    blocks: &[u8],
    mut blocks_offset: usize,
    values: &mut [i64],
    mut values_offset: usize,
    iterations: usize,
  ) {
    for _ in 0..iterations {
      let byte0 = blocks[blocks_offset] as u64;
      blocks_offset += 1;
      let byte1 = blocks[blocks_offset] as u64;
      blocks_offset += 1;
      values[values_offset] = ((byte0 << 2) | (byte1 >> 6)) as i64;
      values_offset += 1;

      let byte2 = blocks[blocks_offset] as u64;
      blocks_offset += 1;
      values[values_offset] = (((byte1 & 63) << 4) | (byte2 >> 4)) as i64;
      values_offset += 1;

      let byte3 = blocks[blocks_offset] as u64;
      blocks_offset += 1;
      values[values_offset] = (((byte2 & 15) << 6) | (byte3 >> 2)) as i64;
      values_offset += 1;

      let byte4 = blocks[blocks_offset] as u64;
      blocks_offset += 1;
      values[values_offset] = (((byte3 & 3) << 8) | byte4) as i64;
      values_offset += 1;
    }
  }
  #[allow(clippy::collapsible_if, clippy::chunks_exact_to_as_chunks)]
  fn decode_u64_to_i32(
    &self,
    blocks: &[u64],
    mut blocks_offset: usize,
    values: &mut [i32],
    mut values_offset: usize,
    iterations: usize,
  ) -> Result<()> {
    macro_rules! decode_group {
      ($input:ident, $bi:ident, $output:ident, $vi:ident) => {{
        let block0 = $input[$bi];
        $bi += 1;
        $output[$vi] = (block0 >> 54) as i32;
        $vi += 1;
        $output[$vi] = ((block0 >> 44) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block0 >> 34) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block0 >> 24) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block0 >> 14) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block0 >> 4) & 1023) as i32;
        $vi += 1;

        let block1 = $input[$bi];
        $bi += 1;
        $output[$vi] = (((block0 & 15) << 6) | (block1 >> 58)) as i32;
        $vi += 1;
        $output[$vi] = ((block1 >> 48) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block1 >> 38) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block1 >> 28) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block1 >> 18) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block1 >> 8) & 1023) as i32;
        $vi += 1;

        let block2 = $input[$bi];
        $bi += 1;
        $output[$vi] = (((block1 & 255) << 2) | (block2 >> 62)) as i32;
        $vi += 1;
        $output[$vi] = ((block2 >> 52) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block2 >> 42) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block2 >> 32) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block2 >> 22) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block2 >> 12) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block2 >> 2) & 1023) as i32;
        $vi += 1;

        let block3 = $input[$bi];
        $bi += 1;
        $output[$vi] = (((block2 & 3) << 8) | (block3 >> 56)) as i32;
        $vi += 1;
        $output[$vi] = ((block3 >> 46) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block3 >> 36) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block3 >> 26) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block3 >> 16) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block3 >> 6) & 1023) as i32;
        $vi += 1;

        let block4 = $input[$bi];
        $bi += 1;
        $output[$vi] = (((block3 & 63) << 4) | (block4 >> 60)) as i32;
        $vi += 1;
        $output[$vi] = ((block4 >> 50) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block4 >> 40) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block4 >> 30) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block4 >> 20) & 1023) as i32;
        $vi += 1;
        $output[$vi] = ((block4 >> 10) & 1023) as i32;
        $vi += 1;
        $output[$vi] = (block4 & 1023) as i32;
        $vi += 1;
      }};
    }

    if let (Some(blocks_end), Some(values_end)) = (
      iterations
        .checked_mul(5)
        .and_then(|n| blocks_offset.checked_add(n)),
      iterations
        .checked_mul(32)
        .and_then(|n| values_offset.checked_add(n)),
    ) {
      if let (Some(blocks), Some(values)) = (
        blocks.get(blocks_offset..blocks_end),
        values.get_mut(values_offset..values_end),
      ) {
        for (blocks, values) in blocks.chunks_exact(5).zip(values.chunks_exact_mut(32)) {
          let mut blocks_offset = 0;
          let mut values_offset = 0;
          decode_group!(blocks, blocks_offset, values, values_offset);
          let _ = (blocks_offset, values_offset);
        }
        return Ok(());
      }
    }

    for _ in 0..iterations {
      decode_group!(blocks, blocks_offset, values, values_offset);
    }
    Ok(())
  }
  fn decode_u8_to_i32(
    &self,
    blocks: &[u8],
    mut blocks_offset: usize,
    values: &mut [i32],
    mut values_offset: usize,
    iterations: usize,
  ) -> Result<()> {
    for _ in 0..iterations {
      let byte0 = blocks[blocks_offset] as i32;
      blocks_offset += 1;
      let byte1 = blocks[blocks_offset] as i32;
      blocks_offset += 1;
      values[values_offset] = (byte0 << 2) | (byte1 >> 6);
      values_offset += 1;

      let byte2 = blocks[blocks_offset] as i32;
      blocks_offset += 1;
      values[values_offset] = ((byte1 & 63) << 4) | (byte2 >> 4);
      values_offset += 1;

      let byte3 = blocks[blocks_offset] as i32;
      blocks_offset += 1;
      values[values_offset] = ((byte2 & 15) << 6) | (byte3 >> 2);
      values_offset += 1;

      let byte4 = blocks[blocks_offset] as i32;
      blocks_offset += 1;
      values[values_offset] = ((byte3 & 3) << 8) | byte4;
      values_offset += 1;
    }
    Ok(())
  }
}
impl_bulk_operation_packed_encoder!(BulkOperationPacked10);
impl BulkOperation for BulkOperationPacked10 {}
