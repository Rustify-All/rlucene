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
use crate::analysis::common::analysis_impl::miscellaneous::codepoint_count_filter_factory::CodepointCountFilterFactory;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents14;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestCodepointCountFilterFactory;

#[test]
fn test_position_increments() -> Result<()> {
  let reader = StringReader::new("foo foobar super-duper-trooper");
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(reader.into())?;

  let mut stream = token_filter_factory(
    CodepointCountFilterFactory::new,
    &[
      CodepointCountFilterFactory::MIN_KEY,
      "4",
      CodepointCountFilterFactory::MAX_KEY,
      "10",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents14(&mut stream, &["foobar"], Some(&[2]))?;

  Ok(())
}

#[test]
fn test_bogus_arguments() {
  let expected = token_filter_factory(
    CodepointCountFilterFactory::new,
    &[
      CodepointCountFilterFactory::MIN_KEY,
      "4",
      CodepointCountFilterFactory::MAX_KEY,
      "5",
      "bogusArg",
      "bogusValue",
    ],
  )
  .expect_err("invalid arguments");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(expected.to_string().contains("Unknown parameters"));
}

#[test]
fn test_invalid_arguments() -> Result<()> {
  let reader = StringReader::new("foo foobar super-duper-trooper");
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(reader.into())?;
  let expected = token_filter_factory(
    CodepointCountFilterFactory::new,
    &[
      CodepointCountFilterFactory::MIN_KEY,
      "5",
      CodepointCountFilterFactory::MAX_KEY,
      "4",
    ],
  )
  .map(|factory| factory.create(tokenizer))
  .err()
  .expect("invalid range");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(
    expected
      .to_string()
      .contains("maximum length must not be greater than minimum length")
  );
  Ok(())
}
