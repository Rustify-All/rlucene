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
use crate::analysis::common::analysis_impl::core::keyword_tokenizer::KeywordTokenizer;
use crate::analysis::common::analysis_impl::reverse::reverse_string_filter::{
  ReverseStringFilter, reverse, reverse_range,
};
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestReverseStringFilter;

// Reverse each term independently, including lengths one through four.
#[test]
fn test_filter() -> Result<()> {
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader("Do have a nice day".into())?;
  let mut filter = ReverseStringFilter::new(stream);
  assert_token_stream_contents12(&mut filter, &["oD", "evah", "a", "ecin", "yad"])
}

// Check the same lengths with a marker prefixed to each reversed term.
#[test]
fn test_filter_with_mark() -> Result<()> {
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader("Do have a nice day".into())?;
  let mut filter = ReverseStringFilter::with_marker(stream, '\u{0001}');
  assert_token_stream_contents12(
    &mut filter,
    &[
      "\u{0001}oD",
      "\u{0001}evah",
      "\u{0001}a",
      "\u{0001}ecin",
      "\u{0001}yad",
    ],
  )
}

#[test]
fn test_reverse_string() {
  assert_eq!("A", reverse("A"));
  assert_eq!("BA", reverse("AB"));
  assert_eq!("CBA", reverse("ABC"));
}

#[test]
fn test_reverse_char() {
  let mut buffer: Vec<u16> = "ABCDEF".encode_utf16().collect();
  reverse_range(&mut buffer, 2, 3);
  assert_eq!("ABEDCF", String::from_utf16(&buffer).unwrap());
}

// Place the supplementary character last, next to last, first, second and in the middle.
#[test]
fn test_reverse_supplementary() {
  assert_eq!("𩬅艱鍟䇹愯瀛", reverse("瀛愯䇹鍟艱𩬅"));
  assert_eq!("a𩬅艱鍟䇹愯瀛", reverse("瀛愯䇹鍟艱𩬅a"));
  assert_eq!("fedcba𩬅", reverse("𩬅abcdef"));
  assert_eq!("fedcba𩬅z", reverse("z𩬅abcdef"));
  assert_eq!("gfe𩬅dcba", reverse("abcd𩬅efg"));
}

// Repeat those five positions inside a UTF-16 range. The three units before the range must remain
// untouched and the surrogate pair must stay together.
#[test]
fn test_reverse_supplementary_char() {
  let mut buffer: Vec<u16> = "abc瀛愯䇹鍟艱𩬅".encode_utf16().collect();
  reverse_range(&mut buffer, 3, 7);
  assert_eq!("abc𩬅艱鍟䇹愯瀛", String::from_utf16(&buffer).unwrap());
  let mut buffer: Vec<u16> = "abc瀛愯䇹鍟艱𩬅d".encode_utf16().collect();
  reverse_range(&mut buffer, 3, 8);
  assert_eq!("abcd𩬅艱鍟䇹愯瀛", String::from_utf16(&buffer).unwrap());
  let mut buffer: Vec<u16> = "abc𩬅瀛愯䇹鍟艱".encode_utf16().collect();
  reverse_range(&mut buffer, 3, 7);
  assert_eq!("abc艱鍟䇹愯瀛𩬅", String::from_utf16(&buffer).unwrap());
  let mut buffer: Vec<u16> = "abcd𩬅瀛愯䇹鍟艱".encode_utf16().collect();
  reverse_range(&mut buffer, 3, 8);
  assert_eq!("abc艱鍟䇹愯瀛𩬅d", String::from_utf16(&buffer).unwrap());
  let mut buffer: Vec<u16> = "abc瀛愯𩬅def".encode_utf16().collect();
  reverse_range(&mut buffer, 3, 7);
  assert_eq!("abcfed𩬅愯瀛", String::from_utf16(&buffer).unwrap());
}

// Exercise reversal on random Unicode terms.
#[test]
fn test_random_strings() -> Result<()> {
  struct ReverseAnalyzer {
    stored_value: AnalyzerStoredValue,
  }
  impl Analyzer for ReverseAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer =
        MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(ReverseStringFilter::new(tokenizer))),
        None,
      ))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }
  crate::impl_analyzer_close!(ReverseAnalyzer);
  let a = Arc::new(ReverseAnalyzer {
    stored_value: AnalyzerStoredValue::global(),
  });
  check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()
}

#[test]
fn test_empty_term() -> Result<()> {
  struct EmptyAnalyzer {
    stored_value: AnalyzerStoredValue,
  }
  impl Analyzer for EmptyAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer = KeywordTokenizer::new()?;
      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(ReverseStringFilter::new(tokenizer))),
        None,
      ))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }
  crate::impl_analyzer_close!(EmptyAnalyzer);
  let mut a = EmptyAnalyzer {
    stored_value: AnalyzerStoredValue::global(),
  };
  check_one_term(&mut random(), &a, "", "")?;
  a.close()
}
