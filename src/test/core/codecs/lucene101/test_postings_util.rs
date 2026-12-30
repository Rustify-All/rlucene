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
use crate::core::store::IO_CONTEXT_DEFAULT;

use crate::test_framework::core::util::lucene_test_case::{new_directory_shared, random};
use rand::Rng;
use rand::RngExt;

use crate::core::codecs::lucene101::for_util::ForUtil;
use crate::core::codecs::lucene101::postings_util::PostingsUtil;

use crate::core::store::directory::Directory;
use crate::core::util::error::lucene_error::Result;

// checks for bug described in https://github.com/apache/lucene/issues/13373
#[allow(dead_code)] // The overflow regression is exercised below.
struct TestPostingsUtil;
#[test]
fn test_integer_overflow() -> Result<()> {
  let mut random = random();
  // With fewer than four entries the first delta uses an ordinary VInt.
  let random_size1: usize = random.random_range(1..3);
  // At least four entries put the first delta in a group VInt.
  let random_size2: usize = random.random_range(4..=ForUtil::BLOCK_SIZE);
  do_test_integer_overflow(&mut random, random_size1)?;
  do_test_integer_overflow(&mut random, random_size2)?;
  Ok(())
}
fn do_test_integer_overflow<R>(random: &mut R, size: usize) -> Result<()>
where
  R: Rng + ?Sized,
{
  let mut doc_delta_buffer = vec![0i32; size];
  let freq_buffer = vec![0i32; size];

  // Shifting this delta left to make room for the frequency flag sets the sign bit. The
  // old encoding path overflowed here.
  let delta = 1 << 30;
  doc_delta_buffer[0] = delta;

  let dir = new_directory_shared(random)?;
  {
    let mut out = dir.create_output("test", IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?)?;
    PostingsUtil::write_vint_block(&mut out, &mut doc_delta_buffer, &freq_buffer, size, true)?;
  }

  let mut restored_docs = vec![0i32; size];
  let mut restored_freqs = vec![0i32; size];

  {
    let mut input = dir.open_input("test", IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?)?;
    PostingsUtil::read_vint_block(
      &mut input,
      &mut restored_docs,
      &mut restored_freqs,
      size,
      true,
      true,
    )?;
  }

  assert_eq!(delta, restored_docs[0]);
  Ok(())
}
