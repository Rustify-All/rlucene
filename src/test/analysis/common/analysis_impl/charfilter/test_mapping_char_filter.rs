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
use crate::analysis::common::analysis_impl::charfilter::{
  mapping_char_filter::MappingCharFilter,
  normalize_char_map::{Builder, NormalizeCharMap},
};
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::char_filter::CharFilter;
use crate::core::analysis::reader::{Reader, ReaderEnum, StringReader};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents18, check_analysis_consistency1, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{
  at_least_usize, random, random_multiplier,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestMappingCharFilter;

fn set_up() -> Result<NormalizeCharMap> {
  let mut builder = Builder::new();
  builder.add("aa", "a")?;
  builder.add("bbb", "b")?;
  builder.add("cccc", "cc")?;
  builder.add("h", "i")?;
  builder.add("j", "jj")?;
  builder.add("k", "kkk")?;
  builder.add("ll", "llll")?;
  builder.add("empty", "")?;
  // The non-BMP input occupies two UTF-16 units.
  builder.add("𝄢", "fclef")?;
  builder.add("！", "full-width-exclamation")?;
  builder.build()
}

fn assert_stream(
  cs: MappingCharFilter,
  expected: &[&str],
  start: &[i32],
  end: &[i32],
  final_offset: i32,
) -> Result<()> {
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    expected,
    Some(start),
    Some(end),
    None,
    Some(final_offset),
  )
}

#[test]
fn test_reader_reset() -> Result<()> {
  let mut cs = MappingCharFilter::new(set_up()?, StringReader::new("x"));
  let mut buf = ['\0'; 10];
  assert_eq!(1, cs.read_range(&mut buf, 0, 10)?);
  assert_eq!('x', buf[0]);
  assert_eq!(-1, cs.read_range(&mut buf, 0, 10)?);
  // Rewind after EOF and read the same input again.
  cs.reset()?;
  assert_eq!(1, cs.read_range(&mut buf, 0, 10)?);
  assert_eq!('x', buf[0]);
  Ok(())
}

#[test]
fn test_nothing_change() -> Result<()> {
  let cs = MappingCharFilter::new(set_up()?, StringReader::new("x").into());
  assert_stream(cs, &["x"], &[0], &[1], 1)
}

#[test]
fn test_1_to_1() -> Result<()> {
  let cs = MappingCharFilter::new(set_up()?, StringReader::new("h").into());
  assert_stream(cs, &["i"], &[0], &[1], 1)
}

#[test]
fn test_1_to_2() -> Result<()> {
  let cs = MappingCharFilter::new(set_up()?, StringReader::new("j").into());
  assert_stream(cs, &["jj"], &[0], &[1], 1)
}

#[test]
fn test_1_to_3() -> Result<()> {
  let cs = MappingCharFilter::new(set_up()?, StringReader::new("k").into());
  assert_stream(cs, &["kkk"], &[0], &[1], 1)
}

#[test]
fn test_2_to_4() -> Result<()> {
  let cs = MappingCharFilter::new(set_up()?, StringReader::new("ll").into());
  assert_stream(cs, &["llll"], &[0], &[2], 2)
}

#[test]
fn test_2_to_1() -> Result<()> {
  let cs = MappingCharFilter::new(set_up()?, StringReader::new("aa").into());
  assert_stream(cs, &["a"], &[0], &[2], 2)
}

#[test]
fn test_3_to_1() -> Result<()> {
  let cs = MappingCharFilter::new(set_up()?, StringReader::new("bbb").into());
  assert_stream(cs, &["b"], &[0], &[3], 3)
}

#[test]
fn test_4_to_2() -> Result<()> {
  let cs = MappingCharFilter::new(set_up()?, StringReader::new("cccc").into());
  assert_stream(cs, &["cc"], &[0], &[4], 4)
}

#[test]
fn test_5_to_0() -> Result<()> {
  let cs = MappingCharFilter::new(set_up()?, StringReader::new("empty").into());
  assert_stream(cs, &[], &[], &[], 5)
}

