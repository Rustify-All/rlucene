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
use crate::analysis::common::analysis_impl::miscellaneous::remove_duplicates_token_filter_factory::RemoveDuplicatesTokenFilterFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::token::{Token, with_range};

#[allow(dead_code)] // for quick search
struct TestRemoveDuplicatesTokenFilterFactory;

fn tok(pos: i32, t: &str, start: i32, end: i32) -> Result<Token> {
  let mut tok = with_range(Some(t), start, end)?;
  tok.set_position_increment(pos)?;
  Ok(tok)
}

fn test_dups(expected: &str, tokens: Vec<Token>) -> Result<()> {
  let stream = CannedTokenStream::new(tokens);
  let mut stream =
    token_filter_factory(RemoveDuplicatesTokenFilterFactory::new, &[])?.create(stream);
  // Java split("\\s") keeps internal empty terms and drops trailing ones.
  let mut terms: Vec<_> = expected
    .split([' ', '\t', '\n', '\u{b}', '\u{c}', '\r'])
    .collect();
  if !expected.is_empty() {
    while terms.last() == Some(&"") {
      terms.pop();
    }
  }
  assert_token_stream_contents12(&mut stream, &terms)
}

// Both copies of "B" occupy one position despite their different offsets. "C" and "D" share
// offsets and a position, but their terms differ, so both survive.
#[test]
fn test_simple_dups() -> Result<()> {
  test_dups(
    "A B C D E",
    vec![
      tok(1, "A", 0, 4)?,
      tok(1, "B", 5, 10)?,
      tok(0, "B", 11, 15)?,
      tok(1, "C", 16, 20)?,
      tok(0, "D", 16, 20)?,
      tok(1, "E", 21, 25)?,
    ],
  )
}

/// The factory reports unknown parameters as an invalid-argument error.
#[test]
fn test_bogus_arguments() -> Result<()> {
  let error = token_filter_factory(
    RemoveDuplicatesTokenFilterFactory::new,
    &["bogusArg", "bogusValue"],
  )
  .expect_err("invalid arguments");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(error.to_string().contains("Unknown parameters"), "{error}");
  Ok(())
}
