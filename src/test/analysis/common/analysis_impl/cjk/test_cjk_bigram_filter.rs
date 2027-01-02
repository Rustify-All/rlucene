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
use crate::analysis::common::analysis_impl::cjk::cjk_bigram_filter::CJKBigramFilter;
use crate::analysis::common::analysis_impl::cjk::cjk_bigram_filter::HAN;
use crate::core::analysis::analyzer::{Analyzer, TokenStreamComponents};
use crate::core::analysis::standard::standard_tokenizer::StandardTokenizer;
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to2, assert_analyzes_to6, check_random_data,
};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestCJKBigramFilter;

fn set_up() -> (impl Analyzer, impl Analyzer) {
  (
    CJKTestAnalyzer::new(|| {
      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(CJKBigramFilter::new(StandardTokenizer::new()?))),
        None,
      ))
    }),
    CJKTestAnalyzer::new(|| {
      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(CJKBigramFilter::with_options(
          StandardTokenizer::new()?,
          0xff,
          true,
        ))),
        None,
      ))
    }),
  )
}

fn tear_down<A: Analyzer, B: Analyzer>(mut analyzer: A, mut unibi_analyzer: B) -> Result<()> {
  IOUtils::close((&mut analyzer, &mut unibi_analyzer))
}

#[test]
fn test_huge() -> Result<()> {
  let (analyzer, unibi_analyzer) = set_up();
  assert_analyzes_to6(
    &mut random(),
    &analyzer,
    "多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた",
    &[
      "多く", "くの", "の学", "学生", "生が", "が試", "試験", "験に", "に落", "落ち", "ちた",
      "た多", "多く", "くの", "の学", "学生", "生が", "が試", "試験", "験に", "に落", "落ち",
      "ちた", "た多", "多く", "くの", "の学", "学生", "生が", "が試", "試験", "験に", "に落",
      "落ち", "ちた", "た多", "多く", "くの", "の学", "学生", "生が", "が試", "試験", "験に",
      "に落", "落ち", "ちた", "た多", "多く", "くの", "の学", "学生", "生が", "が試", "試験",
      "験に", "に落", "落ち", "ちた", "た多", "多く", "くの", "の学", "学生", "生が", "が試",
      "試験", "験に", "に落", "落ち", "ちた", "た多", "多く", "くの", "の学", "学生", "生が",
      "が試", "試験", "験に", "に落", "落ち", "ちた", "た多", "多く", "くの", "の学", "学生",
      "生が", "が試", "試験", "験に", "に落", "落ち", "ちた", "た多", "多く", "くの", "の学",
      "学生", "生が", "が試", "試験", "験に", "に落", "落ち", "ちた", "た多", "多く", "くの",
      "の学", "学生", "生が", "が試", "試験", "験に", "に落", "落ち", "ちた", "た多", "多く",
      "くの", "の学", "学生", "生が", "が試", "試験", "験に", "に落", "落ち", "ちた",
    ],
  )?;
  tear_down(analyzer, unibi_analyzer)
}

#[test]
fn test_han_only() -> Result<()> {
  let (analyzer, unibi_analyzer) = set_up();
  let mut a = CJKTestAnalyzer::new(|| {
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(CJKBigramFilter::with_flags(
        StandardTokenizer::new()?,
        HAN,
      ))),
      None,
    ))
  });
  assert_analyzes_to2(
    &mut random(),
    &a,
    "多くの学生が試験に落ちた。",
    &[
      "多", "く", "の", "学生", "が", "試験", "に", "落", "ち", "た",
    ],
    Some(&[0, 1, 2, 3, 5, 6, 8, 9, 10, 11]),
    Some(&[1, 2, 3, 5, 6, 8, 9, 10, 11, 12]),
    Some(&[
      "<SINGLE>",
      "<HIRAGANA>",
      "<HIRAGANA>",
      "<DOUBLE>",
      "<HIRAGANA>",
      "<DOUBLE>",
      "<HIRAGANA>",
      "<SINGLE>",
      "<HIRAGANA>",
      "<HIRAGANA>",
      "<SINGLE>",
    ]),
    Some(&[1, 1, 1, 1, 1, 1, 1, 1, 1, 1]),
    Some(&[1, 1, 1, 1, 1, 1, 1, 1, 1, 1]),
  )?;
  a.close()?;
  tear_down(analyzer, unibi_analyzer)
}

