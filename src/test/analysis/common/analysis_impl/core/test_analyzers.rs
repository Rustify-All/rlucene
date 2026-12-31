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
use crate::analysis::common::analysis_impl::core::lower_case_filter::LowerCaseFilter;
use crate::analysis::common::analysis_impl::core::simple_analyzer::SimpleAnalyzer;
use crate::analysis::common::analysis_impl::core::stop_analyzer::StopAnalyzer;
use crate::analysis::common::analysis_impl::core::unicode_whitespace_analyzer::UnicodeWhitespaceAnalyzer;
use crate::analysis::common::analysis_impl::core::unicode_whitespace_tokenizer::UnicodeWhitespaceTokenizer;
use crate::analysis::common::analysis_impl::core::upper_case_filter::UpperCaseFilter;
use crate::analysis::common::analysis_impl::core::whitespace_analyzer::WhitespaceAnalyzer;
use crate::analysis::common::analysis_impl::core::whitespace_tokenizer::WhitespaceTokenizer;
use crate::analysis::common::analysis_impl::en::english_analyzer::ENGLISH_STOP_WORDS_SET;
use crate::core::analysis::analyzer::{
  Analyzer, AnalyzerEnum, AnalyzerStoredValue, TokenStreamComponents,
};
use crate::core::analysis::reader::{ReaderEnum, StringReader};
use crate::core::analysis::standard::standard_tokenizer;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::index::BytesRef;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to6 as assert_analyzes_to, assert_token_stream_contents12, check_random_data,
};
use crate::test_framework::core::analysis::token::Token;
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use rand::RngExt;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestAnalyzers;

#[test]
fn test_simple() -> Result<()> {
  let mut a = SimpleAnalyzer::new();
  let mut rng = random();
  assert_analyzes_to(
    &mut rng,
    &a,
    "foo bar FOO BAR",
    &["foo", "bar", "foo", "bar"],
  )?;
  assert_analyzes_to(
    &mut rng,
    &a,
    "foo      bar .  FOO <> BAR",
    &["foo", "bar", "foo", "bar"],
  )?;
  assert_analyzes_to(
    &mut rng,
    &a,
    "foo.bar.FOO.BAR",
    &["foo", "bar", "foo", "bar"],
  )?;
  assert_analyzes_to(&mut rng, &a, "U.S.A.", &["u", "s", "a"])?;
  assert_analyzes_to(&mut rng, &a, "C++", &["c"])?;
  assert_analyzes_to(&mut rng, &a, "B2B", &["b", "b"])?;
  assert_analyzes_to(&mut rng, &a, "2B", &["b"])?;
  assert_analyzes_to(&mut rng, &a, "\"QUOTED\" word", &["quoted", "word"])?;
  assert_eq!(
    BytesRef::from_string("\"\\à3[]()! cz@"),
    a.normalize("dummy", "\"\\À3[]()! Cz@")?
  );
  a.close()
}

#[test]
fn test_null() -> Result<()> {
  let mut a = WhitespaceAnalyzer::new();
  let mut rng = random();
  assert_analyzes_to(
    &mut rng,
    &a,
    "foo bar FOO BAR",
    &["foo", "bar", "FOO", "BAR"],
  )?;
  assert_analyzes_to(
    &mut rng,
    &a,
    "foo      bar .  FOO <> BAR",
    &["foo", "bar", ".", "FOO", "<>", "BAR"],
  )?;
  assert_analyzes_to(&mut rng, &a, "foo.bar.FOO.BAR", &["foo.bar.FOO.BAR"])?;
  assert_analyzes_to(&mut rng, &a, "U.S.A.", &["U.S.A."])?;
  assert_analyzes_to(&mut rng, &a, "C++", &["C++"])?;
  assert_analyzes_to(&mut rng, &a, "B2B", &["B2B"])?;
  assert_analyzes_to(&mut rng, &a, "2B", &["2B"])?;
  assert_analyzes_to(&mut rng, &a, "\"QUOTED\" word", &["\"QUOTED\"", "word"])?;
  assert_eq!(
    BytesRef::from_string("\"\\À3[]()! Cz@"),
    a.normalize("dummy", "\"\\À3[]()! Cz@")?
  );
  a.close()
}

