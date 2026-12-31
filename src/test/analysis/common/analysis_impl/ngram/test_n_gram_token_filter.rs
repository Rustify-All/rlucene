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
use crate::analysis::common::analysis_impl::core::{
  keyword_tokenizer::KeywordTokenizer, whitespace_tokenizer::WhitespaceTokenizer,
};
use crate::analysis::common::analysis_impl::miscellaneous::ascii_folding_filter::ASCIIFoldingFilter;
use crate::analysis::common::analysis_impl::ngram::n_gram_token_filter::NGramTokenFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::{AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to1, assert_token_stream_contents6, assert_token_stream_contents15,
  assert_token_stream_contents17, check_analysis_consistency1, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::{RngExt, rngs::StdRng};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestNGramTokenFilter;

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
  let result = NGramTokenFilter::new(input, 2, 1, false);
  assert!(result.is_err_and(|err| matches!(err.kind(), LuceneErrorKind::IllegalArgument(_))));
  Ok(())
}

#[test]
fn test_invalid_input2() -> Result<()> {
  let input = set_up()?;
  let result = NGramTokenFilter::new(input, 0, 1, false);
  assert!(result.is_err_and(|err| matches!(err.kind(), LuceneErrorKind::IllegalArgument(_))));
  Ok(())
}

#[test]
fn test_unigrams() -> Result<()> {
  let input = set_up()?;
  let mut filter = NGramTokenFilter::new(input, 1, 1, false)?;
  assert_token_stream_contents17(
    &mut filter,
    &["a", "b", "c", "d", "e"],
    Some(&[0, 0, 0, 0, 0]),
    Some(&[5, 5, 5, 5, 5]),
    Some(&[1, 0, 0, 0, 0]),
  )
}

#[test]
fn test_bigrams() -> Result<()> {
  let input = set_up()?;
  let mut filter = NGramTokenFilter::new(input, 2, 2, false)?;
  assert_token_stream_contents17(
    &mut filter,
    &["ab", "bc", "cd", "de"],
    Some(&[0, 0, 0, 0]),
    Some(&[5, 5, 5, 5]),
    Some(&[1, 0, 0, 0]),
  )
}

