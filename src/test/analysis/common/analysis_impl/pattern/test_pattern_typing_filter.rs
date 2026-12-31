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
use crate::analysis::common::analysis_impl::pattern::pattern_typing_filter::PatternTypingFilter;

use crate::analysis::common::analysis_impl::pattern::{
  Pattern, pattern_typing_filter::PatternTypingRule,
};
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents1;
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::token::with_range;
#[allow(dead_code)] // for quick search
struct TestPatternTypingFilter;

// Both spellings of 401k retain their text and receive the same type and flag bits.
#[test]
fn test_patterns() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    with_range(Some("One"), 0, 2)?,
    with_range(Some("401(k)"), 4, 9)?,
    with_range(Some("two"), 11, 13)?,
    with_range(Some("three"), 15, 19)?,
    with_range(Some("401k"), 21, 24)?,
  ]);
  let mut ts = PatternTypingFilter::new(
    ts,
    // Interpolate the digits and letter into the type, with or without parentheses.
    [PatternTypingRule::new(
      Pattern::compile(r"^(\d+)\(?([a-z])\)?$")?,
      2,
      "legal2_$1_$2",
    )],
  );
  assert_token_stream_contents1(
    &mut ts,
    &["One", "401(k)", "two", "three", "401k"],
    None,
    None,
    Some(&["word", "legal2_401_k", "word", "word", "legal2_401_k"]),
    None,
    None,
    None,
    None,
    None,
    false,
    None,
    Some(&[0, 2, 0, 0, 2]),
  )
}

// Both rules match 4-2. Only the earlier numeric rule should supply its type and flags.
#[test]
fn test_first_pattern_wins() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    with_range(Some("One"), 0, 2)?,
    with_range(Some("forty-two"), 11, 13)?,
    with_range(Some("4-2"), 15, 19)?,
  ]);
  // The numeric rule sets flags 6 (binary 110). The more general rule sets 2.
  let p1 = PatternTypingRule::new(Pattern::compile(r"^(\d+)-(\d+)$")?, 6, "$1_hnum_$2");
  let p2 = PatternTypingRule::new(Pattern::compile(r"^(\w+)-(\w+)$")?, 2, "$1_hword_$2");
  let mut ts = PatternTypingFilter::new(ts, [p1, p2]);
  assert_token_stream_contents1(
    &mut ts,
    &["One", "forty-two", "4-2"],
    None,
    None,
    Some(&["word", "forty_hword_two", "4_hnum_2"]),
    None,
    None,
    None,
    None,
    None,
    false,
    None,
    Some(&[0, 2, 6]),
  )
}
