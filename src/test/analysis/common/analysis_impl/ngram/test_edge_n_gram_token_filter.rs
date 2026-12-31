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
use crate::analysis::common::analysis_impl::core::letter_tokenizer::LetterTokenizer;
use crate::analysis::common::analysis_impl::core::{
  keyword_tokenizer::KeywordTokenizer, whitespace_tokenizer::WhitespaceTokenizer,
};
use crate::analysis::common::analysis_impl::ngram::edge_n_gram_token_filter::EdgeNGramTokenFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::{AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents15, assert_token_stream_contents17, assert_token_stream_contents19,
  check_analysis_consistency1, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::{RngExt, rngs::StdRng};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestEdgeNGramTokenFilter;

fn whitespace_mock_tokenizer(s: &str) -> Result<MockTokenizer<StdRng>> {
  let mut input = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  input.set_reader(s.into())?;
  Ok(input)
}
fn set_up() -> Result<MockTokenizer<StdRng>> {
  whitespace_mock_tokenizer("abcde")
}

#[test]
fn test_invalid_input() -> Result<()> {
  let input = set_up()?;
  let result = EdgeNGramTokenFilter::new(input, 0, 0, false);
  assert!(result.is_err_and(|err| matches!(err.kind(), LuceneErrorKind::IllegalArgument(_))));
  Ok(())
}

#[test]
fn test_invalid_input2() -> Result<()> {
  let input = set_up()?;
  let result = EdgeNGramTokenFilter::new(input, 2, 1, false);
  assert!(result.is_err_and(|err| matches!(err.kind(), LuceneErrorKind::IllegalArgument(_))));
  Ok(())
}

#[test]
fn test_invalid_input3() -> Result<()> {
  let input = set_up()?;
  let result = EdgeNGramTokenFilter::new(input, -1, 2, false);
  assert!(result.is_err_and(|err| matches!(err.kind(), LuceneErrorKind::IllegalArgument(_))));
  Ok(())
}

#[test]
fn test_front_unigram() -> Result<()> {
  let input = set_up()?;
  let mut filter = EdgeNGramTokenFilter::new(input, 1, 1, false)?;
  assert_token_stream_contents15(&mut filter, &["a"], Some(&[0]), Some(&[5]))
}

#[test]
fn test_oversized_ngrams() -> Result<()> {
  let input = set_up()?;
  let mut filter = EdgeNGramTokenFilter::new(input, 6, 6, false)?;
  assert_token_stream_contents15(&mut filter, &[], Some(&[]), Some(&[]))
}

#[test]
fn test_oversized_ngrams_preserve_original() -> Result<()> {
  let input = set_up()?;
  let mut filter = EdgeNGramTokenFilter::new(input, 6, 6, true)?;
  assert_token_stream_contents15(&mut filter, &["abcde"], Some(&[0]), Some(&[5]))
}

#[test]
fn test_preserve_original() -> Result<()> {
  let _input = set_up()?;
  let input_string = "a bcd efghi jk";
  {
    let ts = whitespace_mock_tokenizer(input_string)?;
    // Discard short terms and omit the original when only shorter prefixes fit.
    let mut filter = EdgeNGramTokenFilter::new(ts, 2, 3, false)?;
    assert_token_stream_contents17(
      &mut filter,
      &["bc", "bcd", "ef", "efg", "jk"],
      Some(&[2, 2, 6, 6, 12]),
      Some(&[5, 5, 11, 11, 14]),
      Some(&[2, 0, 1, 0, 1]),
    )?;
  }
  {
    let ts = whitespace_mock_tokenizer(input_string)?;
    // Preserve both the short term and the full long term, without duplicating in-range terms.
    let mut filter = EdgeNGramTokenFilter::new(ts, 2, 3, true)?;
    assert_token_stream_contents17(
      &mut filter,
      &["a", "bc", "bcd", "ef", "efg", "efghi", "jk"],
      Some(&[0, 2, 2, 6, 6, 6, 12]),
      Some(&[1, 5, 5, 11, 11, 11, 14]),
      Some(&[1, 1, 0, 1, 0, 0, 1]),
    )?;
  }
  Ok(())
}

#[test]
fn test_front_range_of_ngrams() -> Result<()> {
  let input = set_up()?;
  let mut filter = EdgeNGramTokenFilter::new(input, 1, 3, false)?;
  assert_token_stream_contents15(
    &mut filter,
    &["a", "ab", "abc"],
    Some(&[0, 0, 0]),
    Some(&[5, 5, 5]),
  )
}

#[test]
fn test_filter_positions() -> Result<()> {
  let _input = set_up()?;
  let input = whitespace_mock_tokenizer("abcde vwxyz")?;
  let mut filter = EdgeNGramTokenFilter::new(input, 1, 3, false)?;
  assert_token_stream_contents15(
    &mut filter,
    &["a", "ab", "abc", "v", "vw", "vwx"],
    Some(&[0, 0, 0, 6, 6, 6]),
    Some(&[5, 5, 5, 11, 11, 11]),
  )
}

struct PositionFilter<T> {
  input: T,
  started: bool,
}
impl<T: TokenStream> TokenStream for PositionFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if self.input.increment_token()? {
      // Give every token after the first a zero position increment.
      if self.started {
        self
          .input
          .get_attribute_source_mut()
          .set_position_increment(0)?;
      } else {
        self.started = true;
      }
      return Ok(true);
    }
    Ok(false)
  }
  fn reset(&mut self) -> Result<()> {
    self.input.reset()?;
    self.started = false;
    Ok(())
  }
  fn end(&mut self) -> Result<()> {
    self.input.end()
  }
  fn get_attribute_source(&self) -> &T::Attrs {
    self.input.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut T::Attrs {
    self.input.get_attribute_source_mut()
  }
}
impl<T: TokenStream> Closeable for PositionFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.input.close()
  }
}

