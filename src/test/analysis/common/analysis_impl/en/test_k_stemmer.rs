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
use crate::analysis::common::analysis_impl::en::k_stem_filter::KStemFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::analysis::vocabulary_assert::VocabularyAssert;
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;

struct KStemTestAnalyzer {
  stored: AnalyzerStoredValue,
  components: fn() -> Result<TokenStreamComponents>,
}
impl Analyzer for KStemTestAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    (self.components)()
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored
  }
}
impl Closeable for KStemTestAnalyzer {
  fn close(&mut self) -> Result<()> {
    self.stored.close()
  }
}

struct TestKStemmer {
  a: Arc<KStemTestAnalyzer>,
}
impl TestKStemmer {
  fn set_up() -> Self {
    let a = Arc::new(KStemTestAnalyzer {
      stored: AnalyzerStoredValue::new(),
      components: || {
        let t = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), true);
        Ok(TokenStreamComponents::new(
          AnalyzerTokenStreams::Custom(Box::new(KStemFilter::new(t))),
          None,
        ))
      },
    });
    Self { a }
  }
  fn tear_down(self) -> Result<()> {
    Arc::into_inner(self.a).expect("released analyzer").close()
  }
}

#[test]
fn test_random_strings() -> Result<()> {
  let test = TestKStemmer::set_up();
  check_random_data(&mut random(), &test.a, 200 * random_multiplier(), 20)?;
  test.tear_down()
}

#[test]
fn test_vocabulary() -> Result<()> {
  let test = TestKStemmer::set_up();
  VocabularyAssert::assert_vocabulary_pairs_zip(
    test.a.as_ref(),
    include_bytes!("kstemTestData.zip"),
    "kstem_examples.txt",
  )?;
  test.tear_down()
}

#[test]
fn test_empty_term() -> Result<()> {
  let test = TestKStemmer::set_up();
  let mut a = KStemTestAnalyzer {
    stored: AnalyzerStoredValue::new(),
    components: || {
      let tokenizer = KeywordTokenizer::new()?;
      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(KStemFilter::new(tokenizer))),
        None,
      ))
    },
  };
  check_one_term(&mut random(), &a, "", "")?;
  a.close()?;

  test.tear_down()
}

#[test]
#[ignore = "Sample map creation code."]
fn test_create_map() {}
