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
use crate::analysis::common::analysis_impl::miscellaneous::hyphenated_words_filter::HyphenatedWordsFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::lucene_test_case::random_multiplier;
use std::sync::Arc;

use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents1;

#[allow(dead_code)] // for quick search
struct TestHyphenatedWordsFilter;

// Join fragments split across whitespace while preserving hyphens inside a word.
#[test]
fn test_hyphenated_words() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(
    "ecologi-\r\ncal devel-\r\n\r\nop compre-\thensive-hands-on and ecologi-\ncal".into(),
  )?;
  let mut ts = HyphenatedWordsFilter::new(tokenizer);
  assert_token_stream_contents12(
    &mut ts,
    &[
      "ecological",
      "develop",
      "comprehensive-hands-on",
      "and",
      "ecological",
    ],
  )
}

// At end of input, restore the trailing hyphen because there is no next fragment to join.
#[test]
fn test_hyphen_at_end() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer
    .set_reader("ecologi-\r\ncal devel-\r\n\r\nop compre-\thensive-hands-on and ecology-".into())?;
  let mut ts = HyphenatedWordsFilter::new(tokenizer);
  assert_token_stream_contents12(
    &mut ts,
    &[
      "ecological",
      "develop",
      "comprehensive-hands-on",
      "and",
      "ecology-",
    ],
  )
}

// A joined term spans the start of the first fragment through the end of the last, including the
// intervening whitespace.
#[test]
fn test_offsets() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("abc- def geh 1234- 5678-".into())?;
  let mut ts = HyphenatedWordsFilter::new(tokenizer);
  assert_token_stream_contents1(
    &mut ts,
    &["abcdef", "geh", "12345678-"],
    Some(&[0, 9, 13]),
    Some(&[8, 12, 24]),
    None,
    None,
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )
}
// Exercise the buffering and final flush on random input.
#[test]
fn test_random_string() -> Result<()> {
  struct HyphenatedWordsAnalyzer {
    stored_value: AnalyzerStoredValue,
  }

  impl Analyzer for HyphenatedWordsAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer =
        MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
      let filter = HyphenatedWordsFilter::new(tokenizer);
      let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(filter);
      Ok(TokenStreamComponents::new(stream, None))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }

  impl Closeable for HyphenatedWordsAnalyzer {
    fn close(&mut self) -> Result<()> {
      self.stored_value.close()
    }
  }
  let a = Arc::new(HyphenatedWordsAnalyzer {
    stored_value: AnalyzerStoredValue::new(),
  });
  check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()
}

#[test]
fn test_empty_term() -> Result<()> {
  struct EmptyTermAnalyzer {
    stored_value: AnalyzerStoredValue,
  }

  impl Analyzer for EmptyTermAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer = KeywordTokenizer::new()?;
      let filter = HyphenatedWordsFilter::new(tokenizer);
      let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(filter);
      Ok(TokenStreamComponents::new(stream, None))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }

  impl Closeable for EmptyTermAnalyzer {
    fn close(&mut self) -> Result<()> {
      self.stored_value.close()
    }
  }
  let mut a = EmptyTermAnalyzer {
    stored_value: AnalyzerStoredValue::new(),
  };
  check_one_term(&mut random(), &a, "", "")?;
  a.close()
}
