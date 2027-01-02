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
use crate::analysis::common::analysis_impl::miscellaneous::fingerprint_filter_factory::FingerprintFilterFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestFingerprintFilterFactory;

// The separator goes between the sorted, distinct terms, including when the input repeats "A1".
#[test]
fn test() -> Result<()> {
  for consume_all in [true, false] {
    let mut tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    tokenizer.set_reader("A1 B2 A1 D4 C3".into())?;
    tokenizer.set_enable_checks(consume_all);
    let mut stream = token_filter_factory(
      FingerprintFilterFactory::new,
      &[
        FingerprintFilterFactory::MAX_OUTPUT_TOKEN_SIZE_KEY,
        "256",
        FingerprintFilterFactory::SEPARATOR_KEY,
        "_",
      ],
    )?
    .create(tokenizer);
    assert_token_stream_contents12(&mut stream, &["A1_B2_C3_D4"])?;
  }
  Ok(())
}
// All fingerprint settings have defaults.
#[test]
fn test_required() -> Result<()> {
  token_filter_factory(FingerprintFilterFactory::new, &[])?;
  Ok(())
}
#[test]
fn test_bogus_arguments() -> Result<()> {
  let error = token_filter_factory(
    FingerprintFilterFactory::new,
    &[
      FingerprintFilterFactory::MAX_OUTPUT_TOKEN_SIZE_KEY,
      "3",
      "bogusArg",
      "bogusValue",
    ],
  )
  .expect_err("invalid arguments");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(error.to_string().contains("Unknown parameters"), "{error}");
  Ok(())
}
