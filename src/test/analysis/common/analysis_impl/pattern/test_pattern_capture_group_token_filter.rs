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
use crate::analysis::common::analysis_impl::pattern::pattern_capture_group_token_filter::PatternCaptureGroupTokenFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::pattern::Pattern;
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents18;
use crate::test_framework::core::analysis::base_token_stream_test_case::check_random_data;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;
#[allow(dead_code)] // for quick search
struct TestPatternCaptureGroupTokenFilter;

#[test]
fn test_no_pattern() -> Result<()> {
  test_patterns("foobarbaz", &[], &["foobarbaz"], &[0], &[9], &[1], false)?;
  test_patterns("foobarbaz", &[], &["foobarbaz"], &[0], &[9], &[1], true)?;
  test_patterns(
    "foo bar baz",
    &[],
    &["foo", "bar", "baz"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    false,
  )?;
  test_patterns(
    "foo bar baz",
    &[],
    &["foo", "bar", "baz"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    true,
  )?;
  Ok(())
}

#[test]
fn test_no_match() -> Result<()> {
  test_patterns(
    "foobarbaz",
    &["xx"],
    &["foobarbaz"],
    &[0],
    &[9],
    &[1],
    false,
  )?;
  test_patterns("foobarbaz", &["xx"], &["foobarbaz"], &[0], &[9], &[1], true)?;
  test_patterns(
    "foo bar baz",
    &["xx"],
    &["foo", "bar", "baz"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    false,
  )?;
  test_patterns(
    "foo bar baz",
    &["xx"],
    &["foo", "bar", "baz"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    true,
  )?;
  Ok(())
}

#[test]
fn test_no_capture() -> Result<()> {
  test_patterns(
    "foobarbaz",
    &[".."],
    &["foobarbaz"],
    &[0],
    &[9],
    &[1],
    false,
  )?;
  test_patterns("foobarbaz", &[".."], &["foobarbaz"], &[0], &[9], &[1], true)?;
  test_patterns(
    "foo bar baz",
    &[".."],
    &["foo", "bar", "baz"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    false,
  )?;
  test_patterns(
    "foo bar baz",
    &[".."],
    &["foo", "bar", "baz"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    true,
  )?;
  Ok(())
}

#[test]
fn test_empty_capture() -> Result<()> {
  test_patterns(
    "foobarbaz",
    &[".(y*)"],
    &["foobarbaz"],
    &[0],
    &[9],
    &[1],
    false,
  )?;
  test_patterns(
    "foobarbaz",
    &[".(y*)"],
    &["foobarbaz"],
    &[0],
    &[9],
    &[1],
    true,
  )?;
  test_patterns(
    "foo bar baz",
    &[".(y*)"],
    &["foo", "bar", "baz"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    false,
  )?;
  test_patterns(
    "foo bar baz",
    &[".(y*)"],
    &["foo", "bar", "baz"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    true,
  )?;
  Ok(())
}

#[test]
fn test_capture_all() -> Result<()> {
  test_patterns(
    "foobarbaz",
    &["(.+)"],
    &["foobarbaz"],
    &[0],
    &[9],
    &[1],
    false,
  )?;
  test_patterns(
    "foobarbaz",
    &["(.+)"],
    &["foobarbaz"],
    &[0],
    &[9],
    &[1],
    true,
  )?;
  test_patterns(
    "foo bar baz",
    &["(.+)"],
    &["foo", "bar", "baz"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    false,
  )?;
  test_patterns(
    "foo bar baz",
    &["(.+)"],
    &["foo", "bar", "baz"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    true,
  )?;
  Ok(())
}

#[test]
fn test_capture_start() -> Result<()> {
  test_patterns("foobarbaz", &["^(.)"], &["f"], &[0], &[9], &[1], false)?;
  test_patterns(
    "foobarbaz",
    &["^(.)"],
    &["foobarbaz", "f"],
    &[0, 0],
    &[9, 9],
    &[1, 0],
    true,
  )?;
  test_patterns(
    "foo bar baz",
    &["^(.)"],
    &["f", "b", "b"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    false,
  )?;
  test_patterns(
    "foo bar baz",
    &["^(.)"],
    &["foo", "f", "bar", "b", "baz", "b"],
    &[0, 0, 4, 4, 8, 8],
    &[3, 3, 7, 7, 11, 11],
    &[1, 0, 1, 0, 1, 0],
    true,
  )?;
  Ok(())
}

#[test]
fn test_capture_middle() -> Result<()> {
  test_patterns("foobarbaz", &["^.(.)."], &["o"], &[0], &[9], &[1], false)?;
  test_patterns(
    "foobarbaz",
    &["^.(.)."],
    &["foobarbaz", "o"],
    &[0, 0],
    &[9, 9],
    &[1, 0],
    true,
  )?;
  test_patterns(
    "foo bar baz",
    &["^.(.)."],
    &["o", "a", "a"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    false,
  )?;
  test_patterns(
    "foo bar baz",
    &["^.(.)."],
    &["foo", "o", "bar", "a", "baz", "a"],
    &[0, 0, 4, 4, 8, 8],
    &[3, 3, 7, 7, 11, 11],
    &[1, 0, 1, 0, 1, 0],
    true,
  )?;
  Ok(())
}

#[test]
fn test_capture_end() -> Result<()> {
  test_patterns("foobarbaz", &["(.)$"], &["z"], &[0], &[9], &[1], false)?;
  test_patterns(
    "foobarbaz",
    &["(.)$"],
    &["foobarbaz", "z"],
    &[0, 0],
    &[9, 9],
    &[1, 0],
    true,
  )?;
  test_patterns(
    "foo bar baz",
    &["(.)$"],
    &["o", "r", "z"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    false,
  )?;
  test_patterns(
    "foo bar baz",
    &["(.)$"],
    &["foo", "o", "bar", "r", "baz", "z"],
    &[0, 0, 4, 4, 8, 8],
    &[3, 3, 7, 7, 11, 11],
    &[1, 0, 1, 0, 1, 0],
    true,
  )?;
  Ok(())
}

#[test]
fn test_capture_start_middle() -> Result<()> {
  test_patterns(
    "foobarbaz",
    &["^(.)(.)"],
    &["f", "o"],
    &[0, 0],
    &[9, 9],
    &[1, 0],
    false,
  )?;
  test_patterns(
    "foobarbaz",
    &["^(.)(.)"],
    &["foobarbaz", "f", "o"],
    &[0, 0, 0],
    &[9, 9, 9],
    &[1, 0, 0],
    true,
  )?;
  test_patterns(
    "foo bar baz",
    &["^(.)(.)"],
    &["f", "o", "b", "a", "b", "a"],
    &[0, 0, 4, 4, 8, 8],
    &[3, 3, 7, 7, 11, 11],
    &[1, 0, 1, 0, 1, 0],
    false,
  )?;
  test_patterns(
    "foo bar baz",
    &["^(.)(.)"],
    &["foo", "f", "o", "bar", "b", "a", "baz", "b", "a"],
    &[0, 0, 0, 4, 4, 4, 8, 8, 8],
    &[3, 3, 3, 7, 7, 7, 11, 11, 11],
    &[1, 0, 0, 1, 0, 0, 1, 0, 0],
    true,
  )?;
  Ok(())
}

#[test]
fn test_capture_start_end() -> Result<()> {
  test_patterns(
    "foobarbaz",
    &["^(.).+(.)$"],
    &["f", "z"],
    &[0, 0],
    &[9, 9],
    &[1, 0],
    false,
  )?;
  test_patterns(
    "foobarbaz",
    &["^(.).+(.)$"],
    &["foobarbaz", "f", "z"],
    &[0, 0, 0],
    &[9, 9, 9],
    &[1, 0, 0],
    true,
  )?;
  test_patterns(
    "foo bar baz",
    &["^(.).+(.)$"],
    &["f", "o", "b", "r", "b", "z"],
    &[0, 0, 4, 4, 8, 8],
    &[3, 3, 7, 7, 11, 11],
    &[1, 0, 1, 0, 1, 0],
    false,
  )?;
  test_patterns(
    "foo bar baz",
    &["^(.).+(.)$"],
    &["foo", "f", "o", "bar", "b", "r", "baz", "b", "z"],
    &[0, 0, 0, 4, 4, 4, 8, 8, 8],
    &[3, 3, 3, 7, 7, 7, 11, 11, 11],
    &[1, 0, 0, 1, 0, 0, 1, 0, 0],
    true,
  )?;
  Ok(())
}

#[test]
fn test_capture_middle_end() -> Result<()> {
  test_patterns(
    "foobarbaz",
    &["(.)(.)$"],
    &["a", "z"],
    &[0, 0],
    &[9, 9],
    &[1, 0],
    false,
  )?;
  test_patterns(
    "foobarbaz",
    &["(.)(.)$"],
    &["foobarbaz", "a", "z"],
    &[0, 0, 0],
    &[9, 9, 9],
    &[1, 0, 0],
    true,
  )?;
  test_patterns(
    "foo bar baz",
    &["(.)(.)$"],
    &["o", "o", "a", "r", "a", "z"],
    &[0, 0, 4, 4, 8, 8],
    &[3, 3, 7, 7, 11, 11],
    &[1, 0, 1, 0, 1, 0],
    false,
  )?;
  test_patterns(
    "foo bar baz",
    &["(.)(.)$"],
    &["foo", "o", "o", "bar", "a", "r", "baz", "a", "z"],
    &[0, 0, 0, 4, 4, 4, 8, 8, 8],
    &[3, 3, 3, 7, 7, 7, 11, 11, 11],
    &[1, 0, 0, 1, 0, 0, 1, 0, 0],
    true,
  )?;
  Ok(())
}

#[test]
fn test_multi_capture_overlap() -> Result<()> {
  test_patterns(
    "foobarbaz",
    &["(.(.(.)))"],
    &["foo", "oo", "o", "bar", "ar", "r", "baz", "az", "z"],
    &[0, 0, 0, 0, 0, 0, 0, 0, 0],
    &[9, 9, 9, 9, 9, 9, 9, 9, 9],
    &[1, 0, 0, 0, 0, 0, 0, 0, 0],
    false,
  )?;
  test_patterns(
    "foobarbaz",
    &["(.(.(.)))"],
    &[
      "foobarbaz",
      "foo",
      "oo",
      "o",
      "bar",
      "ar",
      "r",
      "baz",
      "az",
      "z",
    ],
    &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    &[9, 9, 9, 9, 9, 9, 9, 9, 9, 9],
    &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    true,
  )?;
  test_patterns(
    "foo bar baz",
    &["(.(.(.)))"],
    &["foo", "oo", "o", "bar", "ar", "r", "baz", "az", "z"],
    &[0, 0, 0, 4, 4, 4, 8, 8, 8],
    &[3, 3, 3, 7, 7, 7, 11, 11, 11],
    &[1, 0, 0, 1, 0, 0, 1, 0, 0],
    false,
  )?;
  test_patterns(
    "foo bar baz",
    &["(.(.(.)))"],
    &["foo", "oo", "o", "bar", "ar", "r", "baz", "az", "z"],
    &[0, 0, 0, 4, 4, 4, 8, 8, 8],
    &[3, 3, 3, 7, 7, 7, 11, 11, 11],
    &[1, 0, 0, 1, 0, 0, 1, 0, 0],
    true,
  )?;
  Ok(())
}

#[test]
fn test_multi_pattern() -> Result<()> {
  test_patterns(
    "aaabbbaaa",
    &["(aaa)", "(bbb)", "(ccc)"],
    &["aaa", "bbb", "aaa"],
    &[0, 0, 0],
    &[9, 9, 9],
    &[1, 0, 0],
    false,
  )?;
  test_patterns(
    "aaabbbaaa",
    &["(aaa)", "(bbb)", "(ccc)"],
    &["aaabbbaaa", "aaa", "bbb", "aaa"],
    &[0, 0, 0, 0],
    &[9, 9, 9, 9],
    &[1, 0, 0, 0],
    true,
  )?;
  test_patterns(
    "aaa bbb aaa",
    &["(aaa)", "(bbb)", "(ccc)"],
    &["aaa", "bbb", "aaa"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    false,
  )?;
  test_patterns(
    "aaa bbb aaa",
    &["(aaa)", "(bbb)", "(ccc)"],
    &["aaa", "bbb", "aaa"],
    &[0, 4, 8],
    &[3, 7, 11],
    &[1, 1, 1],
    true,
  )?;
  Ok(())
}

#[test]
fn test_camel_case() -> Result<()> {
  test_patterns(
    "letsPartyLIKEits1999_dude",
    &[
      "([A-Z]{2,})",
      "(?<![A-Z])([A-Z][a-z]+)",
      "(?:^|\\b|(?<=[0-9_])|(?<=[A-Z]{2}))([a-z]+)",
      "([0-9]+)",
    ],
    &["lets", "Party", "LIKE", "its", "1999", "dude"],
    &[0, 0, 0, 0, 0, 0],
    &[25, 25, 25, 25, 25, 25],
    &[1, 0, 0, 0, 0, 0, 0],
    false,
  )?;
  test_patterns(
    "letsPartyLIKEits1999_dude",
    &[
      "([A-Z]{2,})",
      "(?<![A-Z])([A-Z][a-z]+)",
      "(?:^|\\b|(?<=[0-9_])|(?<=[A-Z]{2}))([a-z]+)",
      "([0-9]+)",
    ],
    &[
      "letsPartyLIKEits1999_dude",
      "lets",
      "Party",
      "LIKE",
      "its",
      "1999",
      "dude",
    ],
    &[0, 0, 0, 0, 0, 0, 0],
    &[25, 25, 25, 25, 25, 25, 25],
    &[1, 0, 0, 0, 0, 0, 0, 0],
    true,
  )?;
  Ok(())
}

struct CaptureAnalyzer {
  stored_value: AnalyzerStoredValue,
}
impl Analyzer for CaptureAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let stream = PatternCaptureGroupTokenFilter::new(
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false),
      false,
      [Pattern::compile("((..)(..))")?],
    );
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(stream)),
      None,
    ))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(CaptureAnalyzer);
#[test]
fn test_random_string() -> Result<()> {
  let a = Arc::new(CaptureAnalyzer {
    stored_value: AnalyzerStoredValue::global(),
  });
  check_random_data(&mut random(), &a, 1000 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()
}
fn test_patterns(
  input: &str,
  regexes: &[&str],
  tokens: &[&str],
  start_offsets: &[i32],
  end_offsets: &[i32],
  positions: &[i32],
  preserve_original: bool,
) -> Result<()> {
  let patterns = regexes
    .iter()
    .map(|expr| Pattern::compile(expr))
    .collect::<Result<Vec<_>>>()?;
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(input.into())?;
  let mut ts = PatternCaptureGroupTokenFilter::new(tokenizer, preserve_original, patterns);
  assert_token_stream_contents18(
    &mut ts,
    tokens,
    Some(start_offsets),
    Some(end_offsets),
    Some(positions),
    None,
  )
}
