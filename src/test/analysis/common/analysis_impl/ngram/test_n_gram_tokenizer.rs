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
use crate::analysis::common::analysis_impl::ngram::n_gram_tokenizer::{
  NGramTokenizer, NGramTokenizerBase,
};
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents6, assert_token_stream_contents16, check_random_data,
};
use crate::test_framework::core::util::lucene_test_case::{
  is_night_mode, random, random_multiplier,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::{Rng, RngExt};
use std::sync::Arc;

/// Tests [`NGramTokenizer`] for correctness.
#[allow(dead_code)] // for quick search
struct TestNGramTokenizer;

fn set_up() -> StringReader {
  StringReader::new("abcde")
}

#[test]
fn test_invalid_input() {
  let _input = set_up();
  let result = NGramTokenizer::with_grams(2, 1);
  assert!(matches!(
    result.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
}

#[test]
fn test_invalid_input2() {
  let input = set_up();
  let result = NGramTokenizer::with_grams(0, 1).and_then(|mut tok| tok.set_reader(input.into()));
  assert!(matches!(
    result.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
}

#[test]
fn test_unigrams() -> Result<()> {
  let input = set_up();
  let mut tokenizer = NGramTokenizer::with_grams(1, 1)?;
  tokenizer.set_reader(input.into())?;
  assert_token_stream_contents16(
    &mut tokenizer,
    &["a", "b", "c", "d", "e"],
    Some(&[0, 1, 2, 3, 4]),
    Some(&[1, 2, 3, 4, 5]),
    Some(5), // Final offset of "abcde".
  )
}

#[test]
fn test_bigrams() -> Result<()> {
  let input = set_up();
  let mut tokenizer = NGramTokenizer::with_grams(2, 2)?;
  tokenizer.set_reader(input.into())?;
  assert_token_stream_contents16(
    &mut tokenizer,
    &["ab", "bc", "cd", "de"],
    Some(&[0, 1, 2, 3]),
    Some(&[2, 3, 4, 5]),
    Some(5), // Final offset of "abcde".
  )
}

#[test]
fn test_ngrams() -> Result<()> {
  let input = set_up();
  let mut tokenizer = NGramTokenizer::with_grams(1, 3)?;
  tokenizer.set_reader(input.into())?;
  assert_token_stream_contents6(
    &mut tokenizer,
    &[
      "a", "ab", "abc", "b", "bc", "bcd", "c", "cd", "cde", "d", "de", "e",
    ],
    Some(&[0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 4]),
    Some(&[1, 2, 3, 2, 3, 4, 3, 4, 5, 4, 5, 5]),
    None,
    None,
    None,
    Some(5), // Final offset of "abcde".
    false,
  )
}

#[test]
fn test_oversized_ngrams() -> Result<()> {
  let input = set_up();
  let mut tokenizer = NGramTokenizer::with_grams(6, 7)?;
  tokenizer.set_reader(input.into())?;
  // The final offset of "abcde" is 5 even when no gram fits.
  assert_token_stream_contents16(&mut tokenizer, &[], Some(&[]), Some(&[]), Some(5))
}

#[test]
fn test_reset() -> Result<()> {
  let input = set_up();
  let mut tokenizer = NGramTokenizer::with_grams(1, 1)?;
  tokenizer.set_reader(input.into())?;
  assert_token_stream_contents16(
    &mut tokenizer,
    &["a", "b", "c", "d", "e"],
    Some(&[0, 1, 2, 3, 4]),
    Some(&[1, 2, 3, 4, 5]),
    Some(5), // Final offset of "abcde".
  )?;
  tokenizer.set_reader(StringReader::new("abcde").into())?;
  assert_token_stream_contents16(
    &mut tokenizer,
    &["a", "b", "c", "d", "e"],
    Some(&[0, 1, 2, 3, 4]),
    Some(&[1, 2, 3, 4, 5]),
    Some(5), // Final offset of "abcde".
  )
}

/// Blast some random strings through the analyzer.
#[test]
fn test_random_strings() -> Result<()> {
  let _input = set_up();
  let mut random = random();
  let num_iters = if is_night_mode() { 10 } else { 1 };
  for _ in 0..num_iters {
    let min = TestUtil::next_int(&mut random, 2, 10);
    let max = TestUtil::next_int(&mut random, min, 20);

    struct NGramAnalyzer {
      min: i32,
      max: i32,
      stored_value: AnalyzerStoredValue,
    }

    impl Analyzer for NGramAnalyzer {
      fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
        let tokenizer = NGramTokenizer::with_grams(self.min, self.max)?;
        Ok(TokenStreamComponents::new(
          Box::new(tokenizer) as Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>,
          None,
        ))
      }

      fn stored_value(&self) -> &AnalyzerStoredValue {
        &self.stored_value
      }
    }
    crate::impl_analyzer_close!(NGramAnalyzer);

    let mut a = Arc::new(NGramAnalyzer {
      min,
      max,
      stored_value: AnalyzerStoredValue::global(),
    });
    check_random_data(&mut random, &a, 200 * random_multiplier(), 20)?;
    check_random_data(&mut random, &a, 10 * random_multiplier(), 1027)?;
    Arc::get_mut(&mut a)
      .expect("workers and the index writer are closed")
      .close()?;
  }
  Ok(())
}

fn test_n_grams_with_length<R: Rng>(
  random: &mut R,
  min_gram: i32,
  max_gram: i32,
  length: i32,
  non_token_chars: &str,
) -> Result<()> {
  let s: String = (0..length)
    .map(|_| {
      let letter = random.random_range(0..52u8);
      char::from(if letter < 26 {
        b'a' + letter
      } else {
        b'A' + letter - 26
      })
    })
    .collect();
  test_n_grams(min_gram, max_gram, &s, non_token_chars)
}

fn test_n_grams(min_gram: i32, max_gram: i32, s: &str, non_token_chars: &str) -> Result<()> {
  test_n_grams_with_edges(min_gram, max_gram, s, non_token_chars, false)
}

fn to_code_points(s: &str) -> Vec<char> {
  s.chars().collect()
}

fn is_token_char(non_token_chars: &str, code_point: char) -> bool {
  for cp in non_token_chars.chars() {
    if cp == code_point {
      return false;
    }
  }
  true
}

pub(super) fn test_n_grams_with_edges(
  min_gram: i32,
  max_gram: i32,
  s: &str,
  non_token_chars: &str,
  edges_only: bool,
) -> Result<()> {
  // Convert the string to code points.
  let code_points = to_code_points(s);
  let mut offsets = vec![0; code_points.len() + 1];
  for (i, cp) in code_points.iter().enumerate() {
    offsets[i + 1] = offsets[i] + cp.len_utf16() as i32;
  }
  struct NonTokenChars<'a>(&'a str);
  impl NGramTokenizerBase for NonTokenChars<'_> {
    fn is_token_char(&self, chr: char) -> bool {
      !self.0.contains(chr)
    }
  }
  let mut grams = NGramTokenizer::with_edges_only(
    min_gram,
    max_gram,
    edges_only,
    NonTokenChars(non_token_chars),
  )?;
  grams.set_reader(StringReader::new(s).into())?;
  let attrs = grams.get_attribute_source_mut();
  attrs.ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
  attrs.ensure_packed_token_attributes(&[AttributeKey::PositionIncrement]);
  attrs.ensure_packed_token_attributes(&[AttributeKey::PositionLength]);
  attrs.ensure_packed_token_attributes(&[AttributeKey::Offset]);
  grams.reset()?;
  for start in 0..code_points.len() {
    'next_gram: for end in
      start + min_gram as usize..=(start + max_gram as usize).min(code_points.len())
    {
      if edges_only && start > 0 && is_token_char(non_token_chars, code_points[start - 1]) {
        // Not on an edge.
        continue 'next_gram;
      }
      for &cp in &code_points[start..end] {
        if !is_token_char(non_token_chars, cp) {
          continue 'next_gram;
        }
      }
      assert!(grams.increment_token()?);
      let attrs = grams.get_attribute_source();
      assert_eq!(&code_points[start..end], to_code_points(&attrs.to_string()));
      assert_eq!(1, attrs.get_position_increment()?);
      assert_eq!(1, attrs.get_position_length()?);
      assert_eq!(offsets[start], attrs.start_offset()?);
      assert_eq!(offsets[end], attrs.end_offset()?);
    }
  }
  assert!(!grams.increment_token()?);
  grams.end()?;
  assert_eq!(
    s.encode_utf16().count() as i32,
    grams.get_attribute_source().start_offset()?
  );
  assert_eq!(
    s.encode_utf16().count() as i32,
    grams.get_attribute_source().end_offset()?
  );
  Ok(())
}

#[test]
fn test_large_input() -> Result<()> {
  let _input = set_up();
  let mut random = random();
  // Test sliding.
  let min_gram = TestUtil::next_int(&mut random, 1, 100);
  let max_gram = TestUtil::next_int(&mut random, min_gram, 100);
  let length = TestUtil::next_int(&mut random, 3 * 1024, 4 * 1024);
  test_n_grams_with_length(&mut random, min_gram, max_gram, length, "")
}

#[test]
fn test_large_max_gram() -> Result<()> {
  let _input = set_up();
  let mut random = random();
  // Test sliding with max_gram > 1024.
  let min_gram = TestUtil::next_int(&mut random, 1290, 1300);
  let max_gram = TestUtil::next_int(&mut random, min_gram, 1300);
  let length = TestUtil::next_int(&mut random, 3 * 1024, 4 * 1024);
  test_n_grams_with_length(&mut random, min_gram, max_gram, length, "")
}

#[test]
fn test_pre_tokenization() -> Result<()> {
  let _input = set_up();
  let mut random = random();
  let min_gram = TestUtil::next_int(&mut random, 1, 100);
  let max_gram = TestUtil::next_int(&mut random, min_gram, 100);
  let length = TestUtil::next_int(&mut random, 0, 4 * 1024);
  test_n_grams_with_length(&mut random, min_gram, max_gram, length, "a")
}

#[test]
fn test_heavy_pre_tokenization() -> Result<()> {
  let _input = set_up();
  let mut random = random();
  let min_gram = TestUtil::next_int(&mut random, 1, 100);
  let max_gram = TestUtil::next_int(&mut random, min_gram, 100);
  let length = TestUtil::next_int(&mut random, 0, 4 * 1024);
  test_n_grams_with_length(&mut random, min_gram, max_gram, length, "abcdef")
}

#[test]
fn test_few_token_chars() -> Result<()> {
  let _input = set_up();
  let mut random = random();
  let mut chrs = vec![' '; TestUtil::next_int(&mut random, 4000, 5000) as usize];
  for ch in &mut chrs {
    if random.random::<f32>() < 0.1 {
      *ch = 'a';
    }
  }
  let min_gram = TestUtil::next_int(&mut random, 1, 2);
  let max_gram = TestUtil::next_int(&mut random, min_gram, 2);
  test_n_grams(min_gram, max_gram, &chrs.iter().collect::<String>(), " ")
}

#[test]
fn test_full_utf8_range() -> Result<()> {
  let _input = set_up();
  let mut random = random();
  let min_gram = TestUtil::next_int(&mut random, 1, 100);
  let max_gram = TestUtil::next_int(&mut random, min_gram, 100);
  let s = TestUtil::random_unicode_string_with_len(&mut random, 4 * 1024);
  test_n_grams(min_gram, max_gram, &s, "")?;
  test_n_grams(min_gram, max_gram, &s, "abcdef")
}
