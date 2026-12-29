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
// Migrated from src/core/util/byte_block_pool.rs

use crate::test_framework::core::util::lucene_test_case::{at_least_usize, random};
use rand::{Rng, RngExt};
use std::sync::Arc;

use crate::core::index::{BytesRef, BytesRefBuilder};
use std::borrow::Cow;

use crate::core::util::allocator_byte::{DirectAllocatorByte, DirectTrackingAllocatorByte};
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::{AtomicCounter, BYTE_BLOCK_SIZE, ByteBlockPool};
use crate::test_framework::core::util::test_util::TestUtil;

#[allow(dead_code)] // for quick search
struct TestByteBlockPool {}
#[test]
fn test_append_from_other_pool() -> Result<()> {
  let mut random = random();
  let allocator = DirectAllocatorByte::new();
  let mut pool = ByteBlockPool::new(allocator);
  let num_bytes = at_least_usize(&mut random, 2 << 16);
  let mut bytes = vec![0; num_bytes];
  random.fill_bytes(&mut bytes);
  pool.append(&bytes)?;
  let bytes_length = bytes.len();

  let allocator = DirectAllocatorByte::new();
  let mut another_pool = ByteBlockPool::new(allocator);
  let existing_bytes = vec![0; at_least_usize(&mut random, 500)];
  another_pool.append(&existing_bytes)?;

  // now slice and append to another pool
  let offset = TestUtil::next_usize(&mut random, 1, 2 << 15);
  let mut length = bytes_length - offset;
  if random.random_bool(0.5) {
    length = TestUtil::next_usize(&mut random, 1, length);
  }
  another_pool.append_from_byte_block_pool(&pool, offset as i64, length)?;
  assert_eq!(
    (existing_bytes.len() + length) as i64,
    another_pool.get_position()
  );

  let mut result = vec![0; length];
  let result_length = result.len();
  another_pool.read_bytes(existing_bytes.len() as i64, &mut result, 0, result_length)?;
  for i in 0..length {
    assert_eq!(bytes[offset + i], result[i], "byte @ index= {}", i);
  }
  Ok(())
}
#[test]
fn test_read_and_write() -> Result<()> {
  let mut random = random();
  let byte_used = Arc::new(AtomicCounter::new());
  let allocator = DirectTrackingAllocatorByte::new(byte_used.clone());
  let mut pool = ByteBlockPool::new(allocator);
  pool.next_buffer()?;
  let reuse_first = random.random_bool(0.5);
  for _j in 0..2 {
    let mut list: Vec<BytesRef<Vec<u8>>> = Vec::new();
    let max_length = at_least_usize(&mut random, 500);
    let num_values = at_least_usize(&mut random, 100);
    let mut bytes_ref_builder: BytesRefBuilder<Vec<u8>> = BytesRefBuilder::new();
    for _i in 0..num_values {
      let value = TestUtil::random_realistic_unicode_string_with_len(&mut random, max_length);
      list.push(BytesRef::from_string(&value));
      bytes_ref_builder.copy_chars_from_string(&value)?;
      pool.append_bytes_ref(bytes_ref_builder.get_bytes_mut_ref())?;
    }
    // Read each original value back at its cumulative byte offset.
    let mut position = 0;
    let mut builder = BytesRefBuilder::new();
    for expected in list.iter() {
      bytes_ref_builder.grow(expected.length)?;
      bytes_ref_builder.set_length(expected.length);
      let bytes_ref_builder_length = bytes_ref_builder.length();
      let value = random.random_range(0..2);
      match value {
        0 => {
          // Exercise the explicit copy path as well as the borrowed-or-owned view below.
          pool.read_bytes(
            position,
            &mut bytes_ref_builder.get_bytes_mut_ref().bytes,
            0,
            bytes_ref_builder_length,
          )?;
          assert!(bytes_ref_builder.get_bytes_mut_ref().bytes_equals(expected));
        },
        1 => {
          let mut scratch = BytesRef::<std::borrow::Cow<'_, Vec<u8>>>::new();
          pool.set_bytes_ref(
            &mut builder,
            &mut scratch,
            position,
            bytes_ref_builder.length(),
          )?;
          assert!(
            scratch.bytes[scratch.offset..scratch.offset + bytes_ref_builder_length]
              == expected.bytes[expected.offset..expected.offset + expected.length]
          );
        },
        _ => {
          unreachable!()
        },
      }
      position += bytes_ref_builder.length() as i64;
    }
    // Prepare the next round and verify the memory charge with and without retaining the
    // first block.
    pool.reset(random.random_bool(0.5), reuse_first);
    if reuse_first {
      assert_eq!(BYTE_BLOCK_SIZE as i64, pool.get_bytes_used())
    } else {
      assert_eq!(0, pool.get_bytes_used());
      pool.next_buffer()?;
    }
  }
  Ok(())
}
#[test]
fn test_large_random_blocks() -> Result<()> {
  let mut random = random();
  let byte_used = Arc::new(AtomicCounter::new());
  let allocator = DirectTrackingAllocatorByte::new(byte_used.clone());
  let mut pool = ByteBlockPool::new(allocator);
  pool.next_buffer()?;

  let mut total_bytes = 0;
  let iter = 100;
  let mut iterms: Vec<Vec<u8>> = Vec::new();

  let mut size: usize;
  for _i in 0..iter {
    if random.random_bool(0.5) {
      size = TestUtil::next_usize(&mut random, 100, 1000);
    } else {
      size = TestUtil::next_usize(&mut random, 50000, 100000);
    }
    let mut bytes = vec![0; size];
    random.fill_bytes(&mut bytes);
    let bytes_index = iterms.len();
    iterms.push(bytes);
    pool.append_bytes_ref(&BytesRef::from_bytes(Cow::Borrowed(&iterms[bytes_index])))?;
    total_bytes += size;

    // make sure we report the correct position
    assert_eq!(total_bytes as i64, pool.get_position());
  }

  let mut position = 0;
  let mut actual = Vec::new();
  for expected in iterms {
    actual.clear();
    actual.resize(expected.len(), 0);
    let actual_len = actual.len();
    pool.read_bytes(position, &mut actual, 0, actual_len)?;
    assert_eq!(expected, actual);
    position += expected.len() as i64;
  }
  Ok(())
}

#[test]
fn test_too_many_allocs() -> Result<()> {
  // Use a mock allocator that doesn't waste memory.
  let allocator = DirectAllocatorByte::with_block_size(0);
  let mut pool = ByteBlockPool::new(allocator);
  pool.next_buffer()?;

  let result = (|| {
    // The last allocation attempt overflows the byte offset even though the mock allocates
    // no data.
    for _ in 0..(i32::MAX / BYTE_BLOCK_SIZE + 1) {
      pool.next_buffer()?;
    }
    Ok(())
  })();

  assert!(matches!(
    result.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::NumberOverflow(_))
  ));
  assert!(pool.byte_offset.wrapping_add(BYTE_BLOCK_SIZE) < pool.byte_offset);

  Ok(())
}