#[test]
fn test_all_scripts() -> Result<()> {
  let (analyzer, unibi_analyzer) = set_up();
  let mut a = CJKTestAnalyzer::new(|| {
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(CJKBigramFilter::with_options(
        StandardTokenizer::new()?,
        0xff,
        false,
      ))),
      None,
    ))
  });
  assert_analyzes_to6(
    &mut random(),
    &a,
    "多くの学生が試験に落ちた。",
    &[
      "多く", "くの", "の学", "学生", "生が", "が試", "試験", "験に", "に落", "落ち", "ちた",
    ],
  )?;
  a.close()?;
  tear_down(analyzer, unibi_analyzer)
}

#[test]
fn test_unigrams_and_bigrams_all_scripts() -> Result<()> {
  let (analyzer, unibi_analyzer) = set_up();
  assert_analyzes_to2(
    &mut random(),
    &unibi_analyzer,
    "多くの学生が試験に落ちた。",
    &[
      "多", "多く", "く", "くの", "の", "の学", "学", "学生", "生", "生が", "が", "が試", "試",
      "試験", "験", "験に", "に", "に落", "落", "落ち", "ち", "ちた", "た",
    ],
    Some(&[
      0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11,
    ]),
    Some(&[
      1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
    ]),
    Some(&[
      "<SINGLE>", "<DOUBLE>", "<SINGLE>", "<DOUBLE>", "<SINGLE>", "<DOUBLE>", "<SINGLE>",
      "<DOUBLE>", "<SINGLE>", "<DOUBLE>", "<SINGLE>", "<DOUBLE>", "<SINGLE>", "<DOUBLE>",
      "<SINGLE>", "<DOUBLE>", "<SINGLE>", "<DOUBLE>", "<SINGLE>", "<DOUBLE>", "<SINGLE>",
      "<DOUBLE>", "<SINGLE>",
    ]),
    Some(&[
      1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1,
    ]),
    Some(&[
      1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1,
    ]),
  )?;
  tear_down(analyzer, unibi_analyzer)
}

#[test]
fn test_unigrams_and_bigrams_han_only() -> Result<()> {
  let (analyzer, unibi_analyzer) = set_up();
  let mut a = CJKTestAnalyzer::new(|| {
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(CJKBigramFilter::with_options(
        StandardTokenizer::new()?,
        HAN,
        true,
      ))),
      None,
    ))
  });
  assert_analyzes_to2(
    &mut random(),
    &a,
    "多くの学生が試験に落ちた。",
    &[
      "多", "く", "の", "学", "学生", "生", "が", "試", "試験", "験", "に", "落", "ち", "た",
    ],
    Some(&[0, 1, 2, 3, 3, 4, 5, 6, 6, 7, 8, 9, 10, 11]),
    Some(&[1, 2, 3, 4, 5, 5, 6, 7, 8, 8, 9, 10, 11, 12]),
    Some(&[
      "<SINGLE>",
      "<HIRAGANA>",
      "<HIRAGANA>",
      "<SINGLE>",
      "<DOUBLE>",
      "<SINGLE>",
      "<HIRAGANA>",
      "<SINGLE>",
      "<DOUBLE>",
      "<SINGLE>",
      "<HIRAGANA>",
      "<SINGLE>",
      "<HIRAGANA>",
      "<HIRAGANA>",
      "<SINGLE>",
    ]),
    Some(&[1, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 1, 1]),
    Some(&[1, 1, 1, 1, 2, 1, 1, 1, 2, 1, 1, 1, 1, 1]),
  )?;
  a.close()?;
  tear_down(analyzer, unibi_analyzer)
}

