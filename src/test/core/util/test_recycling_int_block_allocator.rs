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
use crate::core::util::int_block_pool::AllocatorI32;
use crate::core::util::new_counter;
use crate::core::util::recycling_int_block_allocator::RecyclingIntBlockAllocator;
use crate::test_framework::core::util::lucene_test_case::{at_least_usize, random};
use rand::RngExt;
use rand::rngs::StdRng;
use std::collections::HashSet;
use std::sync::Arc;

/// Test case for [`RecyclingIntBlockAllocator`].
struct TestRecyclingIntBlockAllocator {
  random: StdRng,
}

impl TestRecyclingIntBlockAllocator {
  fn set_up() -> Self {
    Self { random: random() }
  }

  fn new_allocator(&mut self) -> RecyclingIntBlockAllocator {
    RecyclingIntBlockAllocator::with_counter(
      1 << (2 + self.random.random_range(0..15)),
      self.random.random_range(0..97),
      Arc::new(new_counter(false)),
    )
  }
}

// Track allocation identity by address, since distinct blocks can have equal contents.
// The array owns each Vec, and moving the Vec leaves its buffer address unchanged.
#[test]
fn test_allocate() {
  let mut test = TestRecyclingIntBlockAllocator::set_up();
  let mut allocator = test.new_allocator();
  let mut set = HashSet::new();
  let block = allocator.get_int_block();
  set.insert(block.as_ptr());
  assert!(!block.is_empty());
  let size = block.len();
  let mut array = vec![block];

  let num = at_least_usize(&mut test.random, 97);
  for i in 0..num {
    let block = allocator.get_int_block();
    assert!(!block.is_empty());
    assert_eq!(size, block.len());
    assert!(set.insert(block.as_ptr()), "block is returned twice");
    array.push(block);
    assert_eq!((4 * size * (i + 2)) as i64, allocator.bytes_used()); // Initial block plus (i + 1).
    assert_eq!(0, allocator.num_buffered_blocks());
  }
}

#[test]
fn test_allocate_and_recycle() {
  let mut test = TestRecyclingIntBlockAllocator::set_up();
  let mut allocator = test.new_allocator();
  let mut allocated = HashSet::new();

  let block = allocator.get_int_block();
  allocated.insert(block.as_ptr());
  assert!(!block.is_empty());
  let size = block.len();
  let mut array = vec![block];

  let num_iters = at_least_usize(&mut test.random, 97);
  for _ in 0..num_iters {
    let num = 1 + test.random.random_range(0..39);
    for _ in 0..num {
      let block = allocator.get_int_block();
      assert!(!block.is_empty());
      assert_eq!(size, block.len());
      assert!(allocated.insert(block.as_ptr()), "block is returned twice");
      array.push(block);
      assert_eq!(
        (4 * size * (allocated.len() + allocator.num_buffered_blocks())) as i64,
        allocator.bytes_used()
      );
    }
    let begin = test.random.random_range(0..array.len());
    let end = begin + test.random.random_range(0..array.len() - begin);
    let selected: Vec<_> = array[begin..end].iter().map(Vec::as_ptr).collect();
    allocator.recycle_int_blocks(&mut array, begin, end);
    for (slot, b) in array.drain(begin..end).zip(selected) {
      assert_eq!(0, slot.capacity());
      assert!(allocated.remove(&b));
    }
  }
}

#[test]
fn test_allocate_and_free() {
  let mut test = TestRecyclingIntBlockAllocator::set_up();
  let mut allocator = test.new_allocator();
  let mut allocated = HashSet::new();
  let mut free_but_allocated = 0usize;
  let block = allocator.get_int_block();
  allocated.insert(block.as_ptr());
  assert!(!block.is_empty());
  let size = block.len();
  let mut array = vec![block];

  let num_iters = at_least_usize(&mut test.random, 97);
  for _ in 0..num_iters {
    let num = 1 + test.random.random_range(0..39);
    for _ in 0..num {
      let block = allocator.get_int_block();
      free_but_allocated = free_but_allocated.saturating_sub(1);
      assert!(!block.is_empty());
      assert_eq!(size, block.len());
      assert!(allocated.insert(block.as_ptr()), "block is returned twice");
      array.push(block);
      let expected = (4 * size * (allocated.len() + allocator.num_buffered_blocks())) as i64;
      assert_eq!(
        expected,
        allocator.bytes_used(),
        "{}",
        expected - allocator.bytes_used()
      );
    }

    let begin = test.random.random_range(0..array.len());
    let end = begin + test.random.random_range(0..array.len() - begin);
    for block in &array[begin..end] {
      assert!(allocated.remove(&block.as_ptr()));
    }
    allocator.recycle_int_blocks(&mut array, begin, end);
    for slot in array.drain(begin..end) {
      assert_eq!(0, slot.capacity());
    }
    // Randomly free blocks.
    let num_free_blocks = allocator.num_buffered_blocks();
    let free_blocks = allocator.free_blocks(
      test
        .random
        .random_range(0..7 + allocator.max_buffered_blocks()),
    );
    assert_eq!(
      allocator.num_buffered_blocks(),
      num_free_blocks - free_blocks
    );
  }
}
