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
use crate::analysis::common::analysis_impl::charfilter::{
  mapping_char_filter::MappingCharFilter, normalize_char_map::Builder,
};
use crate::analysis::common::analysis_impl::cjk::{
  cjk_analyzer::CJKAnalyzer, cjk_bigram_filter::CJKBigramFilter,
};
use crate::analysis::common::analysis_impl::core::keyword_tokenizer::KeywordTokenizer;
use crate::core::analysis::analyzer::TokenStreamComponents;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::standard::standard_tokenizer::StandardTokenizer;
use crate::core::analysis::standard::standard_tokenizer::{IDEOGRAPHIC, TOKEN_TYPES};
use crate::core::analysis::stop_filter::StopFilter;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to2, assert_analyzes_to9, check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;

struct TestCJKAnalyzer {
  analyzer: CJKAnalyzer,
}

impl TestCJKAnalyzer {
  fn set_up() -> Self {
    Self {
      analyzer: CJKAnalyzer::new(),
    }
  }

  fn tear_down(mut self) -> Result<()> {
    self.analyzer.close()
  }
}

#[test]
fn test_ja1() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "一二三四五六七八九十",
    &[
      "一二", "二三", "三四", "四五", "五六", "六七", "七八", "八九", "九十",
    ],
    Some(&[0, 1, 2, 3, 4, 5, 6, 7, 8]),
    Some(&[2, 3, 4, 5, 6, 7, 8, 9, 10]),
    Some(&[
      "<DOUBLE>", "<DOUBLE>", "<DOUBLE>", "<DOUBLE>", "<DOUBLE>", "<DOUBLE>", "<DOUBLE>",
      "<DOUBLE>", "<DOUBLE>",
    ]),
    Some(&[1, 1, 1, 1, 1, 1, 1, 1, 1]),
    None,
  )?;
  test.tear_down()
}

#[test]
fn test_ja2() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "一 二三四 五六七八九 十",
    &["一", "二三", "三四", "五六", "六七", "七八", "八九", "十"],
    Some(&[0, 2, 3, 6, 7, 8, 9, 12]),
    Some(&[1, 4, 5, 8, 9, 10, 11, 13]),
    Some(&[
      "<SINGLE>", "<DOUBLE>", "<DOUBLE>", "<DOUBLE>", "<DOUBLE>", "<DOUBLE>", "<DOUBLE>",
      "<SINGLE>",
    ]),
    Some(&[1, 1, 1, 1, 1, 1, 1, 1]),
    None,
  )?;
  test.tear_down()
}

#[test]
fn test_c() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "abc defgh ijklmn opqrstu vwxy z",
    &["abc", "defgh", "ijklmn", "opqrstu", "vwxy", "z"],
    Some(&[0, 4, 10, 17, 25, 30]),
    Some(&[3, 9, 16, 24, 29, 31]),
    Some(&[
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<ALPHANUM>",
    ]),
    Some(&[1, 1, 1, 1, 1, 1]),
    None,
  )?;
  test.tear_down()
}

// LUCENE-2207: end() must report the final offset, including trailing whitespace.
#[test]
fn test_final_offset() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "あい",
    &["あい"],
    Some(&[0]),
    Some(&[2]),
    Some(&["<DOUBLE>"]),
    Some(&[1]),
    None,
  )?;
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "あい   ",
    &["あい"],
    Some(&[0]),
    Some(&[2]),
    Some(&["<DOUBLE>"]),
    Some(&[1]),
    None,
  )?;
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "test",
    &["test"],
    Some(&[0]),
    Some(&[4]),
    Some(&["<ALPHANUM>"]),
    Some(&[1]),
    None,
  )?;
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "test   ",
    &["test"],
    Some(&[0]),
    Some(&[4]),
    Some(&["<ALPHANUM>"]),
    Some(&[1]),
    None,
  )?;
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "あいtest",
    &["あい", "test"],
    Some(&[0, 2]),
    Some(&[2, 6]),
    Some(&["<DOUBLE>", "<ALPHANUM>"]),
    Some(&[1, 1]),
    None,
  )?;
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "testあい    ",
    &["test", "あい"],
    Some(&[0, 4]),
    Some(&[4, 6]),
    Some(&["<ALPHANUM>", "<DOUBLE>"]),
    Some(&[1, 1]),
    None,
  )?;
  test.tear_down()
}

