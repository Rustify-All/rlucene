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
use crate::analysis::common::analysis_impl::miscellaneous::limit_token_offset_filter::LimitTokenOffsetFilter;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestLimitTokenOffsetFilter;

#[test]
fn test() -> Result<()> {
  for consume_all in [true, false] {
    let mut tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    tokenizer.set_reader("A1 B2 C3 D4 E5 F6".into())?;
    tokenizer.set_enable_checks(consume_all);
    // A limit of 3 distinguishes the start offset from the end offset.
    let mut stream = LimitTokenOffsetFilter::with_consume_all_tokens(tokenizer, 3, consume_all)?;
    assert_token_stream_contents12(&mut stream, &["A1", "B2"])?;
  }
  Ok(())
}

#[test]
fn test_illegal_arguments() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("A1 B2 C3 D4 E5 F6".into())?;
  let error = LimitTokenOffsetFilter::new(tokenizer, -1)
    .err()
    .expect("illegal arguments");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}