#[test]
fn test_first_token_position_increment() -> Result<()> {
  let _input = set_up()?;
  let ts = whitespace_mock_tokenizer("a abc")?;
  let ts = PositionFilter {
    input: ts,
    started: false,
  };
  let mut filter = EdgeNGramTokenFilter::new(ts, 2, 3, false)?;
  // The first term “a” is too short for a bigram. The following “abc” has zero increment, so its
  // first prefix must inherit the skipped position.
  assert_token_stream_contents17(
    &mut filter,
    &["ab", "abc"],
    Some(&[2, 2]),
    Some(&[5, 5]),
    Some(&[1, 0]),
  )
}

#[test]
fn test_small_token_in_stream() -> Result<()> {
  let _input = set_up()?;
  let input = whitespace_mock_tokenizer("abc de fgh")?;
  let mut filter = EdgeNGramTokenFilter::new(input, 3, 3, false)?;
  assert_token_stream_contents15(&mut filter, &["abc", "fgh"], Some(&[0, 7]), Some(&[3, 10]))
}

#[test]
fn test_reset() -> Result<()> {
  let _input = set_up()?;
  let mut tokenizer = WhitespaceTokenizer::new()?;
  tokenizer.set_reader(StringReader::new("abcde").into())?;
  let mut filter = EdgeNGramTokenFilter::new(tokenizer, 1, 3, false)?;
  assert_token_stream_contents15(
    &mut filter,
    &["a", "ab", "abc"],
    Some(&[0, 0, 0]),
    Some(&[5, 5, 5]),
  )?;
  filter.set_reader(StringReader::new("abcde").into())?;
  assert_token_stream_contents15(
    &mut filter,
    &["a", "ab", "abc"],
    Some(&[0, 0, 0]),
    Some(&[5, 5, 5]),
  )
}

// Exercise random terms with varying prefix bounds and original-term preservation.
#[test]
fn test_random_strings() -> Result<()> {
  let _input = set_up()?;
  struct GramAnalyzer {
    stored_value: AnalyzerStoredValue,
    min: i32,
    max: i32,
    preserve_original: bool,
  }
  impl Analyzer for GramAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer =
        MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
      let filter =
        EdgeNGramTokenFilter::new(tokenizer, self.min, self.max, self.preserve_original)?;
      let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(filter);
      Ok(TokenStreamComponents::new(stream, None))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }
  crate::impl_analyzer_close!(GramAnalyzer);
  let mut rng = random();
  for _ in 0..10 {
    let min = TestUtil::next_int(&mut rng, 2, 10);
    let max = TestUtil::next_int(&mut rng, min, 20);
    let preserve_original = TestUtil::next_int(&mut rng, 0, 1) % 2 == 0;
    let mut a = Arc::new(GramAnalyzer {
      stored_value: AnalyzerStoredValue::global(),
      min,
      max,
      preserve_original,
    });
    check_random_data(&mut rng, &a, 10 * random_multiplier(), 20)?;
    Arc::get_mut(&mut a).expect("released analyzer").close()?;
  }
  Ok(())
}

#[test]
fn test_empty_term() -> Result<()> {
  let _input = set_up()?;
  struct EmptyTermAnalyzer {
    stored_value: AnalyzerStoredValue,
  }
  impl Analyzer for EmptyTermAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer = KeywordTokenizer::new()?;
      let filter = EdgeNGramTokenFilter::new(tokenizer, 2, 15, false)?;
      let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(filter);
      Ok(TokenStreamComponents::new(stream, None))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }
  crate::impl_analyzer_close!(EmptyTermAnalyzer);
  let mut rng = random();
  let mut a = EmptyTermAnalyzer {
    stored_value: AnalyzerStoredValue::global(),
  };
  let use_char_filter = rng.random();
  check_analysis_consistency1(&mut rng, &a, use_char_filter, "")?;
  a.close()
}