#[test]
fn test_non_bmp_char() -> Result<()> {
  let cs = MappingCharFilter::new(set_up()?, StringReader::new("𝄢").into());
  assert_stream(cs, &["fclef"], &[0], &[2], 2)
}

#[test]
fn test_full_width_char() -> Result<()> {
  let cs = MappingCharFilter::new(set_up()?, StringReader::new("！").into());
  assert_stream(cs, &["full-width-exclamation"], &[0], &[1], 1)
}

// The input “h i j k ll cccc bbb aa” becomes “i i jj kkk llll cc b a”. Even though individual
// terms expand or shrink, each offset pair spans the original term.
#[test]
fn test_token_stream() -> Result<()> {
  let text = "h i j k ll cccc bbb aa";
  let cs = MappingCharFilter::new(set_up()?, StringReader::new(text).into());
  assert_stream(
    cs,
    &["i", "i", "jj", "kkk", "llll", "cc", "b", "a"],
    &[0, 2, 4, 6, 8, 11, 16, 20],
    &[1, 3, 5, 7, 10, 15, 19, 22],
    text.len() as i32,
  )
}

// The first pass gives “aa llll i” and the second gives “a llllllll i”. Correct through both
// filters to recover the original ranges 0..4, 5..7 and 8..9.
#[test]
fn test_chained() -> Result<()> {
  let text = "aaaa ll h";
  let map = set_up()?;
  let first = MappingCharFilter::new(map.clone(), StringReader::new(text).into());
  let cs = MappingCharFilter::new(map, first.into());
  assert_stream(
    cs,
    &["a", "llllllll", "i"],
    &[0, 5, 8],
    &[4, 7, 9],
    text.len() as i32,
  )
}

struct MappingAnalyzer {
  stored_value: AnalyzerStoredValue,
  map: NormalizeCharMap,
}

