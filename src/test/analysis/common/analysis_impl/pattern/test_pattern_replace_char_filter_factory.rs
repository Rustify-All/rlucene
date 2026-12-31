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
use crate::analysis::common::analysis_impl::pattern::pattern_replace_char_filter_factory::PatternReplaceCharFilterFactory;
use crate::core::analysis::char_filter_factory::CharFilterFactory;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::LuceneErrorKind;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::char_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, assert_token_stream_contents18,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
#[allow(dead_code)] // for quick search
struct TestPatternReplaceCharFilterFactory;

// No match leaves the original offsets of “this is test.” unchanged.
#[test]
fn test_nothing_change() -> Result<()> {
  let reader = char_filter_factory(
    PatternReplaceCharFilterFactory::new,
    &["pattern", "(aa)\\s+(bb)\\s+(cc)", "replacement", "$1$2$3"],
  )?
  .create(ReaderEnum::from("this is test."));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["this", "is", "test."],
    Some(&[0, 5, 8]),
    Some(&[4, 7, 13]),
    None,
    None,
  )
}

// Deleting all of “aa bb cc” leaves no tokens.
#[test]
fn test_replace_by_empty() -> Result<()> {
  let reader = char_filter_factory(
    PatternReplaceCharFilterFactory::new,
    &["pattern", "(aa)\\s+(bb)\\s+(cc)"],
  )?
  .create(ReaderEnum::from("aa bb cc"));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut ts, &[])
}

// Replacing the two spaces with hashes produces “aa#bb#cc” over the original range 0..8.
#[test]
fn test_1block1match_same_length() -> Result<()> {
  let reader = char_filter_factory(
    PatternReplaceCharFilterFactory::new,
    &["pattern", "(aa)\\s+(bb)\\s+(cc)", "replacement", "$1#$2#$3"],
  )?
  .create(ReaderEnum::from("aa bb cc"));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents18(&mut ts, &["aa#bb#cc"], Some(&[0]), Some(&[8]), None, None)
}

// Reject unknown factory arguments instead of silently ignoring them.
#[test]
fn test_bogus_arguments() -> Result<()> {
  let err = char_filter_factory(
    PatternReplaceCharFilterFactory::new,
    &["pattern", "something", "bogusArg", "bogusValue"],
  )
  .expect_err("bogus argument");
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(err.to_string().contains("Unknown parameters"));
  Ok(())
}

// Remove the escape backslash while keeping the captured character.
#[test]
fn test_unescape() -> Result<()> {
  let reader = char_filter_factory(
    PatternReplaceCharFilterFactory::new,
    &["pattern", "\\\\(.)", "replacement", "$1"],
  )?
  .create(ReaderEnum::from("aaa\\ bbb\\-ccc"));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["aaa", "bbb-ccc"],
    Some(&[0, 5]),
    Some(&[3, 13]),
    None,
    None,
  )?;
  // Restrict unescaping to characters outside the letter and digit classes.
  let reader = char_filter_factory(
    PatternReplaceCharFilterFactory::new,
    &[
      "pattern",
      "\\\\([^\\p{IsAlphabetic}\\p{Digit}])",
      "replacement",
      "$1",
    ],
  )?
  .create(ReaderEnum::from("a\\b\\0\\-c\\é\\ d"));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["a\\b\\0-c\\é", "d"],
    Some(&[0, 12]),
    Some(&[10, 13]),
    None,
    None,
  )
}