#[test]
fn test_mix() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "あいうえおabcかきくけこ",
    &[
      "あい", "いう", "うえ", "えお", "abc", "かき", "きく", "くけ", "けこ",
    ],
    Some(&[0, 1, 2, 3, 5, 8, 9, 10, 11]),
    Some(&[2, 3, 4, 5, 8, 10, 11, 12, 13]),
    Some(&[
      "<DOUBLE>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<ALPHANUM>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<DOUBLE>",
    ]),
    Some(&[1, 1, 1, 1, 1, 1, 1, 1, 1]),
    None,
  )?;
  test.tear_down()
}

#[test]
fn test_mix2() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "あいうえおabんcかきくけ こ",
    &[
      "あい", "いう", "うえ", "えお", "ab", "ん", "c", "かき", "きく", "くけ", "こ",
    ],
    Some(&[0, 1, 2, 3, 5, 7, 8, 9, 10, 11, 14]),
    Some(&[2, 3, 4, 5, 7, 8, 9, 11, 12, 13, 15]),
    Some(&[
      "<DOUBLE>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<ALPHANUM>",
      "<SINGLE>",
      "<ALPHANUM>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<SINGLE>",
    ]),
    Some(&[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]),
    None,
  )?;
  test.tear_down()
}

#[test]
fn test_non_ideographic() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "一 روبرت موير",
    &["一", "روبرت", "موير"],
    Some(&[0, 2, 8]),
    Some(&[1, 7, 12]),
    Some(&["<SINGLE>", "<ALPHANUM>", "<ALPHANUM>"]),
    Some(&[1, 1, 1]),
    None,
  )?;
  test.tear_down()
}

#[test]
fn test_non_ideographic_non_letter() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "一 رُوبرت موير",
    &["一", "رُوبرت", "موير"],
    Some(&[0, 2, 9]),
    Some(&[1, 8, 13]),
    Some(&["<SINGLE>", "<ALPHANUM>", "<ALPHANUM>"]),
    Some(&[1, 1, 1]),
    None,
  )?;
  test.tear_down()
}

#[test]
fn test_surrogates() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "𩬅艱鍟䇹愯瀛",
    &["𩬅艱", "艱鍟", "鍟䇹", "䇹愯", "愯瀛"],
    Some(&[0, 2, 3, 4, 5]),
    Some(&[3, 4, 5, 6, 7]),
    Some(&["<DOUBLE>", "<DOUBLE>", "<DOUBLE>", "<DOUBLE>", "<DOUBLE>"]),
    Some(&[1, 1, 1, 1, 1]),
    None,
  )?;
  test.tear_down()
}

#[test]
fn test_reusable_token_stream() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "あいうえおabcかきくけこ",
    &[
      "あい", "いう", "うえ", "えお", "abc", "かき", "きく", "くけ", "けこ",
    ],
    Some(&[0, 1, 2, 3, 5, 8, 9, 10, 11]),
    Some(&[2, 3, 4, 5, 8, 10, 11, 12, 13]),
    Some(&[
      "<DOUBLE>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<ALPHANUM>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<DOUBLE>",
    ]),
    Some(&[1, 1, 1, 1, 1, 1, 1, 1, 1]),
    None,
  )?;
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "あいうえおabんcかきくけ こ",
    &[
      "あい", "いう", "うえ", "えお", "ab", "ん", "c", "かき", "きく", "くけ", "こ",
    ],
    Some(&[0, 1, 2, 3, 5, 7, 8, 9, 10, 11, 14]),
    Some(&[2, 3, 4, 5, 7, 8, 9, 11, 12, 13, 15]),
    Some(&[
      "<DOUBLE>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<ALPHANUM>",
      "<SINGLE>",
      "<ALPHANUM>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<DOUBLE>",
      "<SINGLE>",
    ]),
    Some(&[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]),
    None,
  )?;
  test.tear_down()
}

