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
use crate::analysis::common::analysis_impl::minhash::min_hash_filter::{
  FixedSizeTreeSet, LongPair, MIN_HASH_TYPE, MinHashFilter, get_bytes, is_less_than_unsigned,
  murmurhash3_x64_128,
};
use crate::analysis::common::analysis_impl::minhash::min_hash_filter_factory::MinHashFilterFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::automation::character_run_automaton::CharacterRunAutomaton;
use crate::core::util::automation::operations::Operations;
use crate::core::util::automation::reg_exp::RegExp;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents1, assert_token_stream_contents12,
};
use crate::test_framework::core::analysis::mock_tokenizer::MockTokenizer;
use crate::test_framework::core::util::lucene_test_case::{is_night_mode, random};
use rand::rngs::StdRng;
use std::collections::{HashMap, HashSet};

#[allow(dead_code)] // for quick search
struct TestMinHashFilter;

// Check the hash on integer input before exercising the token filter.
#[test]
fn test_int_hash() {
  let hash = murmurhash3_x64_128(&get_bytes(0), 0);
  assert_eq!(-3485513579396041028i64, hash.val1 as i64);
  assert_eq!(6383328099726337777, hash.val2);
}

#[test]
fn test_string_hash() {
  let bytes: Vec<_> = "woof woof woof woof woof"
    .encode_utf16()
    .flat_map(u16::to_le_bytes)
    .collect();
  let hash = murmurhash3_x64_128(&bytes, 0);
  assert_eq!(7638079586852243959, hash.val1);
  assert_eq!(4378804943379391304, hash.val2);
}

#[test]
fn test_simple_order() {
  let hash1 = LongPair { val1: 1, val2: 2 };
  let hash2 = LongPair { val1: 2, val2: 1 };
  assert!(hash1 > hash2);
}

#[test]
fn test_hash_order() {
  assert!(!is_less_than_unsigned(0, 0));
  assert!(is_less_than_unsigned(0, u64::MAX));
  assert!(is_less_than_unsigned(1, u64::MAX));
  assert!(is_less_than_unsigned(u64::MAX - 1, u64::MAX));
  assert!(is_less_than_unsigned(1, 2));
  assert!(is_less_than_unsigned(i64::MAX as u64, i64::MIN as u64));
  let mut min_set = FixedSizeTreeSet::new(500);
  let mut unadded = HashSet::new();
  for i in 0..100 {
    let hash = murmurhash3_x64_128(&get_bytes(i), 0);

    let peek = min_set.last().copied();
    if !min_set.add(hash) {
      unadded.insert(hash);
    } else if let Some(old) = peek
      && min_set.len() == 500
      && Some(&old) != min_set.last()
    {
      unadded.insert(old);
    }
  }
  assert_eq!(100, min_set.len());
  assert!(unadded.is_empty());
}

#[test]
fn test_collisions() {
  let mut collision_detection = HashSet::new();
  let mut min_set = FixedSizeTreeSet::new(500);
  let num_elements = if is_night_mode() { 1_000_000 } else { 10_000 };
  let mut unadded = HashSet::new();
  for i in 0..num_elements {
    let hash = murmurhash3_x64_128(&get_bytes(i), 0);
    collision_detection.insert(hash);
    let peek = min_set.last().copied();
    if !min_set.add(hash) {
      unadded.insert(hash);
    } else if let Some(old) = peek
      && min_set.len() == 500
      && Some(&old) != min_set.last()
    {
      unadded.insert(old);
    }
  }
  assert_eq!(num_elements as usize, collision_detection.len());
  assert_eq!(500, min_set.len());
  assert_eq!(num_elements as usize - 500, unadded.len());
  let mut last = None;
  while let Some(current) = min_set.poll_last() {
    if let Some(prev) = last {
      assert!(is_less_than(current, prev));
    }
    last = Some(current);
  }
}

