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
use crate::analysis::common::analysis_impl::pattern::pattern_replace_char_filter::PatternReplaceCharFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::char_filter::CharFilter;
use crate::core::analysis::pattern::Pattern;
use crate::core::analysis::reader::{Reader, ReaderEnum, StringReader};
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, assert_token_stream_contents18, check_random_data_with_options,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use crate::test_framework::core::util::test_util::TestUtil;
use std::sync::Arc;
#[allow(dead_code)] // for quick search
struct TestPatternReplaceCharFilter;

#[test]
fn test_failing_dot() -> Result<()> {
  check_output("A. .B.", "\\.[\\s]*", ".", "A..B.", "A..B.")?;
  Ok(())
}

#[test]
fn test_longer_replacement() -> Result<()> {
  check_output(
    "XXabcZZabcYY",
    "abc",
    "abcde",
    "XXabcdeZZabcdeYY",
    "XXabcccZZabcccYY",
  )?;
  check_output(
    "XXabcabcYY",
    "abc",
    "abcde",
    "XXabcdeabcdeYY",
    "XXabcccabcccYY",
  )?;
  check_output("abcabcYY", "abc", "abcde", "abcdeabcdeYY", "abcccabcccYY")?;
  // An insertion at offset zero has no preceding input character. Clamping negative offsets to
  // zero gives Y for each inserted character instead of a dash.
  check_output("YY", "^", "abcde", "abcdeYY", "YYYYYYY")?;
  check_output("YY", "$", "abcde", "YYabcde", "YYYYYYY")?;
  check_output("XYZ", ".", "abc", "abcabcabc", "XXXYYYZZZ")?;
  check_output("XYZ", ".", "$0abc", "XabcYabcZabc", "XXXXYYYYZZZZ")?;
  Ok(())
}

#[test]
fn test_shorter_replacement() -> Result<()> {
  check_output("XXabcZZabcYY", "abc", "xy", "XXxyZZxyYY", "XXabZZabYY")?;
  check_output("XXabcabcYY", "abc", "xy", "XXxyxyYY", "XXababYY")?;
  check_output("abcabcYY", "abc", "xy", "xyxyYY", "ababYY")?;
  check_output("abcabcYY", "abc", "", "YY", "YY")?;
  check_output("YYabcabc", "abc", "", "YY", "YY")?;
  Ok(())
}
fn check_output(
  input: &str,
  expression: &str,
  replacement: &str,
  expected_output: &str,
  expected_index_matched_output: &str,
) -> Result<()> {
  let mut cs =
    PatternReplaceCharFilter::new(pattern(expression)?, replacement, StringReader::new(input));
  let mut output = String::new();
  loop {
    let ch = cs.read()?;
    if ch <= 0 {
      break;
    }
    output.push(char::from_u32(ch as u32).unwrap());
  }
  let mut index_matched = String::new();
  // For these ASCII cases reconstruct the input character at each corrected output position.
  for i in 0..output.encode_utf16().count() {
    let pos = cs.correct_offset(i as i32);
    index_matched.push(if pos < 0 {
      '-'
    } else {
      input.as_bytes()[pos as usize] as char
    });
  }
  assert_eq!(expected_output, output);
  assert_eq!(expected_index_matched_output, index_matched);
  Ok(())
}
// No match leaves the original offsets of “this is test.” unchanged.
#[test]
fn test_nothing_change() -> Result<()> {
  const BLOCK: &str = "this is test.";
  let cs = PatternReplaceCharFilter::new(
    pattern("(aa)\\s+(bb)\\s+(cc)")?,
    "$1$2$3",
    ReaderEnum::from(BLOCK),
  );
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["this", "is", "test."],
    Some(&[0, 5, 8]),
    Some(&[4, 7, 13]),
    None,
    Some(BLOCK.len() as i32),
  )
}

// Deleting all of “aa bb cc” leaves no tokens.
#[test]
fn test_replace_by_empty() -> Result<()> {
  const BLOCK: &str = "aa bb cc";
  let cs = PatternReplaceCharFilter::new(
    pattern("(aa)\\s+(bb)\\s+(cc)")?,
    "",
    ReaderEnum::from(BLOCK),
  );
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents12(&mut ts, &[])
}

// Replacing the two spaces with hashes produces “aa#bb#cc” over the original range 0..8.
#[test]
fn test_1block1match_same_length() -> Result<()> {
  const BLOCK: &str = "aa bb cc";
  let cs = PatternReplaceCharFilter::new(
    pattern("(aa)\\s+(bb)\\s+(cc)")?,
    "$1#$2#$3",
    ReaderEnum::from(BLOCK),
  );
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["aa#bb#cc"],
    Some(&[0]),
    Some(&[8]),
    None,
    Some(BLOCK.len() as i32),
  )
}

// The expanded “aa##bb###cc” must still map to the first eight input characters. The following
// “dd” keeps its original offsets.
#[test]
fn test_1block1match_longer() -> Result<()> {
  const BLOCK: &str = "aa bb cc dd";
  let cs = PatternReplaceCharFilter::new(
    pattern("(aa)\\s+(bb)\\s+(cc)")?,
    "$1##$2###$3",
    ReaderEnum::from(BLOCK),
  );
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["aa##bb###cc", "dd"],
    Some(&[0, 9]),
    Some(&[8, 11]),
    None,
    Some(BLOCK.len() as i32),
  )
}

