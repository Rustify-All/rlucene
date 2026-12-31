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
use crate::analysis::common::analysis_impl::pattern::pattern_replace_filter::PatternReplaceFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::pattern::Pattern;
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::check_random_data;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, check_one_term,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;
#[allow(dead_code)] // for quick search
struct TestPatternReplaceFilter;

#[test]
fn test_replace_all() -> Result<()> {
  let input = "aabfooaabfooabfoob ab caaaaaaaaab";
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(input.into())?;
  let mut ts = PatternReplaceFilter::new(tokenizer, Pattern::compile("a*b")?, Some("-"), true);
  assert_token_stream_contents12(&mut ts, &["-foo-foo-foo-", "-", "c-"])
}

#[test]
fn test_replace_first() -> Result<()> {
  let input = "aabfooaabfooabfoob ab caaaaaaaaab";
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(input.into())?;
  let mut ts = PatternReplaceFilter::new(tokenizer, Pattern::compile("a*b")?, Some("-"), false);
  assert_token_stream_contents12(&mut ts, &["-fooaabfooabfoob", "-", "c-"])
}

#[test]
fn test_strip_first() -> Result<()> {
  let input = "aabfooaabfooabfoob ab caaaaaaaaab";
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(input.into())?;
  let mut ts = PatternReplaceFilter::new(tokenizer, Pattern::compile("a*b")?, None, false);
  assert_token_stream_contents12(&mut ts, &["fooaabfooabfoob", "", "c"])
}

#[test]
fn test_strip_all() -> Result<()> {
  let input = "aabfooaabfooabfoob ab caaaaaaaaab";
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(input.into())?;
  let mut ts = PatternReplaceFilter::new(tokenizer, Pattern::compile("a*b")?, None, true);
  assert_token_stream_contents12(&mut ts, &["foofoofoo", "", "c"])
}

#[test]
fn test_replace_all_with_back_ref() -> Result<()> {
  let input = "aabfooaabfooabfoob ab caaaaaaaaab";
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(input.into())?;
  let mut ts =
    PatternReplaceFilter::new(tokenizer, Pattern::compile("(a*)b")?, Some("$1\\$"), true);
  assert_token_stream_contents12(&mut ts, &["aa$fooaa$fooa$foo$", "a$", "caaaaaaaaa$"])
}

struct ReplaceAnalyzer {
  stored_value: AnalyzerStoredValue,
  all: bool,
}
impl Analyzer for ReplaceAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let stream = PatternReplaceFilter::new(
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false),
      Pattern::compile("a")?,
      Some("b"),
      self.all,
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
crate::impl_analyzer_close!(ReplaceAnalyzer);
// Exercise per-token replacement with random input.
#[test]
fn test_random_strings() -> Result<()> {
  for all in [false, true] {
    let a = Arc::new(ReplaceAnalyzer {
      stored_value: AnalyzerStoredValue::global(),
      all,
    });
    check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
    Arc::into_inner(a).expect("released analyzer").close()?;
  }
  Ok(())
}

struct EmptyAnalyzer {
  stored_value: AnalyzerStoredValue,
}
impl Analyzer for EmptyAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let stream = PatternReplaceFilter::new(
      KeywordTokenizer::new()?,
      Pattern::compile("a")?,
      Some("b"),
      true,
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
crate::impl_analyzer_close!(EmptyAnalyzer);
#[test]
fn test_empty_term() -> Result<()> {
  let mut a = EmptyAnalyzer {
    stored_value: AnalyzerStoredValue::global(),
  };
  check_one_term(&mut random(), &a, "", "")?;
  a.close()
}