#[test]
fn test_single_char() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "一",
    &["一"],
    Some(&[0]),
    Some(&[1]),
    Some(&["<SINGLE>"]),
    Some(&[1]),
    None,
  )?;
  test.tear_down()
}

#[test]
fn test_token_stream() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  assert_analyzes_to2(
    &mut random(),
    &test.analyzer,
    "一丁丂",
    &["一丁", "丁丂"],
    Some(&[0, 1]),
    Some(&[2, 3]),
    Some(&["<DOUBLE>", "<DOUBLE>"]),
    Some(&[1, 1]),
    None,
  )?;
  test.tear_down()
}

#[test]
fn test_changed_offsets() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  let mut builder = Builder::new();
  builder.add("a", "一二")?;
  builder.add("b", "二三")?;
  let norm = builder.build()?;
  let mut mapped = CJKTestAnalyzer::with_reader(
    || {
      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(CJKBigramFilter::new(StandardTokenizer::new()?))),
        None,
      ))
    },
    move |reader| MappingCharFilter::new(norm.clone(), reader).into(),
  );
  assert_analyzes_to9(
    &mut random(),
    &mapped,
    "ab",
    &["一二", "二二", "二三"],
    Some(&[0, 0, 1]),
    Some(&[1, 1, 2]),
  )?;
  // Before bigramming the mapping filter produces starts [0, 0, 1, 1] and ends [0, 1, 1, 2].
  mapped.close()?;
  test.tear_down()
}

struct FakeStandardTokenizer<T> {
  base: TokenFilterBase<T>,
}

impl<T: TokenStream> FakeStandardTokenizer<T> {
  fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::Type]);
    Self {
      base: TokenFilterBase::new(input),
    }
  }
}

impl<T: TokenStream> TokenStream for FakeStandardTokenizer<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if self.base.input.increment_token()? {
      self
        .base
        .get_attribute_source_mut()
        .set_type(TOKEN_TYPES[IDEOGRAPHIC as usize])?;
      return Ok(true);
    }
    Ok(false)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }

  fn set_reader(&mut self, reader: ReaderEnum) -> Result<()> {
    self.base.set_reader(reader)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
}

impl<T: TokenStream> TokenFilter for FakeStandardTokenizer<T> {}

impl<T: TokenStream> Closeable for FakeStandardTokenizer<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

#[test]
fn test_single_char2() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  let mut single = CJKTestAnalyzer::new(|| {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    let filter = FakeStandardTokenizer::new(tokenizer);
    let filter = StopFilter::new(filter, CharArraySet::empty_set());
    let filter = CJKBigramFilter::new(filter);
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(filter)),
      None,
    ))
  });
  assert_analyzes_to2(
    &mut random(),
    &single,
    "一",
    &["一"],
    Some(&[0]),
    Some(&[1]),
    Some(&["<SINGLE>"]),
    Some(&[1]),
    None,
  )?;
  single.close()?;
  test.tear_down()
}

#[test]
fn test_random_strings() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  let a = CJKAnalyzer::new();
  let a = Arc::new(a);
  check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()?;
  test.tear_down()
}

#[test]
fn test_random_huge_strings() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  let a = CJKAnalyzer::new();
  let a = Arc::new(a);
  check_random_data(&mut random(), &a, 10 * random_multiplier(), 8192)?;
  Arc::into_inner(a).expect("released analyzer").close()?;
  test.tear_down()
}

#[test]
fn test_empty_term() -> Result<()> {
  let test = TestCJKAnalyzer::set_up();
  let mut a = CJKTestAnalyzer::new(|| {
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(CJKBigramFilter::new(KeywordTokenizer::new()?))),
      None,
    ))
  });
  check_one_term(&mut random(), &a, "", "")?;
  a.close()?;
  test.tear_down()
}
