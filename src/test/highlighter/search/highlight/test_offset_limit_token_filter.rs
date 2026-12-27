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
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::error::lucene_error::Result;
use crate::highlighter::search::highlight::offset_limit_token_filter::OffsetLimitTokenFilter;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, check_one_term,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{random, random_from_seed};
use rand::RngExt;

#[allow(dead_code)] // for quick search
struct TestOffsetLimitTokenFilter;

#[test]
fn test_filter() -> Result<()> {
  let mut random = random();
  // Disable MockTokenizer checks since we forcefully limit the stream and call
  // end() before the tokenizer's increment_token() returns false.
  let mut stream = MockTokenizer::with_default_max_token_length(
    random_from_seed(random.random()),
    WHITESPACE.clone(),
    false,
  );
  stream.set_reader("short toolong evenmuchlongertext a ab toolong foo".into())?;
  stream.set_enable_checks(false);
  let mut filter = OffsetLimitTokenFilter::new(stream, 10);
  assert_token_stream_contents12(&mut filter, &["short", "toolong"])?;

  let mut stream = MockTokenizer::with_default_max_token_length(
    random_from_seed(random.random()),
    WHITESPACE.clone(),
    false,
  );
  stream.set_reader("short toolong evenmuchlongertext a ab toolong foo".into())?;
  stream.set_enable_checks(false);
  let mut filter = OffsetLimitTokenFilter::new(stream, 12);
  assert_token_stream_contents12(&mut filter, &["short", "toolong"])?;

  let mut stream = MockTokenizer::with_default_max_token_length(
    random_from_seed(random.random()),
    WHITESPACE.clone(),
    false,
  );
  stream.set_reader("short toolong evenmuchlongertext a ab toolong foo".into())?;
  stream.set_enable_checks(false);
  let mut filter = OffsetLimitTokenFilter::new(stream, 30);
  assert_token_stream_contents12(&mut filter, &["short", "toolong", "evenmuchlongertext"])?;

  struct OffsetLimitAnalyzer {
    stored_value: AnalyzerStoredValue,
  }

  impl Analyzer for OffsetLimitAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let mut tokenizer = MockTokenizer::with_default_max_token_length(
        crate::test_framework::core::util::lucene_test_case::random(),
        WHITESPACE.clone(),
        false,
      );
      tokenizer.set_enable_checks(false);
      Ok(TokenStreamComponents::new(
        Box::new(OffsetLimitTokenFilter::new(tokenizer, 10))
          as Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>,
        None,
      ))
    }

    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }

  crate::impl_analyzer_close!(OffsetLimitAnalyzer);

  check_one_term(
    &mut random,
    &OffsetLimitAnalyzer {
      stored_value: AnalyzerStoredValue::global(),
    },
    "llenges",
    "llenges",
  )
}