#[test]
fn test_stop() -> Result<()> {
  let mut a = StopAnalyzer::new(ENGLISH_STOP_WORDS_SET.clone());
  let mut rng = random();
  assert_analyzes_to(
    &mut rng,
    &a,
    "foo bar FOO BAR",
    &["foo", "bar", "foo", "bar"],
  )?;
  assert_analyzes_to(
    &mut rng,
    &a,
    "foo a bar such FOO THESE BAR",
    &["foo", "bar", "foo", "bar"],
  )?;
  assert_eq!(
    BytesRef::from_string("\"\\à3[]()! cz@"),
    a.normalize("dummy", "\"\\À3[]()! Cz@")?
  );
  assert_eq!(BytesRef::from_string("the"), a.normalize("dummy", "the")?);
  a.close()
}

fn verify_payload<T: TokenStream>(ts: &mut T) -> Result<()> {
  assert!(
    ts.get_attribute_source()
      .has_attribute(AttributeKey::Payload)
  );
  ts.reset()?;
  let mut b = 1u8;
  while ts.increment_token()? {
    assert_eq!(
      b,
      ts.get_attribute_source().get_payload()?.unwrap().bytes[0]
    );
    b = b.wrapping_add(1);
  }
  Ok(())
}

// Make sure successive streams each start with a fresh payload.
#[test]
fn test_payload_copy() -> Result<()> {
  let s = "how now brown cow";
  let mut ts = WhitespaceTokenizer::new()?;
  ts.set_reader(StringReader::new(s).into())?;
  verify_payload(&mut PayloadSetter::new(ts))?;

  let mut ts = WhitespaceTokenizer::new()?;
  ts.set_reader(StringReader::new(s).into())?;
  verify_payload(&mut PayloadSetter::new(ts))
}

// LUCENE-1150: compile-time check for publicly accessible constants.
fn _test_standard_constants() {
  let _: [i32; 7] = [
    standard_tokenizer::ALPHANUM,
    standard_tokenizer::NUM,
    standard_tokenizer::SOUTHEAST_ASIAN,
    standard_tokenizer::IDEOGRAPHIC,
    standard_tokenizer::HIRAGANA,
    standard_tokenizer::KATAKANA,
    standard_tokenizer::HANGUL,
  ];
  let _: &[&str] = &standard_tokenizer::TOKEN_TYPES;
}

#[derive(Default)]
struct LowerCaseWhitespaceAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl Analyzer for LowerCaseWhitespaceAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let filter: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = if random().random() {
      Box::new(LowerCaseFilter::new(WhitespaceTokenizer::new()?))
    } else {
      Box::new(LowerCaseFilter::new(UnicodeWhitespaceTokenizer::new()?))
    };
    Ok(TokenStreamComponents::new(filter, None))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(LowerCaseWhitespaceAnalyzer);

#[derive(Default)]
struct UpperCaseWhitespaceAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl Analyzer for UpperCaseWhitespaceAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let filter: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = if random().random() {
      Box::new(UpperCaseFilter::new(WhitespaceTokenizer::new()?))
    } else {
      Box::new(UpperCaseFilter::new(UnicodeWhitespaceTokenizer::new()?))
    };
    Ok(TokenStreamComponents::new(filter, None))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(UpperCaseWhitespaceAnalyzer);

// Check simple lowercasing on both BMP and supplementary letters.
#[test]
fn test_lower_case_filter() -> Result<()> {
  let mut a = LowerCaseWhitespaceAnalyzer::default();
  let mut rng = random();
  // BMP
  assert_analyzes_to(&mut rng, &a, "AbaCaDabA", &["abacadaba"])?;
  // Supplementary characters. Rust strings cannot contain unpaired surrogates.
  assert_analyzes_to(&mut rng, &a, "𐐖𐐖𐐖𐐖", &["𐐾𐐾𐐾𐐾"])?;
  assert_analyzes_to(&mut rng, &a, "AbaCa𐐖DabA", &["abaca𐐾daba"])?;
  a.close()
}