// Default unigram/bigram behavior for the contiguous LetterTokenizer input in test_graphs.
struct ShingleFilter<T> {
  input: T,
  att: Attributes,
  first: bool,
  bigram: bool,
}
impl<T> ShingleFilter<T> {
  fn new(input: T) -> Self {
    Self {
      input,
      att: Attributes::default(),
      first: true,
      bigram: false,
    }
  }
}
impl<T: TokenStream<Attrs = Attributes>> TokenStream for ShingleFilter<T> {
  type Attrs = Attributes;
  fn increment_token(&mut self) -> Result<bool> {
    if self.bigram {
      self.input.get_attribute_source().copy_to(&mut self.att)?;
    }
    if (self.first || self.bigram) && !self.input.increment_token()? {
      return Ok(false);
    }
    let next = self.input.get_attribute_source();
    if self.bigram {
      let start = self.att.start_offset()?;
      self.att.append_char(' ')?;
      self.att.append_str(Some(&next.to_string()))?;
      self.att.set_offset(start, next.end_offset()?)?;
      self.att.set_position_increment(0)?;
      self.att.set_position_length(2)?;
      self.att.set_type("shingle")?;
    } else {
      self.first = false;
      next.copy_to(&mut self.att)?;
    }
    self.bigram = !self.bigram;
    Ok(true)
  }
  fn reset(&mut self) -> Result<()> {
    self.input.reset()?;
    self.first = true;
    self.bigram = false;
    Ok(())
  }
  fn end(&mut self) -> Result<()> {
    self.input.end()?;
    self.input.get_attribute_source().copy_to(&mut self.att)
  }
  fn get_attribute_source(&self) -> &Attributes {
    &self.att
  }
  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    &mut self.att
  }
}
impl<T: TokenStream> Closeable for ShingleFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.input.close()
  }
}

#[test]
fn test_graphs() -> Result<()> {
  let _input = set_up()?;
  let mut tokenizer = LetterTokenizer::new()?;
  tokenizer.set_reader(StringReader::new("abc d efgh ij klmno p q").into())?;
  let tk = ShingleFilter::new(tokenizer);
  let mut filter = EdgeNGramTokenFilter::new(tk, 7, 10, false)?;
  assert_token_stream_contents19(
    &mut filter,
    &["efgh ij", "ij klmn", "ij klmno", "klmno p"],
    Some(&[6, 11, 11, 14]),
    Some(&[13, 19, 19, 21]),
    Some(&[3, 1, 0, 1]),
    Some(&[2, 2, 2, 2]),
    Some(23),
  )
}

#[test]
fn test_supplementary_characters() -> Result<()> {
  let _input = set_up()?;
  let mut rng = random();
  for _ in 0..20 {
    let s = TestUtil::random_unicode_string_with_len(&mut rng, 10);
    let count = s.chars().count();
    let min = TestUtil::next_int(&mut rng, 1, 3);
    let max = TestUtil::next_int(&mut rng, min, 10);
    let preserve = TestUtil::next_int(&mut rng, 0, 1) % 2 == 0;
    let mut input = KeywordTokenizer::new()?;
    input.set_reader(StringReader::new(&s).into())?;
    let mut tk = EdgeNGramTokenFilter::new(input, min, max, preserve)?;
    tk.reset()?;
    if count < min as usize && preserve {
      assert!(tk.increment_token()?);
      let att = tk.get_attribute_source();
      assert_eq!(0, att.start_offset()?);
      assert_eq!(s.encode_utf16().count() as i32, att.end_offset()?);
      assert_eq!(s, att.to_string());
    }
    for j in min as usize..=count.min(max as usize) {
      assert!(tk.increment_token()?);
      let att = tk.get_attribute_source();
      assert_eq!(0, att.start_offset()?);
      assert_eq!(s.encode_utf16().count() as i32, att.end_offset()?);
      assert_eq!(s.chars().take(j).collect::<String>(), att.to_string());
    }
    if count > max as usize && preserve {
      assert!(tk.increment_token()?);
      let att = tk.get_attribute_source();
      assert_eq!(0, att.start_offset()?);
      assert_eq!(s.encode_utf16().count() as i32, att.end_offset()?);
      assert_eq!(s, att.to_string());
    }
    assert!(!tk.increment_token()?);
    tk.close()?;
  }
  Ok(())
}

#[test]
fn test_end_position_increment() -> Result<()> {
  let _input = set_up()?;
  let source = whitespace_mock_tokenizer("seventeen one two three four")?;
  let mut input = EdgeNGramTokenFilter::new(source, 8, 8, false)?;
  input.reset()?;
  while input.increment_token()? {}
  input.end()?;
  assert_eq!(4, input.get_attribute_source().get_position_increment()?);
  Ok(())
}