// Both doubled terms map back to the original single letters at positions 1 and 4.
#[test]
fn test_1block2match_longer() -> Result<()> {
  const BLOCK: &str = " a  a";
  let cs = PatternReplaceCharFilter::new(pattern("a")?, "aa", ReaderEnum::from(BLOCK));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["aa", "aa"],
    Some(&[1, 4]),
    Some(&[2, 5]),
    None,
    Some(BLOCK.len() as i32),
  )
}

// The shorter “aa#bb” consumes the entire match through “cc”. The following “dd” must still map
// to the original input.
#[test]
fn test_1block1match_shorter() -> Result<()> {
  const BLOCK: &str = "aa  bb   cc dd";
  let cs = PatternReplaceCharFilter::new(
    pattern("(aa)\\s+(bb)\\s+(cc)")?,
    "$1#$2",
    ReaderEnum::from(BLOCK),
  );
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["aa#bb", "dd"],
    Some(&[0, 12]),
    Some(&[11, 14]),
    None,
    Some(BLOCK.len() as i32),
  )
}

// The first match expands single spaces and the last contracts triple spaces. Apply both
// corrections across the unmatched middle.
#[test]
fn test_1block_multi_matches() -> Result<()> {
  const BLOCK: &str = "  aa bb cc --- aa bb aa   bb   cc";
  let cs = PatternReplaceCharFilter::new(
    pattern("(aa)\\s+(bb)\\s+(cc)")?,
    "$1  $2  $3",
    ReaderEnum::from(BLOCK),
  );
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["aa", "bb", "cc", "---", "aa", "bb", "aa", "bb", "cc"],
    Some(&[2, 6, 9, 11, 15, 18, 21, 25, 29]),
    Some(&[4, 8, 10, 14, 17, 20, 23, 27, 33]),
    None,
    Some(BLOCK.len() as i32),
  )
}

// Change each whitespace run between aa and bb to two hashes. The intervening “aa. bb” must pass
// through unchanged.
#[test]
fn test_2blocks_multi_matches() -> Result<()> {
  const BLOCK: &str = "  aa bb cc --- aa bb aa. bb aa   bb cc";
  let cs =
    PatternReplaceCharFilter::new(pattern("(aa)\\s+(bb)")?, "$1##$2", ReaderEnum::from(BLOCK));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["aa##bb", "cc", "---", "aa##bb", "aa.", "bb", "aa##bb", "cc"],
    Some(&[2, 8, 11, 15, 21, 25, 28, 36]),
    Some(&[7, 10, 14, 20, 24, 27, 35, 38]),
    None,
    Some(BLOCK.len() as i32),
  )
}

// Expand each a, then contract bb and ccc in separate filters. Check every term against offsets
// in the original input.
#[test]
fn test_chain() -> Result<()> {
  const BLOCK: &str = " a bb - ccc . --- bb a . ccc ccc bb";
  let cs = PatternReplaceCharFilter::new(pattern("a")?, "aa", ReaderEnum::from(BLOCK));
  let cs = PatternReplaceCharFilter::new(pattern("bb")?, "b", ReaderEnum::from(cs));
  let cs = PatternReplaceCharFilter::new(pattern("ccc")?, "c", ReaderEnum::from(cs));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &[
      "aa", "b", "-", "c", ".", "---", "b", "aa", ".", "c", "c", "b",
    ],
    Some(&[1, 3, 6, 8, 12, 14, 18, 21, 23, 25, 29, 33]),
    Some(&[2, 5, 7, 11, 13, 17, 20, 22, 24, 28, 32, 35]),
    None,
    Some(BLOCK.len() as i32),
  )
}
fn pattern(p: &str) -> Result<Pattern> {
  Pattern::compile(p)
}
// The nested repetition in this Lucene example can cause exponential backtracking in a
// backtracking regex engine. Keep the demonstration out of the normal suite.
#[test]
#[ignore = "Ignored by Lucene"]
fn test_nasty_pattern() -> Result<()> {
  let p = pattern("(c.+)*xy")?;
  let input = "[;<!--aecbbaa--><    febcfdc fbb = \"fbeeebff\" fc = dd   >\\';<eefceceaa e= babae\" eacbaff =\"fcfaccacd\" = bcced>>><  bccaafe edb = ecfccdff\"   <?</script><    edbd ebbcd=\"faacfcc\" aeca= bedbc ceeaac =adeafde aadccdaf = \"afcc ffda=aafbe &#x16921ed5\"1843785582']";
  for i in 0..input.len() {
    let mut from = 0;
    let _ = p.find(&input[..i], &mut from)?;
  }
  Ok(())
}

struct PatternAnalyzer {
  stored_value: AnalyzerStoredValue,
  pattern: Pattern,
  replacement: String,
}
impl Analyzer for PatternAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let stream = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(stream)),
      None,
    ))
  }
  fn init_reader(&self, _field_name: &str, reader: ReaderEnum) -> ReaderEnum {
    PatternReplaceCharFilter::new(self.pattern.clone(), self.replacement.as_str(), reader).into()
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(PatternAnalyzer);
// Exercise random patterns and replacements on short inputs.
#[test]
fn test_random_strings() -> Result<()> {
  let mut rng = random();
  for _ in 0..5 {
    let pattern = TestUtil::random_pattern(&mut rng);
    let replacement = TestUtil::random_simple_string(&mut rng);
    let a = Arc::new(PatternAnalyzer {
      stored_value: AnalyzerStoredValue::global(),
      pattern,
      replacement,
    });
    // Use simple ASCII input and keep it short. Some patterns require exponential backtracking.
    check_random_data_with_options(&mut rng, &a, 50 * random_multiplier(), 30, true, true)?;
    Arc::into_inner(a).expect("released analyzer").close()?;
  }
  Ok(())
}
