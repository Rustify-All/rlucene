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
use crate::analysis::common::analysis_impl::miscellaneous::limit_token_count_filter_factory::LimitTokenCountFilterFactory;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestLimitTokenCountFilterFactory;

#[test]
fn test() -> Result<()> {
  for consume_all in [true, false] {
    let reader = StringReader::new("A1 B2 C3 D4 E5 F6");
    let mut tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    tokenizer.set_reader(reader.into())?;
    tokenizer.set_enable_checks(consume_all);
    let mut stream = token_filter_factory(
      LimitTokenCountFilterFactory::new,
      &[
        LimitTokenCountFilterFactory::MAX_TOKEN_COUNT_KEY,
        "3",
        LimitTokenCountFilterFactory::CONSUME_ALL_TOKENS_KEY,
        &consume_all.to_string(),
      ],
    )?
    .create(tokenizer);
    assert_token_stream_contents12(&mut stream, &["A1", "B2", "C3"])?;
  }
  Ok(())
}

#[test]
fn test_required() {
  let expected =
    token_filter_factory(LimitTokenCountFilterFactory::new, &[]).expect_err("invalid arguments");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(
    expected
      .to_string()
      .find(LimitTokenCountFilterFactory::MAX_TOKEN_COUNT_KEY)
      .is_some_and(|index| index > 0)
  );
}

#[test]
fn test_bogus_arguments() {
  let expected = token_filter_factory(
    LimitTokenCountFilterFactory::new,
    &[
      LimitTokenCountFilterFactory::MAX_TOKEN_COUNT_KEY,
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
