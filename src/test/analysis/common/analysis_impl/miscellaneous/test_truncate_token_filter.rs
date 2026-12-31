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
use crate::analysis::common::analysis_impl::miscellaneous::truncate_token_filter::TruncateTokenFilter;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestTruncateTokenFilter;

#[test]
fn test_truncating() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("abcdefg 1234567 ABCDEFG abcde abc 12345 123".into())?;
  let mut stream = TruncateTokenFilter::new(tokenizer, 5)?;
  assert_token_stream_contents12(
    &mut stream,
    &["abcde", "12345", "ABCDE", "abcde", "abc", "12345", "123"],
  )
}

#[test]
fn test_non_positive_length() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("length must be a positive number".into())?;
  let err = TruncateTokenFilter::new(tokenizer, -48)
    .err()
    .expect("negative length");
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}