impl MappingAnalyzer {
  fn new(map: NormalizeCharMap) -> Self {
    Self {
      stored_value: AnalyzerStoredValue::global(),
      map,
    }
  }
}
impl Analyzer for MappingAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    Ok(TokenStreamComponents::new(ts, None))
  }
  fn init_reader(&self, _field_name: &str, reader: ReaderEnum) -> ReaderEnum {
    MappingCharFilter::new(self.map.clone(), reader).into()
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(MappingAnalyzer);

#[test]
fn test_random() -> Result<()> {
  let a = Arc::new(MappingAnalyzer::new(set_up()?));
  check_random_data(&mut random(), &a, random_multiplier() * 1000, 20)?;
  Arc::into_inner(a).expect("released analyzer").close()
}

// LUCENE-3971 checks the final offset when the last character disappears.
#[test]
fn test_final_offset_special_case() -> Result<()> {
  let mut builder = Builder::new();
  builder.add("t", "")?;
  // This longer rule cannot match here, but forces lookahead past the final t.
  builder.add("tmakdbl", "c")?;
  let mut a = MappingAnalyzer::new(builder.build()?);
  check_analysis_consistency1(&mut random(), &a, false, "gzw f quaxot")?;
  a.close()
}

#[test]
fn test_random_maps() -> Result<()> {
  let mut rng = random();
  for _ in 0..at_least_usize(&mut rng, 3) {
    let a = Arc::new(MappingAnalyzer::new(random_map()?));
    check_random_data(&mut rng, &a, 100, 20)?;
    Arc::into_inner(a).expect("released analyzer").close()?;
  }
  Ok(())
}

fn random_map() -> Result<NormalizeCharMap> {
  let mut rng = random();
  let mut builder = Builder::new();
  let mut keys = HashSet::new();
  for _ in 0..rng.random_range(0..5) {
    let key = TestUtil::random_simple_string(&mut rng);
    // The builder rejects duplicate mapping keys.
    if !keys.contains(&key) && !key.is_empty() {
      builder.add(&key, &TestUtil::random_simple_string(&mut rng))?;
      keys.insert(key);
    }
  }
  builder.build()
}

#[test]
fn test_random_maps2() -> Result<()> {
  let mut rng = random();
  for _ in 0..at_least_usize(&mut rng, 3) {
    let end_letter = rng.random_range(b'b'..=b'z');
    let mut map = HashMap::new();
    let mut builder = Builder::new();
    let num_mappings = at_least_usize(&mut rng, 5);
    while map.len() < num_mappings {
      let key: String = (0..rng.random_range(0..=7))
        .map(|_| rng.random_range(b'a'..=end_letter) as char)
        .collect();
      // Keep the reference map and builder in sync by adding only new, nonempty keys.
      if !key.is_empty() && !map.contains_key(&key) {
        let value = TestUtil::random_simple_string(&mut rng);
        builder.add(&key, &value)?;
        map.insert(key, value);
      }
    }
    let char_map = builder.build()?;
    for _ in 0..100 {
      let limit = at_least_usize(&mut rng, 1000);
      let content: String = (0..rng.random_range(0..=limit))
        .map(|_| rng.random_range(b'a'..=end_letter) as char)
        .collect();
      // Build a slow reference result by checking every key at each input position.
      let mut output = String::new();
      // For every output character, record its original position. Both sides use ASCII here.
      let mut offsets = Vec::new();
      let mut cum_diff = 0;
      let mut char_idx = 0;
      while char_idx < content.len() {
        // Greedy: longer match wins.
        let best = map
          .iter()
          .filter(|(key, _)| content[char_idx..].starts_with(key.as_str()))
          .max_by_key(|(key, _)| key.len());
        if let Some((key, repl)) = best {
          // Replace the longest match and advance past the entire key.
          output.push_str(repl);
          // The shared prefix of the two lengths maps one-to-one. A contraction drops the
          // remaining input positions.
          let min_len = key.len().min(repl.len());
          for i in 0..min_len {
            offsets.push((output.len() - repl.len() + i) as i32 + cum_diff);
          }
          // Equal lengths leave the cumulative difference unchanged.
          cum_diff += key.len() as i32 - repl.len() as i32;
          char_idx += key.len();
          // Map all extra characters to a single input offset.
          for _ in key.len()..repl.len() {
            offsets.push(output.len() as i32 + cum_diff - 1);
          }
          assert_eq!(offsets.len(), output.len());
        } else {
          offsets.push(output.len() as i32 + cum_diff);
          output.push(content.as_bytes()[char_idx] as char);
          char_idx += 1;
        }
      }
      // Exercise the real filter with a random mix of single-character and bulk reads.
      let mut filter = MappingCharFilter::new(char_map.clone(), StringReader::new(content));
      let mut actual = String::new();
      let mut actual_offsets = Vec::new();
      loop {
        if rng.random() {
          let c = filter.read()?;
          if c == -1 {
            break;
          }
          actual.push(char::from_u32(c as u32).unwrap());
        } else {
          let len = rng.random_range(1..=100);
          let mut buf = vec!['\0'; len];
          let off = if len == 1 {
            0
          } else {
            rng.random_range(0..len - 1)
          };
          let count = filter.read_range(&mut buf, off, len - off)?;
          if count == -1 {
            break;
          }
          actual.extend(&buf[off..off + count as usize]);
        }
        // Occasionally collect corrections before the entire input has been read.
        if rng.random_range(0..10) == 7 {
          while actual_offsets.len() < actual.len() {
            actual_offsets.push(filter.correct_offset(actual_offsets.len() as i32));
          }
        }
      }
      // At EOF finish mapping any positions not yet checked.
      while actual_offsets.len() < actual.len() {
        actual_offsets.push(filter.correct_offset(actual_offsets.len() as i32));
      }
      // Compare both the text and its complete offset map with the reference.
      assert_eq!(output, actual);
      assert_eq!(offsets, actual_offsets);
    }
  }
  Ok(())
}
