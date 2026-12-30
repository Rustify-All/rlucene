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
use crate::core::util::error::lucene_error::Result;
use crate::core::util::int_block_pool::{AllocatorI32, INT_BLOCK_SIZE};
use crate::core::util::{Counter, SharedCounter, new_counter};
use crate::memory::index::memory::memory_index::{SliceReader, SliceWriter, SlicedIntBlockPool};
use crate::test_framework::core::util::lucene_test_case::{at_least, at_least_usize, random};
use rand::RngExt;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestSlicedIntBlockPool;

#[test]
fn test_single_writer_reader() -> Result<()> {
  let mut random = random();
  let bytes_used = Arc::new(new_counter(false));
  let mut sliced_int_block_pool =
    SlicedIntBlockPool::new(ByteTrackingAllocator::new(Arc::clone(&bytes_used)));

  for _ in 0..2 {
    let mut writer = SliceWriter::new();
    let start = writer.start_new_slice(&mut sliced_int_block_pool)?;
    let num = at_least(&mut random, 100);
    for i in 0..num {
      writer.write_int(i, &mut sliced_int_block_pool)?;
    }

    let upto = writer.get_current_offset();
    let mut reader = SliceReader::new();
    reader.reset(start, upto);
    for i in 0..num {
      assert_eq!(i, reader.read_int(&sliced_int_block_pool));
    }
    assert!(reader.end_of_slice());
    if random.random_bool(0.5) {
      sliced_int_block_pool.reset(true, false);
      assert_eq!(0, bytes_used.get());
    } else {
      sliced_int_block_pool.reset(true, true);
      assert_eq!(
        i64::from(INT_BLOCK_SIZE) * BitUtil::INT_BYTES as i64,
        bytes_used.get()
      );
    }
  }
  Ok(())
}

#[test]
fn test_multiple_writer_reader() -> Result<()> {
  let mut random = random();
  let bytes_used = Arc::new(new_counter(false));
  let mut sliced_int_block_pool =
    SlicedIntBlockPool::new(ByteTrackingAllocator::new(Arc::clone(&bytes_used)));
  for _ in 0..2 {
    let mut holders = Vec::new();
    let num = at_least_usize(&mut random, 4);
    for _ in 0..num {
      holders.push(StartEndAndValues::new(random.random_range(0..1000)));
    }
    let mut writer = SliceWriter::new();
    let mut reader = SliceReader::new();

    let num_values_to_write = at_least(&mut random, 10000);
    for _ in 0..num_values_to_write {
      let index = random.random_range(0..holders.len());
      let values = &mut holders[index];
      if values.value_count == 0 {
        values.start = writer.start_new_slice(&mut sliced_int_block_pool)?;
      } else {
        writer.reset(values.end);
      }
      writer.write_int(values.next_value(), &mut sliced_int_block_pool)?;
      values.end = writer.get_current_offset();
      if random.random_range(0..5) == 0 {
        // Pick any saved sequence, including one other than the one just
        // extended, and verify it from its own start to its saved end.
        assert_reader(
          &mut reader,
          &holders[random.random_range(0..holders.len())],
          &sliced_int_block_pool,
        );
      }
    }

    while !holders.is_empty() {
      let values = holders.remove(random.random_range(0..holders.len()));
      assert_reader(&mut reader, &values, &sliced_int_block_pool);
    }
    if random.random_bool(0.5) {
      sliced_int_block_pool.reset(true, false);
      assert_eq!(0, bytes_used.get());
    } else {
      sliced_int_block_pool.reset(true, true);
      assert_eq!(
        i64::from(INT_BLOCK_SIZE) * BitUtil::INT_BYTES as i64,
        bytes_used.get()
      );
    }
  }
  Ok(())
}

struct ByteTrackingAllocator {
  block_size: usize,
  bytes_used: SharedCounter,
}

impl ByteTrackingAllocator {
  fn new(bytes_used: SharedCounter) -> Self {
    Self::with_block_size(INT_BLOCK_SIZE as usize, bytes_used)
  }

  fn with_block_size(block_size: usize, bytes_used: SharedCounter) -> Self {
    Self {
      block_size,
      bytes_used,
    }
  }
}

impl AllocatorI32 for ByteTrackingAllocator {
  fn get_int_block(&mut self) -> Vec<i32> {
    self
      .bytes_used
      .add_and_get((self.block_size * BitUtil::INT_BYTES) as i64);
    vec![0; self.block_size]
  }

  fn recycle_int_blocks(&mut self, _blocks: &mut [Vec<i32>], start: usize, end: usize) {
    self
      .bytes_used
      .add_and_get(-(((end - start) * self.block_size * BitUtil::INT_BYTES) as i64));
  }

  fn get_block_size(&self) -> usize {
    self.block_size
  }
}

fn assert_reader(
  reader: &mut SliceReader,
  values: &StartEndAndValues,
  sliced_int_block_pool: &SlicedIntBlockPool<ByteTrackingAllocator>,
) {
  reader.reset(values.start, values.end);
  for i in 0..values.value_count {
    assert_eq!(
      values.value_offset + i,
      reader.read_int(sliced_int_block_pool)
    );
  }
  assert!(reader.end_of_slice());
}

struct StartEndAndValues {
  value_offset: i32,
  value_count: i32,
  start: i32,
  end: i32,
}

impl StartEndAndValues {
  fn new(value_offset: i32) -> Self {
    Self {
      value_offset,
      value_count: 0,
      start: 0,
      end: 0,
    }
  }

  fn next_value(&mut self) -> i32 {
    let value = self.value_offset + self.value_count;
    self.value_count += 1;
    value
  }
}
