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
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use rand::RngExt;

use crate::core::store::data_output::DataOutput;
use crate::core::store::{IndexOutput, OutputStreamIndexOutput, align_offset};
use crate::core::util::bit_util::BitUtil;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

#[allow(dead_code)] // for quick search
struct TestIndexOutputAlignment;

#[test]
fn test_alignment_calculation() -> Result<()> {
  // Test alignment with various sizes
  assert_eq!(align_offset(0, BitUtil::LONG_BYTES)?, 0);
  assert_eq!(align_offset(0, BitUtil::INT_BYTES)?, 0);
  assert_eq!(align_offset(0, BitUtil::SHORT_BYTES)?, 0);
  assert_eq!(align_offset(0, 1)?, 0);

  assert_eq!(align_offset(1, BitUtil::LONG_BYTES)?, 8);
  assert_eq!(align_offset(1, BitUtil::INT_BYTES)?, 4);
  assert_eq!(align_offset(1, BitUtil::SHORT_BYTES)?, 2);
  assert_eq!(align_offset(1, 1)?, 1);

  assert_eq!(align_offset(25, BitUtil::LONG_BYTES)?, 32);
  assert_eq!(align_offset(25, BitUtil::INT_BYTES)?, 28);
  assert_eq!(align_offset(25, BitUtil::SHORT_BYTES)?, 26);
  assert_eq!(align_offset(25, 1)?, 25);

  let val = 1 << 48;
  assert_eq!(align_offset(val - 1, BitUtil::LONG_BYTES)?, val);
  assert_eq!(align_offset(val - 1, BitUtil::INT_BYTES)?, val);
  assert_eq!(align_offset(val - 1, BitUtil::SHORT_BYTES)?, val);
  // A one-byte boundary leaves every offset unchanged.
  assert_eq!(align_offset(val - 1, 1)?, val - 1);

  // Single-byte alignment leaves even the largest offset unchanged.
  assert_eq!(align_offset(i64::MAX as usize, 1)?, i64::MAX as usize);
  Ok(())
}
#[test]
fn test_invalid_alignments() {
  assert_invalid_alignment(0);
  assert_invalid_alignment(6);
  assert_invalid_alignment(43);
  assert!(align_offset(usize::MAX, 2).is_err());
}

fn assert_invalid_alignment(size: usize) {
  let result = align_offset(1, size);
  assert!(result.is_err());
}
#[test]
fn test_output_alignment() -> Result<()> {
  let alignments = [
    BitUtil::LONG_BYTES,
    BitUtil::INT_BYTES,
    BitUtil::SHORT_BYTES,
    1usize,
  ];
  for alignment in alignments.iter() {
    run_test_output_alignment(*alignment)?;
  }
  Ok(())
}
pub fn run_test_output_alignment(alignment: usize) -> Result<()> {
  let mut random = random();
  let mut buffer = Vec::new();
  let mut out = OutputStreamIndexOutput::new("test", "test", &mut buffer, 8192)?;

  for _ in 0..(10 * random_multiplier()) {
    // Write a random number of bytes before aligning the file pointer.
    let length = random.random_range(0..32);
    let data = [0; 31];
    let data = &data[..length];
    out.write_bytes_with_len(data, length)?;

    let orig_pos = out.get_file_pointer()?;
    // Advance to the next boundary if necessary.
    let new_pos = out.align_file_pointer(alignment)?;

    assert_eq!(out.get_file_pointer()?, new_pos);
    assert_eq!(new_pos % alignment, 0, "not aligned");
    assert!(new_pos >= orig_pos, "newPos >= origPos");
    assert!(
      new_pos - orig_pos < alignment,
      "Too much added: newPos - origPos = {}",
      new_pos - orig_pos
    );
  }
  out.close()?;
  Ok(())
}
