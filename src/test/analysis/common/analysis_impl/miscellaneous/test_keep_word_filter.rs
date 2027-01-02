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
use crate::analysis::common::analysis_impl::miscellaneous::keep_word_filter::KeepWordFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents14, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::lucene_test_case::random_multiplier;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestKeepWordFilter;

// Only case-insensitive lookup keeps "BBB". Skipped words before each match still count toward
// its position increment.
#[test]
fn test_stop_and_go() -> Result<()> {
  let input = "xxx yyy aaa zzz BBB ccc ddd EEE";
  for ignore_case in [true, false] {
    let mut words = CharArraySet::new(ignore_case);
    words.add_str("aaa");
    words.add_str("bbb");
    let mut tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    tokenizer.set_reader(input.into())?;
    let mut stream = KeepWordFilter::new(tokenizer, words);
    if ignore_case {
      assert_token_stream_contents14(&mut stream, &["aaa", "BBB"], Some(&[3, 2]))?;
    } else {
      assert_token_stream_contents14(&mut stream, &["aaa"], Some(&[3]))?;
    }
  }
  Ok(())
}

// Check token stream invariants even when the keep set rejects most of the random input.
#[test]
fn test_random_strings() -> Result<()> {
  struct KeepAnalyzer {
    stored_value: AnalyzerStoredValue,
  }

  impl Analyzer for KeepAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer =
        MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
      let mut words = CharArraySet::new(true);
      words.add_str("a");
      words.add_str("b");
      let filter = KeepWordFilter::new(tokenizer, words);
      let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(filter);
      Ok(TokenStreamComponents::new(stream, None))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }

  impl Closeable for KeepAnalyzer {
    fn close(&mut self) -> Result<()> {
      self.stored_value.close()
    }
  }
  let a = Arc::new(KeepAnalyzer {
    stored_value: AnalyzerStoredValue::new(),
  });
  check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()
}
