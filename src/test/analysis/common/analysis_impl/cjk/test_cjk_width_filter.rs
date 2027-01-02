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
use super::CJKTestAnalyzer;
use crate::analysis::common::analysis_impl::cjk::cjk_width_filter::CJKWidthFilter;
use crate::analysis::common::analysis_impl::core::keyword_tokenizer::KeywordTokenizer;
use crate::core::analysis::analyzer::{Analyzer, TokenStreamComponents};
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to6, assert_analyzes_to9, check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestCJKWidthFilter;

fn set_up() -> impl Analyzer {
  CJKTestAnalyzer::new(|| {
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(CJKWidthFilter::new(
        MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false),
      ))),
      None,
    ))
  })
}

fn tear_down<A: Analyzer>(mut analyzer: A) -> Result<()> {
  analyzer.close()
}

#[test]
fn test_full_width_ascii() -> Result<()> {
  let analyzer = set_up();
  assert_analyzes_to9(
    &mut random(),
    &analyzer,
    "Ｔｅｓｔ １２３４",
    &["Test", "1234"],
    Some(&[0, 5]),
    Some(&[4, 9]),
  )?;
  tear_down(analyzer)
}

#[test]
fn test_half_width_kana() -> Result<()> {
  let analyzer = set_up();
  assert_analyzes_to6(&mut random(), &analyzer, "ｶﾀｶﾅ", &["カタカナ"])?;
  assert_analyzes_to6(&mut random(), &analyzer, "ｳﾞｨｯﾂ", &["ヴィッツ"])?;
  assert_analyzes_to6(&mut random(), &analyzer, "ﾊﾟﾅｿﾆｯｸ", &["パナソニック"])?;
  tear_down(analyzer)
}

#[test]
fn test_random_data() -> Result<()> {
  let analyzer = set_up();
  let analyzer = Arc::new(analyzer);
  check_random_data(&mut random(), &analyzer, 200 * random_multiplier(), 20)?;
  tear_down(Arc::into_inner(analyzer).expect("released analyzer"))
}

#[test]
fn test_empty_term() -> Result<()> {
  let analyzer = set_up();
  let mut a = CJKTestAnalyzer::new(|| {
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(CJKWidthFilter::new(KeywordTokenizer::new()?))),
      None,
    ))
  });
  check_one_term(&mut random(), &a, "", "")?;
  a.close()?;
  tear_down(analyzer)
}
