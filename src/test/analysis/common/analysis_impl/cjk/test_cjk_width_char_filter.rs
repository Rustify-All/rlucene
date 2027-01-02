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
use crate::analysis::common::analysis_impl::cjk::cjk_width_char_filter::CJKWidthCharFilter;
use crate::core::analysis::analyzer::TokenStreamComponents;
use crate::core::analysis::reader::{ReaderEnum, StringReader};
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, assert_token_stream_contents16, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestCJKWidthCharFilter;

#[test]
fn test_full_width_ascii() -> Result<()> {
  let reader = CJKWidthCharFilter::new(ReaderEnum::from(StringReader::new("Ｔｅｓｔ １２３４")));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents16(
    &mut ts,
    &["Test", "1234"],
    Some(&[0, 5]),
    Some(&[4, 9]),
    Some(9),
  )?;
  Ok(())
}

#[test]
fn test_half_width_kana() -> Result<()> {
  let reader = CJKWidthCharFilter::new(ReaderEnum::from(StringReader::new("ｶﾀｶﾅ")));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents16(&mut ts, &["カタカナ"], Some(&[0]), Some(&[4]), Some(4))?;
  let reader = CJKWidthCharFilter::new(ReaderEnum::from(StringReader::new("ｳﾞｨｯﾂ")));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents16(&mut ts, &["ヴィッツ"], Some(&[0]), Some(&[5]), Some(5))?;
  let reader = CJKWidthCharFilter::new(ReaderEnum::from(StringReader::new("ﾊﾟﾅｿﾆｯｸ")));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents16(&mut ts, &["パナソニック"], Some(&[0]), Some(&[7]), Some(7))?;
  let reader = CJKWidthCharFilter::new(ReaderEnum::from(StringReader::new("ｳﾞｨｯﾂ ﾊﾟﾅｿﾆｯｸ")));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents16(
    &mut ts,
    &["ヴィッツ", "パナソニック"],
    Some(&[0, 6]),
    Some(&[5, 13]),
    Some(13),
  )?;
  Ok(())
}

#[test]
fn test_orphan_voice_mark() -> Result<()> {
  let reader = CJKWidthCharFilter::new(ReaderEnum::from(StringReader::new("ｱﾞｨｯﾂ")));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents16(
    &mut ts,
    &["ア\u{3099}ィッツ"],
    Some(&[0]),
    Some(&[5]),
    Some(5),
  )?;
  let reader = CJKWidthCharFilter::new(ReaderEnum::from(StringReader::new("ﾞｨｯﾂ")));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents16(
    &mut ts,
    &["\u{3099}ィッツ"],
    Some(&[0]),
    Some(&[4]),
    Some(4),
  )?;
  let reader = CJKWidthCharFilter::new(ReaderEnum::from(StringReader::new("ｱﾟﾅｿﾆｯｸ")));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents16(
    &mut ts,
    &["ア\u{309A}ナソニック"],
    Some(&[0]),
    Some(&[7]),
    Some(7),
  )?;
  let reader = CJKWidthCharFilter::new(ReaderEnum::from(StringReader::new("ﾟﾅｿﾆｯｸ")));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents16(
    &mut ts,
    &["\u{309A}ナソニック"],
    Some(&[0]),
    Some(&[6]),
    Some(6),
  )?;
  Ok(())
}

#[test]
fn test_complex_input() -> Result<()> {
  let reader = CJKWidthCharFilter::new(ReaderEnum::from(StringReader::new("Ｔｅst １２34")));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents16(
    &mut ts,
    &["Test", "1234"],
    Some(&[0, 5]),
    Some(&[4, 9]),
    Some(9),
  )?;
  let reader = CJKWidthCharFilter::new(ReaderEnum::from(StringReader::new(
    "ｶﾀカナ ｳﾞｨッツ ﾊﾟﾅｿニック",
  )));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents16(
    &mut ts,
    &["カタカナ", "ヴィッツ", "パナソニック"],
    Some(&[0, 5, 11]),
    Some(&[4, 10, 18]),
    Some(18),
  )?;
  Ok(())
}

#[test]
fn test_empty_input() -> Result<()> {
  let reader = CJKWidthCharFilter::new(ReaderEnum::from(StringReader::new("")));
  let mut ts = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  ts.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut ts, &[])?;
  Ok(())
}

#[test]
fn test_random() -> Result<()> {
  let analyzer = CJKTestAnalyzer::with_reader(
    || {
      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(MockTokenizer::with_default_max_token_length(
          random(),
          WHITESPACE.clone(),
          false,
        ))),
        None,
      ))
    },
    |reader| CJKWidthCharFilter::new(reader).into(),
  );
  let analyzer = Arc::new(analyzer);
  check_random_data(&mut random(), &analyzer, 1000 * random_multiplier(), 20)?;
  Arc::into_inner(analyzer)
    .expect("released analyzer")
    .close()?;
  Ok(())
}