#[test]
fn test_unigrams_and_bigrams_huge() -> Result<()> {
  let (analyzer, unibi_analyzer) = set_up();
  assert_analyzes_to6(
    &mut random(),
    &unibi_analyzer,
    "多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた多くの学生が試験に落ちた",
    &[
      "多", "多く", "く", "くの", "の", "の学", "学", "学生", "生", "生が", "が", "が試", "試",
      "試験", "験", "験に", "に", "に落", "落", "落ち", "ち", "ちた", "た", "た多", "多", "多く",
      "く", "くの", "の", "の学", "学", "学生", "生", "生が", "が", "が試", "試", "試験", "験",
      "験に", "に", "に落", "落", "落ち", "ち", "ちた", "た", "た多", "多", "多く", "く", "くの",
      "の", "の学", "学", "学生", "生", "生が", "が", "が試", "試", "試験", "験", "験に", "に",
      "に落", "落", "落ち", "ち", "ちた", "た", "た多", "多", "多く", "く", "くの", "の", "の学",
      "学", "学生", "生", "生が", "が", "が試", "試", "試験", "験", "験に", "に", "に落", "落",
      "落ち", "ち", "ちた", "た", "た多", "多", "多く", "く", "くの", "の", "の学", "学", "学生",
      "生", "生が", "が", "が試", "試", "試験", "験", "験に", "に", "に落", "落", "落ち", "ち",
      "ちた", "た", "た多", "多", "多く", "く", "くの", "の", "の学", "学", "学生", "生", "生が",
      "が", "が試", "試", "試験", "験", "験に", "に", "に落", "落", "落ち", "ち", "ちた", "た",
      "た多", "多", "多く", "く", "くの", "の", "の学", "学", "学生", "生", "生が", "が", "が試",
      "試", "試験", "験", "験に", "に", "に落", "落", "落ち", "ち", "ちた", "た", "た多", "多",
      "多く", "く", "くの", "の", "の学", "学", "学生", "生", "生が", "が", "が試", "試", "試験",
      "験", "験に", "に", "に落", "落", "落ち", "ち", "ちた", "た", "た多", "多", "多く", "く",
      "くの", "の", "の学", "学", "学生", "生", "生が", "が", "が試", "試", "試験", "験", "験に",
      "に", "に落", "落", "落ち", "ち", "ちた", "た", "た多", "多", "多く", "く", "くの", "の",
      "の学", "学", "学生", "生", "生が", "が", "が試", "試", "試験", "験", "験に", "に", "に落",
      "落", "落ち", "ち", "ちた", "た", "た多", "多", "多く", "く", "くの", "の", "の学", "学",
      "学生", "生", "生が", "が", "が試", "試", "試験", "験", "験に", "に", "に落", "落", "落ち",
      "ち", "ちた", "た",
    ],
  )?;
  tear_down(analyzer, unibi_analyzer)
}

#[test]
fn test_random_unibi_strings() -> Result<()> {
  let (analyzer, unibi_analyzer) = set_up();
  let unibi_analyzer = Arc::new(unibi_analyzer);
  check_random_data(
    &mut random(),
    &unibi_analyzer,
    200 * random_multiplier(),
    20,
  )?;
  let unibi_analyzer = Arc::into_inner(unibi_analyzer).expect("released analyzer");
  tear_down(analyzer, unibi_analyzer)
}

#[test]
fn test_random_unibi_huge_strings() -> Result<()> {
  let (analyzer, unibi_analyzer) = set_up();
  let unibi_analyzer = Arc::new(unibi_analyzer);
  check_random_data(
    &mut random(),
    &unibi_analyzer,
    10 * random_multiplier(),
    8192,
  )?;
  let unibi_analyzer = Arc::into_inner(unibi_analyzer).expect("released analyzer");
  tear_down(analyzer, unibi_analyzer)
}