#[test]
fn test_ngrams() -> Result<()> {
  let input = set_up()?;
  let mut filter = NGramTokenFilter::new(input, 1, 3, false)?;
  assert_token_stream_contents6(
    &mut filter,
    &[
      "a", "ab", "abc", "b", "bc", "bcd", "c", "cd", "cde", "d", "de", "e",
    ],
    Some(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
    Some(&[5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5]),
    None,
    Some(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
    None,
    None,
    false,
  )
}

#[test]
fn test_ngrams_no_increment() -> Result<()> {
  let input = set_up()?;
  let mut filter = NGramTokenFilter::new(input, 1, 3, false)?;
  assert_token_stream_contents6(
    &mut filter,
    &[
      "a", "ab", "abc", "b", "bc", "bcd", "c", "cd", "cde", "d", "de", "e",
    ],
    Some(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
    Some(&[5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5]),
    None,
    Some(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
    None,
    None,
    false,
  )
}

#[test]
fn test_oversized_ngrams() -> Result<()> {
  let input = set_up()?;
  let mut filter = NGramTokenFilter::new(input, 6, 7, false)?;
  assert_token_stream_contents15(&mut filter, &[], Some(&[]), Some(&[]))
}

#[test]
fn test_oversized_ngrams_preserve_original() -> Result<()> {
  let input = set_up()?;
  let mut filter = NGramTokenFilter::new(input, 6, 6, true)?;
  assert_token_stream_contents15(&mut filter, &["abcde"], Some(&[0]), Some(&[5]))
}

#[test]
fn test_small_token_in_stream() -> Result<()> {
  let _input = set_up()?;
  let input = whitespace_mock_tokenizer("abc de fgh")?;
  let mut filter = NGramTokenFilter::new(input, 3, 3, false)?;
  assert_token_stream_contents17(
    &mut filter,
    &["abc", "fgh"],
    Some(&[0, 7]),
    Some(&[3, 10]),
    Some(&[1, 2]),
  )
}

#[test]
fn test_small_token_in_stream_preserve_original() -> Result<()> {
  let _input = set_up()?;
  let input = whitespace_mock_tokenizer("abc de fgh")?;
  let mut filter = NGramTokenFilter::new(input, 3, 3, true)?;
  assert_token_stream_contents17(
    &mut filter,
    &["abc", "de", "fgh"],
    Some(&[0, 4, 7]),
    Some(&[3, 6, 10]),
    Some(&[1, 1, 1]),
  )
}

#[test]
fn test_reset() -> Result<()> {
  let _input = set_up()?;
  let mut tokenizer = WhitespaceTokenizer::new()?;
  tokenizer.set_reader(StringReader::new("abcde").into())?;
  let mut filter = NGramTokenFilter::new(tokenizer, 1, 1, false)?;
  assert_token_stream_contents17(
    &mut filter,
    &["a", "b", "c", "d", "e"],
    Some(&[0, 0, 0, 0, 0]),
    Some(&[5, 5, 5, 5, 5]),
    Some(&[1, 0, 0, 0, 0]),
  )?;
  filter.set_reader(StringReader::new("abcde").into())?;
  assert_token_stream_contents17(
    &mut filter,
    &["a", "b", "c", "d", "e"],
    Some(&[0, 0, 0, 0, 0]),
    Some(&[5, 5, 5, 5, 5]),
    Some(&[1, 0, 0, 0, 0]),
  )
}

#[test]
fn test_keep_short_term_keep_long_term() -> Result<()> {
  let _input = set_up()?;
  let input_string = "a bcd efghi jk";
  {
    let ts = whitespace_mock_tokenizer(input_string)?;
    // With preservation disabled, emit only grams inside the selected range.
    let mut filter = NGramTokenFilter::new(ts, 2, 3, false)?;
    assert_token_stream_contents17(
      &mut filter,
      &[
        "bc", "bcd", "cd", "ef", "efg", "fg", "fgh", "gh", "ghi", "hi", "jk",
      ],
      Some(&[2, 2, 2, 6, 6, 6, 6, 6, 6, 6, 12]),
      Some(&[5, 5, 5, 11, 11, 11, 11, 11, 11, 11, 14]),
      Some(&[2, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1]),
    )?;
  }
  {
    let ts = whitespace_mock_tokenizer(input_string)?;
    // Preserve terms shorter than the minimum and include full terms longer than the maximum.
    let mut filter = NGramTokenFilter::new(ts, 2, 3, true)?;
    assert_token_stream_contents17(
      &mut filter,
      &[
        "a", "bc", "bcd", "cd", "ef", "efg", "fg", "fgh", "gh", "ghi", "hi", "efghi", "jk",
      ],
      Some(&[0, 2, 2, 2, 6, 6, 6, 6, 6, 6, 6, 6, 12]),
      Some(&[1, 5, 5, 5, 11, 11, 11, 11, 11, 11, 11, 11, 14]),
      Some(&[1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1]),
    )?;
  }
  Ok(())
}

#[test]
fn test_invalid_offsets() -> Result<()> {
  let _input = set_up()?;
  // LUCENE-3642: folding æ to ae changes the term length. Preserve the original offsets.
  struct FoldedAnalyzer {
    stored_value: AnalyzerStoredValue,
  }
  impl Analyzer for FoldedAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer =
        MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
      let folded = ASCIIFoldingFilter::new(tokenizer);
      let filter = NGramTokenFilter::new(folded, 2, 2, false)?;
      let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(filter);
      Ok(TokenStreamComponents::new(stream, None))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }
  crate::impl_analyzer_close!(FoldedAnalyzer);
  let mut analyzer = FoldedAnalyzer {
    stored_value: AnalyzerStoredValue::global(),
  };
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "mosfellsbær",
    &[
      "mo", "os", "sf", "fe", "el", "ll", "ls", "sb", "ba", "ae", "er",
    ],
    Some(&[0; 11]),
    Some(&[11; 11]),
    None,
    Some(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
  )?;
  analyzer.close()
}

#[test]
fn test_end_position_increment() -> Result<()> {
  let _input = set_up()?;
  let source = whitespace_mock_tokenizer("seventeen one two three four")?;
  let mut input = NGramTokenFilter::new(source, 8, 8, false)?;
  input.reset()?;
  while input.increment_token()? {}
  input.end()?;
  assert_eq!(4, input.get_attribute_source().get_position_increment()?);
  Ok(())
}

// Exercise random terms, gram bounds and settings for preserving the input.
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
      let filter = NGramTokenFilter::new(tokenizer, self.min, self.max, self.preserve_original)?;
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
      let filter = NGramTokenFilter::new(tokenizer, 2, 15, false)?;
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
    let mut tk = NGramTokenFilter::new(input, min, max, preserve)?;
    tk.reset()?;
    if count < min as usize && preserve {
      assert!(tk.increment_token()?);
      let att = tk.get_attribute_source();
      assert_eq!(0, att.start_offset()?);
      assert_eq!(s.encode_utf16().count() as i32, att.end_offset()?);
      assert_eq!(s, att.to_string());
    }
    for start in 0..count {
      for end in start + min as usize..=count.min(start + max as usize) {
        assert!(tk.increment_token()?);
        let att = tk.get_attribute_source();
        assert_eq!(0, att.start_offset()?);
        assert_eq!(s.encode_utf16().count() as i32, att.end_offset()?);
        assert_eq!(
          s.chars().skip(start).take(end - start).collect::<String>(),
          att.to_string()
        );
      }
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
