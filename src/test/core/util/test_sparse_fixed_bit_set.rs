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
use crate::test_framework::core::util::lucene_test_case::random;
use rand::RngExt;
use rand::prelude::StdRng;

use crate::core::search::doc_id_set_iterator::{AllDISI, NO_MORE_DOCS};
use crate::core::util::accountable::Accountable;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bit_set_iterator::BitSetIterator;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::sparse_fixed_bit_set::SparseFixedBitSet;
use crate::test::core::util::base_bit_set_test_case::{
  BaseBitSetTestCase, BaseBitSetTestCaseSupperImpl, RustUtilBitSet,
};

pub struct TestSparseFixedBitSet;

fn run_case<F>(f: F) -> Result<()>
where
  F: FnOnce(&mut TestSparseFixedBitSet, &mut StdRng) -> Result<()>,
{
  let mut random = random();
  let mut case = TestSparseFixedBitSet;
  f(&mut case, &mut random)
}

impl BaseBitSetTestCase for TestSparseFixedBitSet {
  type TestBitSet = SparseFixedBitSet;

  fn copy_of(
    &self,
    bs: &RustUtilBitSet,
    length: usize,
  ) -> Result<(Self::TestBitSet, Option<SparseFixedBitSet>)> {
    let mut set = SparseFixedBitSet::new(length)?;
    let mut doc = bs.next_set_bit(0);
    while doc != NO_MORE_DOCS as usize {
      set.set(doc)?;
      if doc + 1 >= length {
        doc = NO_MORE_DOCS as usize;
      } else {
        doc = bs.next_set_bit(doc + 1);
      }
    }
    Ok((set, None))
  }

  fn assert_equals<T>(
    &self,
    set1: &RustUtilBitSet,
    set2: &T,
    max_doc: usize,
    sfbs: Option<&SparseFixedBitSet>,
  ) where
    T: BitSet,
  {
    BaseBitSetTestCaseSupperImpl::assert_equals(self, set1, set2, max_doc, sfbs);
    // Check the sparse representation too. Count the indexed nonzero words and verify that
    // unused word slots are zero.
    let mut non_zero_long_count = 0;
    let sparse_fixed_bit_set = set2.as_sparse_fixed_bit_set().unwrap();
    let length = sparse_fixed_bit_set.get_indices().len();
    for i in 0..length {
      let n = sparse_fixed_bit_set.get_indices()[i].count_ones() as usize;
      if n != 0 {
        non_zero_long_count += n;
        let mut j = n;
        while j < sparse_fixed_bit_set.get_bits()[i].len() {
          let array = &sparse_fixed_bit_set.get_bits()[i];
          assert_eq!(array[j], 0);
          j += 1;
        }
      }
    }
    assert_eq!(
      non_zero_long_count,
      sparse_fixed_bit_set.get_non_zero_long_count()
    );
  }
}

impl TestSparseFixedBitSet {
  fn copy_of<T>(&self, bit_set: &T, length: usize) -> Result<SparseFixedBitSet>
  where
    T: BitSet,
  {
    let mut copy = SparseFixedBitSet::new(length)?;
    let mut doc = bit_set.next_set_bit(0);
    while doc != NO_MORE_DOCS as usize {
      copy.set(doc)?;
      doc = if doc + 1 >= length {
        NO_MORE_DOCS as usize
      } else {
        bit_set.next_set_bit(doc + 1)
      };
    }
    Ok(copy)
  }

