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
use super::test_n_gram_tokenizer::test_n_grams_with_edges;
use crate::analysis::common::analysis_impl::ngram::edge_n_gram_tokenizer::EdgeNGramTokenizer;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::Attributes;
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

#[allow(dead_code)] // for quick search
struct TestEdgeNGramTokenizer;

fn set_up() -> StringReader {
  StringReader::new("abcde")
}

#[test]
fn test_invalid_input() {
  let input = set_up();
  let result = EdgeNGramTokenizer::new(0, 0).and_then(|mut tok| tok.set_reader(input.into()));
  assert!(matches!(
    result.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
}

#[test]
fn test_invalid_input2() {
  let input = set_up();
  let result = EdgeNGramTokenizer::new(2, 1).and_then(|mut tok| tok.set_reader(input.into()));
  assert!(matches!(
    result.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
}

#[test]
fn test_invalid_input3() {
  let input = set_up();
  let result = EdgeNGramTokenizer::new(-1, 2).and_then(|mut tok| tok.set_reader(input.into()));
  assert!(matches!(
    result.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
}

#[test]
fn test_front_unigram() -> Result<()> {
  let input = set_up();
  let mut tokenizer = EdgeNGramTokenizer::new(1, 1)?;
  tokenizer.set_reader(input.into())?;
  // The final offset covers all of abcde even though only a is emitted.
  assert_token_stream_contents16(&mut tokenizer, &["a"], Some(&[0]), Some(&[1]), Some(5))
}

#[test]
fn test_oversized_ngrams() -> Result<()> {
  let input = set_up();
  let mut tokenizer = EdgeNGramTokenizer::new(6, 6)?;
  tokenizer.set_reader(input.into())?;
  // No prefix fits, but the final offset must still cover abcde.
  assert_token_stream_contents16(&mut tokenizer, &[], Some(&[]), Some(&[]), Some(5))
}

#[test]
fn test_front_range_of_ngrams() -> Result<()> {
  let input = set_up();
  let mut tokenizer = EdgeNGramTokenizer::new(1, 3)?;
  tokenizer.set_reader(input.into())?;
  assert_token_stream_contents16(
    &mut tokenizer,
    &["a", "ab", "abc"],
    Some(&[0, 0, 0]),
    Some(&[1, 2, 3]),
    // The input ends at 5 even though the longest prefix ends at 3.
    Some(5),
  )
}

#[test]
fn test_reset() -> Result<()> {
  let input = set_up();
  let mut tokenizer = EdgeNGramTokenizer::new(1, 3)?;
  tokenizer.set_reader(input.into())?;
  assert_token_stream_contents16(
    &mut tokenizer,
    &["a", "ab", "abc"],
    Some(&[0, 0, 0]),
    Some(&[1, 2, 3]),
    // Final offset of abcde before reuse.
    Some(5),
  )?;
  tokenizer.set_reader(StringReader::new("abcde").into())?;
  assert_token_stream_contents16(
    &mut tokenizer,
    &["a", "ab", "abc"],
    Some(&[0, 0, 0]),
    Some(&[1, 2, 3]),
    // The second reader must also finish at the end of abcde.
    Some(5),
  )
}

// Check random input against the expected prefixes.
#[test]
fn test_random_strings() -> Result<()> {
  let _input = set_up();
  let mut random = random();
  let num_iters = if is_night_mode() { 10 } else { 1 };
  for _ in 0..num_iters {
    let min = TestUtil::next_int(&mut random, 2, 10);
    let max = TestUtil::next_int(&mut random, min, 20);

    struct EdgeNGramAnalyzer {
      min: i32,
      max: i32,
      stored_value: AnalyzerStoredValue,
    }

    impl Analyzer for EdgeNGramAnalyzer {
      fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
        let tokenizer = EdgeNGramTokenizer::new(self.min, self.max)?;
        Ok(TokenStreamComponents::new(
          Box::new(tokenizer) as Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>,
          None,
        ))
      }

      fn stored_value(&self) -> &AnalyzerStoredValue {
        &self.stored_value
      }
    }
    crate::impl_analyzer_close!(EdgeNGramAnalyzer);

    let mut a = Arc::new(EdgeNGramAnalyzer {
      min,
      max,
      stored_value: AnalyzerStoredValue::global(),
    });
    check_random_data(&mut random, &a, 100 * random_multiplier(), 20)?;
    check_random_data(&mut random, &a, 10 * random_multiplier(), 8192)?;
    Arc::get_mut(&mut a)
      .expect("workers and the index writer are closed")
      .close()?;
  }
  Ok(())
}

#[test]
fn test_tokenizer_positions() -> Result<()> {
  let _input = set_up();
  let mut tokenizer = EdgeNGramTokenizer::new(1, 3)?;
  tokenizer.set_reader(StringReader::new("abcde").into())?;
  assert_token_stream_contents6(
    &mut tokenizer,
    &["a", "ab", "abc"],
    Some(&[0, 0, 0]),
    Some(&[1, 2, 3]),
    None,
    Some(&[1, 1, 1]),
    None,
    None,
    false,
  )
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
  test_n_grams_with_edges(min_gram, max_gram, s, non_token_chars, true)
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
