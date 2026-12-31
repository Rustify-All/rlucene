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
use crate::analysis::common::analysis_impl::miscellaneous::trim_filter::TrimFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{KEYWORD, MockTokenizer};
use crate::test_framework::core::analysis::{canned_token_stream::CannedTokenStream, token};
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::lucene_test_case::random_multiplier;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestTrimFilter;

#[test]
fn test_trim() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    token::with_range(Some(" a "), 1, 5)?,
    token::with_range(Some("b   "), 6, 10)?,
    token::with_range(Some("cCc"), 11, 15)?,
    token::with_range(Some("   "), 16, 20)?,
    token::with_range(Some(""), 21, 21)?,
  ]);
  let mut ts = TrimFilter::new(ts);
  assert_token_stream_contents12(&mut ts, &["a", "b", "cCc", "", ""])
}

#[test]
fn test_random_strings() -> Result<()> {
  struct TrimAnalyzer {
    stored_value: AnalyzerStoredValue,
  }

  impl Analyzer for TrimAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer =
        MockTokenizer::with_default_max_token_length(random(), KEYWORD.clone(), false);
      let filter = TrimFilter::new(tokenizer);
      let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(filter);
      Ok(TokenStreamComponents::new(stream, None))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }

  impl Closeable for TrimAnalyzer {
    fn close(&mut self) -> Result<()> {
      self.stored_value.close()
    }
  }
  let a = Arc::new(TrimAnalyzer {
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
      let filter = TrimFilter::new(tokenizer);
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