  fn test_ram_bytes_used(&mut self, random: &mut StdRng) -> Result<()> {
    let size = 1000 + random.random_range(0..10000);

    let mut original = SparseFixedBitSet::new(size)?;
    for _ in 0..3 {
      original.set(random.random_range(0..size))?;
    }
    let original_ram_bytes_used = original.ram_bytes_used()?;
    assert!(original_ram_bytes_used > 0);

    // Take union with a random sparse iterator, then check memory usage
    let mut copy = self.copy_of(&original, size)?;
    let mut other_bit_set = SparseFixedBitSet::new(size)?;
    let interval = 10 + random.random_range(0..100);
    for i in (0..size).step_by(interval) {
      other_bit_set.set(i)?;
    }
    let mut iterator = BitSetIterator::new(other_bit_set, size as i64)?;
    copy.or(&mut iterator)?;
    assert!(copy.ram_bytes_used()? > original_ram_bytes_used);

    // Take union with a dense iterator, then check memory usage
    let mut copy = self.copy_of(&original, size)?;
    let mut iterator = AllDISI::new(size as i32);
    copy.or(&mut iterator)?;
    assert!(copy.ram_bytes_used()? > original_ram_bytes_used);
    assert!(copy.ram_bytes_used()? > size as i64 / u8::BITS as i64);

    // Check that both "copy" strategies result in bit sets with
    // (roughly) same memory usage as original
    let set_copy = self.copy_of(&original, size)?;
    assert_eq!(set_copy.ram_bytes_used()?, original_ram_bytes_used);

    let mut or_copy = SparseFixedBitSet::new(size)?;
    let mut iterator = BitSetIterator::new(original, size as i64)?;
    or_copy.or(&mut iterator)?;
    assert!(original_ram_bytes_used.abs_diff(or_copy.ram_bytes_used()?) <= 64);
    Ok(())
  }
}

impl BaseBitSetTestCaseSupperImpl for TestSparseFixedBitSet {}

mod base_doc_id_set_test_case_util {
  use super::*;

  #[test]
  fn test_cardinality() -> Result<()> {
    run_case(|case, random| case.test_cardinality(random))
  }

  #[test]
  fn test_prev_set_bit() -> Result<()> {
    run_case(|case, random| case.test_prev_set_bit(random))
  }

  #[test]
  fn test_next_set_bit() -> Result<()> {
    run_case(|case, random| case.test_next_set_bit(random))
  }

  #[test]
  fn test_next_set_bit_in_range() -> Result<()> {
    run_case(|case, random| case.test_next_set_bit_in_range(random))
  }

  #[test]
  fn test_set() -> Result<()> {
    run_case(|case, random| case.test_set(random))
  }

  #[test]
  fn test_get_and_set() -> Result<()> {
    run_case(|case, random| case.test_get_and_set(random))
  }

  #[test]
  fn test_clear() -> Result<()> {
    run_case(|case, random| case.test_clear(random))
  }

  #[test]
  fn test_clear_range() -> Result<()> {
    run_case(|case, random| case.test_clear_range(random))
  }

  #[test]
  fn test_clear_all() -> Result<()> {
    run_case(|case, random| case.test_clear_all(random))
  }

  #[test]
  fn test_or_sparse() -> Result<()> {
    run_case(|case, random| case.test_or_sparse(random))
  }

  #[test]
  fn test_or_dense() -> Result<()> {
    run_case(|case, random| case.test_or_dense(random))
  }

  #[test]
  fn test_or_random() -> Result<()> {
    run_case(|case, random| case.test_or_random(random))
  }
}

#[test]
fn test_approximate_cardinality() -> Result<()> {
  let mut random = random();
  let mut set = SparseFixedBitSet::new(10000)?;
  let first = random.random_range(0..1000);
  let interval = 200 + random.random_range(0..1000);
  let mut i = first;
  while i < set.length() {
    set.set(i)?;
    i += interval;
  }
  let cardinality = set.cardinality();
  assert!(cardinality.abs_diff(set.approximate_cardinality()) <= 20);
  Ok(())
}

#[test]
fn test_approximate_cardinality_on_dense_set() -> Result<()> {
  let mut random = random();
  let num_docs = random.random_range(1..=10000);
  let mut set = SparseFixedBitSet::new(num_docs)?;
  // Fill every block to exercise the cardinality estimate when no empty positions remain.
  for i in 0..set.length() {
    set.set(i)?;
  }
  assert_eq!(num_docs, set.approximate_cardinality());
  Ok(())
}

#[test]
fn test_ram_bytes_used() -> Result<()> {
  run_case(|case, random| case.test_ram_bytes_used(random))
}
