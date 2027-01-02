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
use crate::analysis::common::analysis_impl::commongrams::common_grams_filter::CommonGramsFilter;
use crate::analysis::common::analysis_impl::commongrams::common_grams_query_filter::CommonGramsQueryFilter;
use crate::analysis::common::analysis_impl::core::whitespace_tokenizer::WhitespaceTokenizer;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::{AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to6, assert_analyzes_to8, assert_token_stream_contents12, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::lucene_test_case::random_multiplier;
use std::sync::{Arc, LazyLock};

#[allow(dead_code)] // for quick search
struct TestCommonGramsFilter;
static COMMON_WORDS: LazyLock<Arc<CharArraySet>> = LazyLock::new(|| {
  let mut words = CharArraySet::new(false);
  words.add_all(["s", "a", "b", "c", "d", "the", "of"]);
  Arc::new(words)
});

struct GramsAnalyzer<const QUERY: bool>(AnalyzerStoredValue);
impl<const QUERY: bool> Analyzer for GramsAnalyzer<QUERY> {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    let cgf = CommonGramsFilter::new(tokenizer, COMMON_WORDS.clone());
    let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = if QUERY {
      Box::new(CommonGramsQueryFilter::new(cgf))
    } else {
      Box::new(cgf)
    };
    Ok(TokenStreamComponents::new(stream, None))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.0
  }
}
impl<const QUERY: bool> Closeable for GramsAnalyzer<QUERY> {
  fn close(&mut self) -> Result<()> {
    self.0.close()
  }
}
fn term<T: TokenStream>(stream: &T) -> Result<String> {
  let att = stream.get_attribute_source();
  Ok(att.buffer()?[..att.length()?].iter().collect())
}
#[test]
fn test_reset() -> Result<()> {
  let input = "How the s a brown s cow d like A B thing?";
  let mut wt = WhitespaceTokenizer::new()?;
  wt.set_reader(input.into())?;
  let mut cgf = CommonGramsFilter::new(wt, COMMON_WORDS.clone());

  cgf.reset()?;
  assert!(cgf.increment_token()?);
  assert_eq!("How", term(&cgf)?);
  assert!(cgf.increment_token()?);
  assert_eq!("How_the", term(&cgf)?);
  assert!(cgf.increment_token()?);
  assert_eq!("the", term(&cgf)?);
  assert!(cgf.increment_token()?);
  assert_eq!("the_s", term(&cgf)?);
  cgf.close()?;
  cgf.set_reader(input.into())?;
  cgf.reset()?;
  assert!(cgf.increment_token()?);
  assert_eq!("How", term(&cgf)?);
  Ok(())
}
#[test]
fn test_query_reset() -> Result<()> {
  let input = "How the s a brown s cow d like A B thing?";
  let mut wt = WhitespaceTokenizer::new()?;
  wt.set_reader(input.into())?;
  let cgf = CommonGramsFilter::new(wt, COMMON_WORDS.clone());
  let mut nsf = CommonGramsQueryFilter::new(cgf);
  nsf.reset()?;
  assert!(nsf.increment_token()?);
  assert_eq!("How_the", term(&nsf)?);
  assert!(nsf.increment_token()?);
  assert_eq!("the_s", term(&nsf)?);
  nsf.close()?;
  nsf.set_reader(input.into())?;
  nsf.reset()?;
  assert!(nsf.increment_token()?);
  assert_eq!("How_the", term(&nsf)?);
  Ok(())
}
#[test]
fn test_common_grams_query_filter() -> Result<()> {
  let mut a = GramsAnalyzer::<true>(AnalyzerStoredValue::new());
  assert_analyzes_to6(&mut random(), &a, "brown fox", &["brown", "fox"])?;
  assert_analyzes_to6(&mut random(), &a, "the fox", &["the_fox"])?;
  assert_analyzes_to6(&mut random(), &a, "fox of", &["fox_of"])?;
  assert_analyzes_to6(&mut random(), &a, "of the", &["of_the"])?;
  assert_analyzes_to6(&mut random(), &a, "the", &["the"])?;
  assert_analyzes_to6(&mut random(), &a, "foo", &["foo"])?;
  assert_analyzes_to6(&mut random(), &a, "n n n", &["n", "n", "n"])?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "quick brown fox",
    &["quick", "brown", "fox"],
  )?;
  assert_analyzes_to6(&mut random(), &a, "n n s", &["n", "n_s"])?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "quick brown the",
    &["quick", "brown_the"],
  )?;
  assert_analyzes_to6(&mut random(), &a, "n s n", &["n_s", "s_n"])?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "quick the brown",
    &["quick_the", "the_brown"],
  )?;
  assert_analyzes_to6(&mut random(), &a, "n s s", &["n_s", "s_s"])?;
  assert_analyzes_to6(&mut random(), &a, "fox of the", &["fox_of", "of_the"])?;
  assert_analyzes_to6(&mut random(), &a, "s n n", &["s_n", "n", "n"])?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "the quick brown",
    &["the_quick", "quick", "brown"],
  )?;
  assert_analyzes_to6(&mut random(), &a, "s n s", &["s_n", "n_s"])?;
  assert_analyzes_to6(&mut random(), &a, "the fox of", &["the_fox", "fox_of"])?;
  assert_analyzes_to6(&mut random(), &a, "s s n", &["s_s", "s_n"])?;
  assert_analyzes_to6(&mut random(), &a, "of the fox", &["of_the", "the_fox"])?;
  assert_analyzes_to6(&mut random(), &a, "s s s", &["s_s", "s_s"])?;
  assert_analyzes_to6(&mut random(), &a, "of the of", &["of_the", "the_of"])?;
  a.close()
}
#[test]
fn test_common_grams_filter() -> Result<()> {
  let mut a = GramsAnalyzer::<false>(AnalyzerStoredValue::new());
  assert_analyzes_to6(&mut random(), &a, "the", &["the"])?;
  assert_analyzes_to6(&mut random(), &a, "foo", &["foo"])?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "brown fox",
    &["brown", "fox"],
    Some(&[1, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "the fox",
    &["the", "the_fox", "fox"],
    Some(&[1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "fox of",
    &["fox", "fox_of", "of"],
    Some(&[1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "of the",
    &["of", "of_the", "the"],
    Some(&[1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "n n n",
    &["n", "n", "n"],
    Some(&[1, 1, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "quick brown fox",
    &["quick", "brown", "fox"],
    Some(&[1, 1, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "n n s",
    &["n", "n", "n_s", "s"],
    Some(&[1, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "quick brown the",
    &["quick", "brown", "brown_the", "the"],
    Some(&[1, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "n s n",
    &["n", "n_s", "s", "s_n", "n"],
    Some(&[1, 0, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "quick the fox",
    &["quick", "quick_the", "the", "the_fox", "fox"],
    Some(&[1, 0, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "n s s",
    &["n", "n_s", "s", "s_s", "s"],
    Some(&[1, 0, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "fox of the",
    &["fox", "fox_of", "of", "of_the", "the"],
    Some(&[1, 0, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "s n n",
    &["s", "s_n", "n", "n"],
    Some(&[1, 0, 1, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "the quick brown",
    &["the", "the_quick", "quick", "brown"],
    Some(&[1, 0, 1, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "s n s",
    &["s", "s_n", "n", "n_s", "s"],
    Some(&[1, 0, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "the fox of",
    &["the", "the_fox", "fox", "fox_of", "of"],
    Some(&[1, 0, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "s s n",
    &["s", "s_s", "s", "s_n", "n"],
    Some(&[1, 0, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "of the fox",
    &["of", "of_the", "the", "the_fox", "fox"],
    Some(&[1, 0, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "s s s",
    &["s", "s_s", "s", "s_s", "s"],
    Some(&[1, 0, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &a,
    "of the of",
    &["of", "of_the", "the", "the_of", "of"],
    Some(&[1, 0, 1, 0, 1]),
  )?;
  a.close()
}
#[test]
fn test_case_sensitive() -> Result<()> {
  let input = "How The s a brown s cow d like A B thing?";
  let mut wt = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  wt.set_reader(input.into())?;
  let mut cgf = CommonGramsFilter::new(wt, COMMON_WORDS.clone());

  assert_token_stream_contents12(
    &mut cgf,
    &[
      "How", "The", "The_s", "s", "s_a", "a", "a_brown", "brown", "brown_s", "s", "s_cow", "cow",
      "cow_d", "d", "d_like", "like", "A", "B", "thing?",
    ],
  )
}
#[test]
fn test_last_wordis_stop_word() -> Result<()> {
  let input = "dog the";
  let mut wt = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  wt.set_reader(input.into())?;
  let cgf = CommonGramsFilter::new(wt, COMMON_WORDS.clone());
  let mut nsf = CommonGramsQueryFilter::new(cgf);
  assert_token_stream_contents12(&mut nsf, &["dog_the"])
}
#[test]
fn test_first_wordis_stop_word() -> Result<()> {
  let input = "the dog";
  let mut wt = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  wt.set_reader(input.into())?;
  let cgf = CommonGramsFilter::new(wt, COMMON_WORDS.clone());
  let mut nsf = CommonGramsQueryFilter::new(cgf);
  assert_token_stream_contents12(&mut nsf, &["the_dog"])
}
#[test]
fn test_one_word_query_stop_word() -> Result<()> {
  let input = "the";
  let mut wt = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  wt.set_reader(input.into())?;
  let cgf = CommonGramsFilter::new(wt, COMMON_WORDS.clone());
  let mut nsf = CommonGramsQueryFilter::new(cgf);
  assert_token_stream_contents12(&mut nsf, &["the"])
}
#[test]
fn test_one_word_query() -> Result<()> {
  let input = "monster";
  let mut wt = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  wt.set_reader(input.into())?;
  let cgf = CommonGramsFilter::new(wt, COMMON_WORDS.clone());
  let mut nsf = CommonGramsQueryFilter::new(cgf);
  assert_token_stream_contents12(&mut nsf, &["monster"])
}
#[test]
fn test_first_and_last_stop_word() -> Result<()> {
  let input = "the of";
  let mut wt = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  wt.set_reader(input.into())?;
  let cgf = CommonGramsFilter::new(wt, COMMON_WORDS.clone());
  let mut nsf = CommonGramsQueryFilter::new(cgf);
  assert_token_stream_contents12(&mut nsf, &["the_of"])
}
#[test]
fn test_random_strings() -> Result<()> {
  let a = Arc::new(GramsAnalyzer::<false>(AnalyzerStoredValue::new()));
  check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()?;
  let a = Arc::new(GramsAnalyzer::<true>(AnalyzerStoredValue::new()));
  check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()?;
  Ok(())
}