#[test]
fn test_hash_not_repeated() {
  let mut min_set = FixedSizeTreeSet::new(500);
  let mut unadded = HashSet::new();
  for i in 0..10_000 {
    let hash = murmurhash3_x64_128(&get_bytes(i), 0);

    let peek = min_set.last().copied();
    if !min_set.add(hash) {
      unadded.insert(hash);
    } else if let Some(old) = peek
      && min_set.len() == 500
      && Some(&old) != min_set.last()
    {
      unadded.insert(old);
    }
  }
  assert_eq!(500, min_set.len());
  let mut last = None;
  while let Some(current) = min_set.poll_last() {
    if let Some(prev) = last {
      assert!(is_less_than(current, prev));
    }
    last = Some(current);
  }
}

#[test]
fn test_mock_shingle_tokenizer() -> Result<()> {
  let mut tokenizer =
    create_mock_shingle_tokenizer(5, "woof woof woof woof woof woof woof woof woof puff")?;
  assert_token_stream_contents12(
    &mut tokenizer,
    &["woof woof woof woof woof", "woof woof woof woof puff"],
  )
}

#[test]
fn test_token_stream_single_input() -> Result<()> {
  let hashes = ["℁팽徭聙↝ꇁ홱杯"];
  let mut ts = create_token_stream(5, "woof woof woof woof woof", 1, 1, 100, false)?;
  assert_token_stream_contents1(
    &mut ts,
    &hashes,
    Some(&[0]),
    Some(&[24]),
    Some(&[MIN_HASH_TYPE]),
    Some(&[1]),
    Some(&[1]),
    Some(24),
    Some(0),
    None,
    true,
    None,
    None,
  )?;
  let mut ts = create_token_stream(5, "woof woof woof woof woof", 2, 1, 1, false)?;
  let hash0 = String::from_utf16(&[0, 0, 8449, 54077, 64133, 32857, 8605, 41409]).unwrap();
  let hash1 = String::from_utf16(&[0, 1, 16887, 58164, 39536, 14926, 6529, 17276]).unwrap();
  assert_token_stream_contents1(
    &mut ts,
    &[&hash0, &hash1],
    Some(&[0, 0]),
    Some(&[24, 24]),
    Some(&[MIN_HASH_TYPE; 2]),
    Some(&[1, 0]),
    Some(&[1, 1]),
    Some(24),
    Some(0),
    None,
    true,
    None,
    None,
  )
}

#[test]
fn test_token_stream1() -> Result<()> {
  let second = [36347, 63457, 43013, 56843, 52284, 34231, 57934, 42302];
  let second_text = String::from_utf16_lossy(&second);
  let hashes = ["℁팽徭聙↝ꇁ홱杯", &second_text];
  let mut ts = create_token_stream(
    5,
    "woof woof woof woof woof woof woof woof woof puff",
    1,
    1,
    100,
    false,
  )?;
  assert_token_stream_contents1(
    &mut ts,
    &hashes,
    Some(&[0, 0]),
    Some(&[49, 49]),
    Some(&[MIN_HASH_TYPE; 2]),
    Some(&[1, 0]),
    Some(&[1, 1]),
    Some(49),
    Some(0),
    None,
    true,
    None,
    None,
  )?;
  // A raw hash can contain an unpaired surrogate. Check its exact code units as well.
  let mut ts = create_token_stream(
    5,
    "woof woof woof woof woof woof woof woof woof puff",
    1,
    1,
    100,
    false,
  )?;
  assert_eq!(&second, &get_tokens(&mut ts)?[1]);
  Ok(())
}

fn get_tokens(ts: &mut MinHashFilter<MockTokenizer<StdRng>>) -> Result<Vec<[u16; 8]>> {
  let mut tokens = Vec::new();
  ts.reset()?;
  while ts.increment_token()? {
    tokens.push(*ts.hash_units());
  }
  ts.end()?;
  ts.close()?;
  Ok(tokens)
}

#[test]
fn test_token_stream2() -> Result<()> {
  let mut ts = create_token_stream(
    5,
    "woof woof woof woof woof woof woof woof woof puff",
    100,
    1,
    1,
    false,
  )?;
  let tokens = get_tokens(&mut ts)?;
  ts.close()?;
  assert_eq!(100, tokens.len());

  Ok(())
}

