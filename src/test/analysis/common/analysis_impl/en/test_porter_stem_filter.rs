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
use crate::analysis::common::analysis_impl::en::porter_stem_filter::PorterStemFilter;
use crate::analysis::common::analysis_impl::miscellaneous::set_keyword_marker_filter::SetKeywordMarkerFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{KEYWORD, MockTokenizer, WHITESPACE};
use crate::test_framework::core::analysis::vocabulary_assert::VocabularyAssert;
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;

struct PorterTestAnalyzer {
  stored: AnalyzerStoredValue,
  components: fn() -> Result<TokenStreamComponents>,
}
impl Analyzer for PorterTestAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    (self.components)()
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored
  }
}
impl Closeable for PorterTestAnalyzer {
  fn close(&mut self) -> Result<()> {
    self.stored.close()
  }
}

struct TestPorterStemFilter {
  a: Arc<PorterTestAnalyzer>,
}
impl TestPorterStemFilter {
  fn set_up() -> Self {
    let a = Arc::new(PorterTestAnalyzer {
      stored: AnalyzerStoredValue::new(),
      components: || {
        let t = MockTokenizer::with_default_max_token_length(random(), KEYWORD.clone(), false);
        Ok(TokenStreamComponents::new(
          AnalyzerTokenStreams::Custom(Box::new(PorterStemFilter::new(t))),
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
// Compare each word in Martin Porter's voc.txt with the stem on the same line in output.txt.
#[test]
fn test_porter_stem_filter() -> Result<()> {
  let test = TestPorterStemFilter::set_up();
  VocabularyAssert::assert_vocabulary_zip(
    test.a.as_ref(),
    include_bytes!("porterTestData.zip"),
    "voc.txt",
    "output.txt",
  )?;
  test.tear_down()
}
// Only "yourselves" is marked as a keyword. The next term must still be stemmed.
#[test]
fn test_with_keyword_attribute() -> Result<()> {
  let test = TestPorterStemFilter::set_up();
  let mut set = CharArraySet::new(true);
  set.add_str("yourselves");
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("yourselves yours".into())?;
  let mut filter = PorterStemFilter::new(SetKeywordMarkerFilter::new(tokenizer, set));
  assert_token_stream_contents12(&mut filter, &["yourselves", "your"])?;
  test.tear_down()
}
// Exercise the stemmer on randomly generated text and check the token stream invariants.
#[test]
fn test_random_strings() -> Result<()> {
  let test = TestPorterStemFilter::set_up();
  check_random_data(&mut random(), &test.a, 200 * random_multiplier(), 20)?;
  test.tear_down()
}
// A keyword tokenizer can supply a single empty term to the stemmer.
#[test]
fn test_empty_term() -> Result<()> {
  let test = TestPorterStemFilter::set_up();
  let mut a = PorterTestAnalyzer {
    stored: AnalyzerStoredValue::new(),
    components: || {
      let tokenizer = KeywordTokenizer::new()?;
      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(PorterStemFilter::new(tokenizer))),
        None,
      ))
    },
  };
  check_one_term(&mut random(), &a, "", "")?;
  a.close()?;
  test.tear_down()
}
