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
use crate::analysis::common::analysis_impl::charfilter::html_strip_char_filter_factory::HTMLStripCharFilterFactory;
use crate::core::analysis::char_filter_factory::CharFilterFactory;
use crate::core::analysis::reader::{ReaderEnum, StringReader};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::char_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents18;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestHTMLStripCharFilterFactory;

// Without markup, the offsets are the positions in the original 20-character string.
#[test]
fn test_nothing_changed() -> Result<()> {
  let text = "this is only a test.";
  let f = char_filter_factory(
    HTMLStripCharFilterFactory::new,
    &["escapedTags", "a, Title"],
  )?;
  let cs = f.create(ReaderEnum::from(StringReader::new(text)));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["this", "is", "only", "a", "test."],
    Some(&[0, 5, 8, 13, 15]),
    Some(&[4, 7, 12, 14, 20]),
    None,
    None,
  )
}

// Strip all tags. The first term starts after the opening tag at offset 3.
#[test]
fn test_no_escaped_tags() -> Result<()> {
  let text = "<u>this</u> is <b>only</b> a <I>test</I>.";
  let f = char_filter_factory(HTMLStripCharFilterFactory::new, &[])?;
  let cs = f.create(ReaderEnum::from(StringReader::new(text)));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["this", "is", "only", "a", "test."],
    Some(&[3, 12, 18, 27, 32]),
    Some(&[11, 14, 26, 28, 41]),
    None,
    None,
  )
}

// Escaping U and i keeps both tags, including their original case. Their tokens start at 0 and
// 29.
#[test]
fn test_escaped_tags() -> Result<()> {
  let text = "<u>this</u> is <b>only</b> a <I>test</I>.";
  let f = char_filter_factory(HTMLStripCharFilterFactory::new, &["escapedTags", "U i"])?;
  let cs = f.create(ReaderEnum::from(StringReader::new(text)));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["<u>this</u>", "is", "only", "a", "<I>test</I>."],
    Some(&[0, 12, 18, 27, 29]),
    Some(&[11, 14, 26, 28, 41]),
    None,
    None,
  )
}

// A list containing only separators behaves like an absent list.
#[test]
fn test_separator_only_escaped_tags() -> Result<()> {
  let text = "<u>this</u> is <b>only</b> a <I>test</I>.";
  let f = char_filter_factory(HTMLStripCharFilterFactory::new, &["escapedTags", ",, , "])?;
  let cs = f.create(ReaderEnum::from(StringReader::new(text)));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["this", "is", "only", "a", "test."],
    Some(&[3, 12, 18, 27, 32]),
    Some(&[11, 14, 26, 28, 41]),
    None,
    None,
  )
}

// An empty escape list also strips every tag and preserves the original offsets.
#[test]
fn test_empty_escaped_tags() -> Result<()> {
  let text = "<u>this</u> is <b>only</b> a <I>test</I>.";
  let f = char_filter_factory(HTMLStripCharFilterFactory::new, &["escapedTags", ""])?;
  let cs = f.create(ReaderEnum::from(StringReader::new(text)));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["this", "is", "only", "a", "test."],
    Some(&[3, 12, 18, 27, 32]),
    Some(&[11, 14, 26, 28, 41]),
    None,
    None,
  )
}

// Only the bold term keeps its tags. Its start moves back from 18 to 15.
#[test]
fn test_single_escaped_tag() -> Result<()> {
  let text = "<u>this</u> is <b>only</b> a <I>test</I>.";
  let f = char_filter_factory(
    HTMLStripCharFilterFactory::new,
    &["escapedTags", ", B\r\n\t"],
  )?;
  let cs = f.create(ReaderEnum::from(StringReader::new(text)));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(cs.into())?;
  assert_token_stream_contents18(
    &mut ts,
    &["this", "is", "<b>only</b>", "a", "test."],
    Some(&[3, 12, 15, 27, 32]),
    Some(&[11, 14, 26, 28, 41]),
    None,
    None,
  )
}

// Reject unknown factory arguments instead of silently ignoring them.
#[test]
fn test_bogus_arguments() {
  let e = char_filter_factory(HTMLStripCharFilterFactory::new, &["bogusArg", "bogusValue"])
    .err()
    .expect("invalid argument");
  assert!(matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(e.to_string().contains("Unknown parameters"));
}
