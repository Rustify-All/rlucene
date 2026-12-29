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
use crate::core::util::close::{Closeable, CloseableRef};
use crate::test_framework::core::util::lucene_test_case::{
  is_night_mode, new_directory, new_directory_shared, random,
};
use rand::Rng;
use rand::RngExt;

use crate::core::store::IndexInput;
use crate::core::store::data_output::DataOutput;
use crate::core::store::directory::Directory;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::long_values::LongValues;
use crate::core::util::packed::PackedInts;
use crate::core::util::packed::direct_reader::DirectReader;
use crate::core::util::packed::direct_writer::{DirectWriter, bits_required};
use crate::test_framework::core::util::test_util::TestUtil;

#[allow(dead_code)] // for quick search
pub struct TestDirectPacked;

/// Checks a basic round trip through the direct packed writer and reader.
#[test]
fn test_simple() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let bits_per_value = bits_required(2)?;
  {
    let mut output =
      dir.create_output("foo", IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?)?;
    let mut writer = DirectWriter::get_instance(&mut output, 5, bits_per_value)?;
    writer.add(1)?;
    writer.add(0)?;
    writer.add(2)?;
    writer.add(1)?;
    writer.add(2)?;
    writer.finish()?;
    output.close()?;
  }
  let input = dir.open_input("foo", IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?)?;
  let slice = input.random_access_slice(0, input.length()?)?;
  let mut reader = DirectReader::get_instance_with_offset(Some(slice), bits_per_value, 0)?;
  assert_eq!(1, reader.get_mut(0)?);
  assert_eq!(0, reader.get_mut(1)?);
  assert_eq!(2, reader.get_mut(2)?);
  assert_eq!(1, reader.get_mut(3)?);
  assert_eq!(2, reader.get_mut(4)?);
  input.close()?;
  dir.close()?;
  Ok(())
}
/// test error is delivered if you add the wrong number of values.
#[test]
fn test_not_enough_values() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let bits_per_value = bits_required(2)?;
  {
    let mut output =
      dir.create_output("foo", IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?)?;
    let mut writer = DirectWriter::get_instance(&mut output, 5, bits_per_value)?;
    writer.add(1)?;
    writer.add(0)?;
    writer.add(2)?;
    writer.add(1)?;
    let err = writer.finish().unwrap_err();
    assert!(err.is_illegal_state_error());
    assert!(err.to_string().starts_with("Wrong number of values added"));
    output.close()?;
  }
  dir.close()?;
  Ok(())
}

#[test]
fn test_random() -> Result<()> {
  let mut random = random();
  let dir = new_directory(&mut random)?;
  for bpv in 1..=64 {
    do_test_bpv(&mut random, &dir, bpv, 0, false)?;
  }
  dir.close()?;
  Ok(())
}

#[test]
fn test_random_with_offset() -> Result<()> {
  let mut random = random();
  let dir = new_directory(&mut random)?;
  let offset = TestUtil::next_usize(&mut random, 1, 100);
  for bpv in 1..=64 {
    do_test_bpv(&mut random, &dir, bpv, offset, false)?;
  }
  dir.close()?;
  Ok(())
}

#[test]
fn test_random_merge() -> Result<()> {
  let mut random = random();
  let dir = new_directory(&mut random)?;
  for bpv in 1..=64 {
    do_test_bpv(&mut random, &dir, bpv, 0, true)?;
  }
  dir.close()?;
  Ok(())
}

#[test]
fn test_random_merge_with_offset() -> Result<()> {
  let mut random = random();
  let dir = new_directory(&mut random)?;
  let offset = TestUtil::next_usize(&mut random, 1, 100);
  for bpv in 1..=64 {
    do_test_bpv(&mut random, &dir, bpv, offset, true)?;
  }
  dir.close()?;
  Ok(())
}

fn do_test_bpv<R, D>(
  random: &mut R,
  directory: &D,
  bpv: i32,
  offset: usize,
  merge: bool,
) -> Result<()>
where
  R: Rng + ?Sized,
  D: Directory,
{
  let num_iters = if is_night_mode() { 100 } else { 10 };
  for i in 0..num_iters {
    let original = random_longs(random, bpv);
    let bits_required = if bpv == 64 {
      64
    } else {
      bits_required(1i64 << (bpv - 1))?
    };
    let name = format!("bpv{}_{}", bpv, i);
    {
      let mut output =
        directory.create_output(&name, IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?)?;
      for _ in 0..offset {
        output.write_byte(random.random())?;
      }
      let mut writer =
        DirectWriter::get_instance(&mut output, original.len() as i64, bits_required)?;
      for &val in &original {
        writer.add(val)?;
      }
      writer.finish()?;
      output.close()?;
    }

    let input = directory.open_input(&name, IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?)?;
    let slice = input.random_access_slice(0, input.length()?)?;
    let mut reader = if merge {
      DirectReader::get_merge_instance_with_base_offset(
        Some(slice),
        bits_required,
        offset,
        original.len(),
      )
    } else {
      DirectReader::get_instance_with_offset(Some(slice), bits_required, offset)?
    };
    for (j, &expected) in original.iter().enumerate() {
      assert_eq!(expected, reader.get_mut(j)?, "bpv={}", bpv);
    }
    input.close()?;
  }
  Ok(())
}

fn random_longs<R>(random: &mut R, bpv: i32) -> Vec<i64>
where
  R: Rng + ?Sized,
{
  let amount = random.random_range(0..5000);
  let max = PackedInts::max_value(bpv);
  (0..amount).map(|_| random.random_range(0..=max)).collect()
}