// Exercise uppercasing over the same range of Unicode characters.
#[test]
fn test_upper_case_filter() -> Result<()> {
  let mut a = UpperCaseWhitespaceAnalyzer::default();
  let mut rng = random();
  // BMP
  assert_analyzes_to(&mut rng, &a, "AbaCaDabA", &["ABACADABA"])?;
  // Supplementary characters. Rust strings cannot contain unpaired surrogates.
  assert_analyzes_to(&mut rng, &a, "𐐾𐐾𐐾𐐾", &["𐐖𐐖𐐖𐐖"])?;
  assert_analyzes_to(&mut rng, &a, "AbaCa𐐾DabA", &["ABACA𐐖DABA"])?;
  a.close()
}

// The Java regression checks that a stale low surrogate beyond the live term cannot combine with
// a final high surrogate. A Rust char buffer cannot contain those isolated units.
#[test]
#[ignore = "requires unpaired UTF-16 surrogates in the term buffer"]
fn test_lower_case_filter_low_surrogate_leftover() {}

#[test]
fn test_whitespace_tokenizer() -> Result<()> {
  let reader = StringReader::new("Tokenizer \u{1041c}test");
  let mut tokenizer = WhitespaceTokenizer::new()?;
  tokenizer.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut tokenizer, &["Tokenizer", "\u{1041c}test"])
}

// Run random strings through each analyzer.
#[test]
fn test_random_strings() -> Result<()> {
  let analyzers: [Arc<AnalyzerEnum>; 4] = [
    Arc::new(WhitespaceAnalyzer::new().into()),
    Arc::new(SimpleAnalyzer::new().into()),
    Arc::new(StopAnalyzer::new(ENGLISH_STOP_WORDS_SET.clone()).into()),
    Arc::new(UnicodeWhitespaceAnalyzer::new().into()),
  ];
  for analyzer in &analyzers {
    check_random_data(&mut random(), analyzer, 100 * random_multiplier(), 20)?;
  }
  for analyzer in analyzers {
    Arc::into_inner(analyzer)
      .expect("released analyzer")
      .close()?;
  }
  Ok(())
}

// Use longer random strings to exercise refills during analysis.
#[test]
fn test_random_huge_strings() -> Result<()> {
  let analyzers: [Arc<AnalyzerEnum>; 4] = [
    Arc::new(WhitespaceAnalyzer::new().into()),
    Arc::new(SimpleAnalyzer::new().into()),
    Arc::new(StopAnalyzer::new(ENGLISH_STOP_WORDS_SET.clone()).into()),
    Arc::new(UnicodeWhitespaceAnalyzer::new().into()),
  ];
  for analyzer in &analyzers {
    check_random_data(&mut random(), analyzer, 10 * random_multiplier(), 8192)?;
  }
  for analyzer in analyzers {
    Arc::into_inner(analyzer)
      .expect("released analyzer")
      .close()?;
  }
  Ok(())
}

struct PayloadSetter<T> {
  base: TokenFilterBase<T>,
  data: u8,
}

impl<T: TokenStream<Attrs = Attributes>> PayloadSetter<T> {
  fn new(mut input: T) -> Self {
    input.get_attribute_source_mut().ensure_payload_attribute();
    Self {
      base: TokenFilterBase::new(input),
      data: 0,
    }
  }
}

impl<T: TokenStream> Closeable for PayloadSetter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenStream for PayloadSetter<T> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    // Reclaim the same byte buffer before the tokenizer clears its attributes.
    let payload = self
      .get_attribute_source_mut()
      .get_attribute_mut::<Token>(AttributeKey::Payload)
      .expect("packed token")
      .sub
      .token
      .take_payload();
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let mut payload = payload.unwrap_or_else(|| BytesRef::from_bytes(vec![0]));
    self.data = self.data.wrapping_add(1);
    payload.bytes[0] = self.data;
    self.get_attribute_source_mut().set_payload(Some(payload))?;
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Attributes {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.get_attribute_source_mut()
  }
}
impl<T: TokenStream<Attrs = Attributes>> TokenFilter for PayloadSetter<T> {}