#[test]
fn test_token_stream3() -> Result<()> {
  let mut ts = create_token_stream(
    5,
    "woof woof woof woof woof woof woof woof woof puff",
    10,
    1,
    10,
    false,
  )?;
  let tokens = get_tokens(&mut ts)?;
  ts.close()?;
  assert_eq!(20, tokens.len());

  Ok(())
}

#[test]
fn test_token_stream4() -> Result<()> {
  let mut ts = create_token_stream(
    5,
    "woof woof woof woof woof woof woof woof woof puff",
    10,
    10,
    1,
    false,
  )?;
  let tokens = get_tokens(&mut ts)?;
  ts.close()?;
  assert_eq!(20, tokens.len());
  let mut ts = create_token_stream(
    5,
    "woof woof woof woof woof woof woof woof woof puff",
    10,
    10,
    1,
    true,
  )?;
  let tokens = get_tokens(&mut ts)?;
  ts.close()?;
  assert_eq!(100, tokens.len());

  Ok(())
}

#[test]
fn test_token_stream5() -> Result<()> {
  let mut ts = create_token_stream(
    5,
    "woof woof woof woof woof woof woof woof woof puff",
    1,
    100,
    1,
    false,
  )?;
  let tokens = get_tokens(&mut ts)?;
  ts.close()?;
  assert_eq!(2, tokens.len());
  let mut ts = create_token_stream(
    5,
    "woof woof woof woof woof woof woof woof woof puff",
    1,
    100,
    1,
    true,
  )?;
  let tokens = get_tokens(&mut ts)?;
  ts.close()?;
  // Rotation fills all 100 buckets from just two distinct hashes.
  assert_eq!(100, tokens.len());
  let set: HashSet<_> = tokens.iter().collect();
  assert_eq!(2, set.len());
  let mut rolled = false;
  let first = tokens[0];
  let mut last = None;
  for current in tokens {
    if let Some(previous) = last {
      if !rolled {
        if current < previous {
          // At the wrap point the ordering may decrease only to the first hash.
          assert_eq!(first, current, "Incorrect hash order");
          rolled = true;
        }
      } else {
        assert_eq!(first, current, "Incorrect hash order");
      }
    }
    last = Some(current);
  }
  Ok(())
}

fn create_token_stream(
  shingle_size: i32,
  shingles: &str,
  hash_count: i32,
  bucket_count: i32,
  hash_set_size: i32,
  with_rotation: bool,
) -> Result<MinHashFilter<MockTokenizer<StdRng>>> {
  let tokenizer = create_mock_shingle_tokenizer(shingle_size, shingles)?;
  let mut args = HashMap::from([
    ("hashCount".to_owned(), hash_count.to_string()),
    ("bucketCount".to_owned(), bucket_count.to_string()),
    ("hashSetSize".to_owned(), hash_set_size.to_string()),
    ("withRotation".to_owned(), with_rotation.to_string()),
  ]);
  let factory = MinHashFilterFactory::new(&mut args)?;
  Ok(factory.create(tokenizer))
}

fn create_mock_shingle_tokenizer(
  shingle_size: i32,
  shingles: &str,
) -> Result<MockTokenizer<StdRng>> {
  let regex = format!("[^ \t\r\n]+([ \t\r\n]+[^ \t\r\n]+){{{}}}", shingle_size - 1);
  let automaton = CharacterRunAutomaton::new(
    Operations::determinize(
      &RegExp::from_string(&regex)?.to_automaton()?,
      Operations::DEFAULT_DETERMINIZE_WORK_LIMIT,
    )?
    .into_owned(),
  )?;
  let mut tokenizer = MockTokenizer::with_default_max_token_length(random(), automaton, true);
  tokenizer.set_enable_checks(true);
  tokenizer.set_reader(shingles.into())?;
  Ok(tokenizer)
}

fn is_less_than(hash1: LongPair, hash2: LongPair) -> bool {
  is_less_than_unsigned(hash1.val2, hash2.val2)
    || (hash1.val2 == hash2.val2 && is_less_than_unsigned(hash1.val1, hash2.val1))
}
