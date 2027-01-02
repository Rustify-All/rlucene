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
use crate::analysis::common::analysis_impl::en::english_minimal_stem_filter::EnglishMinimalStemFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};

use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;

struct EnglishMinimalTestAnalyzer {
  stored: AnalyzerStoredValue,
  components: fn() -> Result<TokenStreamComponents>,
}
impl Analyzer for EnglishMinimalTestAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    (self.components)()
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored
  }
}
impl Closeable for EnglishMinimalTestAnalyzer {
  fn close(&mut self) -> Result<()> {
    self.stored.close()
  }
}

struct TestEnglishMinimalStemFilter {
  analyzer: Arc<EnglishMinimalTestAnalyzer>,
}
impl TestEnglishMinimalStemFilter {
  fn set_up() -> Self {
    let analyzer = Arc::new(EnglishMinimalTestAnalyzer {
      stored: AnalyzerStoredValue::new(),
      components: || {
        let t = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
        Ok(TokenStreamComponents::new(
          AnalyzerTokenStreams::Custom(Box::new(EnglishMinimalStemFilter::new(t))),
          None,
        ))
      },
    });
    Self { analyzer }
  }
  fn tear_down(self) -> Result<()> {
    Arc::into_inner(self.analyzer)
      .expect("released analyzer")
      .close()
  }
}

#[test]
fn test_examples() -> Result<()> {
  let test = TestEnglishMinimalStemFilter::set_up();
  check_one_term(&mut random(), test.analyzer.as_ref(), "queries", "query")?;
  check_one_term(&mut random(), test.analyzer.as_ref(), "phrases", "phrase")?;
  check_one_term(&mut random(), test.analyzer.as_ref(), "corpus", "corpus")?;
  check_one_term(&mut random(), test.analyzer.as_ref(), "stress", "stress")?;
  check_one_term(&mut random(), test.analyzer.as_ref(), "kings", "king")?;
  check_one_term(&mut random(), test.analyzer.as_ref(), "panels", "panel")?;
  check_one_term(
    &mut random(),
    test.analyzer.as_ref(),
    "aerodynamics",
    "aerodynamic",
  )?;
  check_one_term(
    &mut random(),
    test.analyzer.as_ref(),
    "congress",
    "congress",
  )?;
  check_one_term(&mut random(), test.analyzer.as_ref(), "serious", "serious")?;
  test.tear_down()
}

#[test]
fn test_random_strings() -> Result<()> {
  let test = TestEnglishMinimalStemFilter::set_up();
  check_random_data(&mut random(), &test.analyzer, 200 * random_multiplier(), 20)?;
  test.tear_down()
}

#[test]
fn test_empty_term() -> Result<()> {
  let test = TestEnglishMinimalStemFilter::set_up();
  let mut a = EnglishMinimalTestAnalyzer {
    stored: AnalyzerStoredValue::new(),
    components: || {
      let tokenizer = KeywordTokenizer::new()?;
      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(EnglishMinimalStemFilter::new(tokenizer))),
        None,
      ))
    },
  };
  check_one_term(&mut random(), &a, "", "")?;
  a.close()?;

  test.tear_down()
}
