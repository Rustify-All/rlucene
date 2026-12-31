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
use crate::analysis::common::analysis_impl::miscellaneous::codepoint_count_filter::CodepointCountFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents14;
use crate::test_framework::core::analysis::base_token_stream_test_case::check_one_term;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::test_util::TestUtil;

#[allow(dead_code)] // for quick search
struct TestCodepointCountFilter;

#[test]
fn test_filter_with_pos_incr() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("short toolong evenmuchlongertext a ab toolong foo".into())?;
  let mut filter = CodepointCountFilter::new(tokenizer, 2, 6)?;
  assert_token_stream_contents14(&mut filter, &["short", "ab", "foo"], Some(&[1, 4, 2]))
}

#[test]
fn test_empty_term() -> Result<()> {
  struct EmptyTermAnalyzer {
    stored_value: AnalyzerStoredValue,
  }

  impl Analyzer for EmptyTermAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer = KeywordTokenizer::new()?;
      let filter = CodepointCountFilter::new(tokenizer, 0, 5)?;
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

#[test]
fn test_random_strings() -> Result<()> {
  let mut rng = random();
  for _ in 0..10_000 {
    let text = TestUtil::random_unicode_string_with_len(&mut rng, 100);
    let mut min = TestUtil::next_int(&mut rng, 0, 100);
    let mut max = TestUtil::next_int(&mut rng, 0, 100);
    let count = text.chars().count() as i32;
    if min > max {
      std::mem::swap(&mut min, &mut max);
    }
    let expected = count >= min && count <= max;
    let mut tokenizer = KeywordTokenizer::new()?;
    tokenizer.set_reader(text.as_str().into())?;
    let mut stream = CodepointCountFilter::new(tokenizer, min, max)?;
    stream.reset()?;
    assert_eq!(expected, stream.increment_token()?);
    stream.end()?;
    stream.close()?;
  }
  Ok(())
}

#[test]
fn test_illegal_arguments() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("accept only valid arguments".into())?;
  let error = CodepointCountFilter::new(tokenizer, 4, 1)
    .err()
    .expect("illegal arguments");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}
