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
use crate::analysis::common::analysis_impl::miscellaneous::limit_token_position_filter_factory::LimitTokenPositionFilterFactory;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::analysis::{canned_token_stream::CannedTokenStream, token};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestLimitTokenPositionFilterFactory;

#[test]
fn test_max_position1() -> Result<()> {
  for consume_all in [true, false] {
    let reader = StringReader::new("A1 B2 C3 D4 E5 F6");
    let mut tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    tokenizer.set_reader(reader.into())?;
    tokenizer.set_enable_checks(consume_all);
    let mut stream = token_filter_factory(
      LimitTokenPositionFilterFactory::new,
      &[
        LimitTokenPositionFilterFactory::MAX_TOKEN_POSITION_KEY,
        "1",
        LimitTokenPositionFilterFactory::CONSUME_ALL_TOKENS_KEY,
        &consume_all.to_string(),
      ],
    )?
    .create(tokenizer);
    assert_token_stream_contents12(&mut stream, &["A1"])?;
  }
  Ok(())
}

#[test]
fn test_missing_param() {
  let expected =
    token_filter_factory(LimitTokenPositionFilterFactory::new, &[]).expect_err("invalid arguments");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(
    expected
      .to_string()
      .find(LimitTokenPositionFilterFactory::MAX_TOKEN_POSITION_KEY)
      .is_some_and(|index| index > 0)
  );
}

#[test]
fn test_max_position1_with_shingles() -> Result<()> {
  for consume_all in [true, false] {
    // ShingleFilter output for "one two three four five", sizes 2..=3 with unigrams.
    let stream = CannedTokenStream::with_offset_pos_inc(
      23,
      0,
      vec![
        token::with_pos_inc("one", 1, 0, 3)?,
        token::with_pos_inc("one two", 0, 0, 7)?,
        token::with_pos_inc("one two three", 0, 0, 13)?,
        token::with_pos_inc("two", 1, 4, 7)?,
        token::with_pos_inc("two three", 0, 4, 13)?,
        token::with_pos_inc("two three four", 0, 4, 18)?,
        token::with_pos_inc("three", 1, 8, 13)?,
        token::with_pos_inc("three four", 0, 8, 18)?,
        token::with_pos_inc("three four five", 0, 8, 23)?,
        token::with_pos_inc("four", 1, 14, 18)?,
        token::with_pos_inc("four five", 0, 14, 23)?,
        token::with_pos_inc("five", 1, 19, 23)?,
      ],
    );
    let mut stream = token_filter_factory(
      LimitTokenPositionFilterFactory::new,
      &[
        LimitTokenPositionFilterFactory::MAX_TOKEN_POSITION_KEY,
        "1",
        LimitTokenPositionFilterFactory::CONSUME_ALL_TOKENS_KEY,
        &consume_all.to_string(),
      ],
    )?
    .create(stream);
    assert_token_stream_contents12(&mut stream, &["one", "one two", "one two three"])?;
  }
  Ok(())
}

#[test]
fn test_bogus_arguments() {
  let expected = token_filter_factory(
    LimitTokenPositionFilterFactory::new,
    &[
      LimitTokenPositionFilterFactory::MAX_TOKEN_POSITION_KEY,
      "3",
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
