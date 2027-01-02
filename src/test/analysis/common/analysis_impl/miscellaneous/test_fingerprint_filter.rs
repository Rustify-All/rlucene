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
use crate::analysis::common::analysis_impl::miscellaneous::fingerprint_filter::DEFAULT_MAX_OUTPUT_TOKEN_SIZE;
use crate::analysis::common::analysis_impl::miscellaneous::fingerprint_filter::FingerprintFilter;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestFingerprintFilter;

// The repeated "B" contributes once, and the sorted terms share a single output token.
#[test]
fn test_dups_and_sorting() -> Result<()> {
  for consume_all in [true, false] {
    let mut tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    tokenizer.set_reader("B A B E".into())?;
    tokenizer.set_enable_checks(consume_all);
    let mut stream = FingerprintFilter::new(tokenizer);
    assert_token_stream_contents12(&mut stream, &["A B E"])?;
  }
  Ok(())
}

#[test]
fn test_all_dup_values() -> Result<()> {
  for consume_all in [true, false] {
    let mut tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    tokenizer.set_reader("B2 B2".into())?;
    tokenizer.set_enable_checks(consume_all);
    let mut stream = FingerprintFilter::new(tokenizer);
    assert_token_stream_contents12(&mut stream, &["B2"])?;
  }
  Ok(())
}

// An oversized fingerprint must produce no token, even if a prefix would fit.
#[test]
fn test_max_fingerprint_size() -> Result<()> {
  for consume_all in [true, false] {
    let mut tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    tokenizer.set_reader("B2 A1 C3 D4 E5 F6 G7 H1".into())?;
    tokenizer.set_enable_checks(consume_all);
    let mut stream = FingerprintFilter::with_options(tokenizer, 4, ' ');
    assert_token_stream_contents12(&mut stream, &[])?;
  }
  Ok(())
}

#[test]
fn test_custom_separator() -> Result<()> {
  for consume_all in [true, false] {
    let mut tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    tokenizer.set_reader("B2 A1 C3 B2".into())?;
    tokenizer.set_enable_checks(consume_all);
    let mut stream = FingerprintFilter::with_options(tokenizer, DEFAULT_MAX_OUTPUT_TOKEN_SIZE, '_');
    assert_token_stream_contents12(&mut stream, &["A1_B2_C3"])?;
  }
  Ok(())
}

#[test]
fn test_single_token() -> Result<()> {
  for consume_all in [true, false] {
    let mut tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    tokenizer.set_reader("A1".into())?;
    tokenizer.set_enable_checks(consume_all);
    let mut stream = FingerprintFilter::new(tokenizer);
    assert_token_stream_contents12(&mut stream, &["A1"])?;
  }
  Ok(())
}

// An empty stream has no fingerprint.
#[test]
fn test_empty() -> Result<()> {
  for consume_all in [true, false] {
    let mut tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    tokenizer.set_reader("".into())?;
    tokenizer.set_enable_checks(consume_all);
    let mut stream = FingerprintFilter::new(tokenizer);
    assert_token_stream_contents12(&mut stream, &[])?;
  }
  Ok(())
}
