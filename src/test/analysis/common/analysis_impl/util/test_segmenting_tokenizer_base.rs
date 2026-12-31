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
use crate::analysis::common::analysis_impl::util::segmenting_tokenizer_base::{
  IcuSentenceIterator, SegmentingTokenizerBase, SentenceTokenizer,
};
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::character::Character;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to1 as assert_offsets, assert_analyzes_to6 as assert_analyzes_to,
  check_random_data, new_attribute_factory,
};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::marker::PhantomData;
use std::sync::Arc;

struct TestSegmentingTokenizerBase {
  sentence: Arc<SentenceAnalyzer<WholeSentenceTokenizer>>,
  sentence_and_word: Arc<SentenceAnalyzer<SentenceAndWordTokenizer>>,
}

impl TestSegmentingTokenizerBase {
  fn set_up() -> Self {
    Self {
      sentence: Arc::new(SentenceAnalyzer(AnalyzerStoredValue::new(), PhantomData)),
      sentence_and_word: Arc::new(SentenceAnalyzer(AnalyzerStoredValue::new(), PhantomData)),
    }
  }
  fn tear_down(self) -> Result<()> {
    Arc::into_inner(self.sentence)
      .expect("released analyzer")
      .close()?;
    Arc::into_inner(self.sentence_and_word)
      .expect("released analyzer")
      .close()
  }
}

struct SentenceAnalyzer<S>(AnalyzerStoredValue, PhantomData<S>);
impl<S: SentenceTokenizer + Default + Send + Sync + 'static> Analyzer for SentenceAnalyzer<S> {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let mut att = new_attribute_factory()?;
    att.ensure_packed_token_attributes(&[
      AttributeKey::CharTerm,
      AttributeKey::Offset,
      AttributeKey::PositionIncrement,
    ]);
    let tokenizer =
      SegmentingTokenizerBase::with_att(att, IcuSentenceIterator::default(), S::default());
    let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(tokenizer);
    Ok(TokenStreamComponents::new(stream, None))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.0
  }
}
impl<S> Closeable for SentenceAnalyzer<S> {
  fn close(&mut self) -> Result<()> {
    self.0.close()
  }
}

// Emit whole sentences as terms and keep abbreviations inside their sentence.
#[test]
fn test_basics() -> Result<()> {
  let f = TestSegmentingTokenizerBase::set_up();
  let mut rng = random();
  let sentence = "The acronym for United States is U.S. but this doesn't end a sentence";
  assert_analyzes_to(&mut rng, &f.sentence, sentence, &[sentence])?;
  assert_analyzes_to(
    &mut rng,
    &f.sentence,
    "He said, \"Are you going?\" John shook his head.",
    &["He said, \"Are you going?\" ", "John shook his head."],
  )?;
  f.tear_down()
}

// The word tokenizer adds a position gap at the start of the second sentence.
#[test]
fn test_custom_attributes() -> Result<()> {
  let f = TestSegmentingTokenizerBase::set_up();
  assert_offsets(
    &mut random(),
    &f.sentence_and_word,
    "He said, \"Are you going?\" John shook his head.",
    &[
      "He", "said", "Are", "you", "going", "John", "shook", "his", "head",
    ],
    Some(&[0, 3, 10, 14, 18, 26, 31, 37, 41]),
    Some(&[2, 7, 13, 17, 23, 30, 36, 40, 45]),
    None,
    Some(&[1, 1, 1, 1, 1, 2, 1, 1, 1]),
  )?;
  f.tear_down()
}

// Reuse the word tokenizer across inputs and verify that sentence state is reset.
#[test]
fn test_reuse() -> Result<()> {
  let f = TestSegmentingTokenizerBase::set_up();
  let mut rng = random();
  assert_offsets(
    &mut rng,
    &f.sentence_and_word,
    "He said, \"Are you going?\"",
    &["He", "said", "Are", "you", "going"],
    Some(&[0, 3, 10, 14, 18]),
    Some(&[2, 7, 13, 17, 23]),
    None,
    Some(&[1, 1, 1, 1, 1]),
  )?;
  assert_offsets(
    &mut rng,
    &f.sentence_and_word,
    "John shook his head.",
    &["John", "shook", "his", "head"],
    Some(&[0, 5, 11, 15]),
    Some(&[4, 10, 14, 19]),
    None,
    Some(&[1, 1, 1, 1]),
  )?;
  f.tear_down()
}

// Check the final offset reported by end().
#[test]
fn test_end() -> Result<()> {
  let f = TestSegmentingTokenizerBase::set_up();
  let mut rng = random();
  // The base test checks the final offset including the trailing whitespace.
  assert_analyzes_to(
    &mut rng,
    &f.sentence_and_word,
    "John shook his head          ",
    &["John", "shook", "his", "head"],
  )?;
  assert_analyzes_to(
    &mut rng,
    &f.sentence_and_word,
    "John shook his head.          ",
    &["John", "shook", "his", "head"],
  )?;
  f.tear_down()
}

// Place the first word across a buffer boundary after a long run of line breaks.
#[test]
fn test_huge_doc() -> Result<()> {
  let f = TestSegmentingTokenizerBase::set_up();
  let mut input = "\n".repeat(4094);
  input.push_str("testing 1234");
  assert_analyzes_to(
    &mut random(),
    &f.sentence_and_word,
    &input,
    &["testing", "1234"],
  )?;
  f.tear_down()
}

// Without a safe boundary, the long run breaks into ten full buffers.
#[test]
fn test_huge_term() -> Result<()> {
  let f = TestSegmentingTokenizerBase::set_up();
  let input = "a".repeat(10240);
  let expected_token = "a".repeat(1024);
  assert_analyzes_to(
    &mut random(),
    &f.sentence,
    &input,
    &[expected_token.as_str(); 10],
  )?;
  f.tear_down()
}

// Check both sentence and word tokenization on random input.
#[test]
fn test_random_strings() -> Result<()> {
  let f = TestSegmentingTokenizerBase::set_up();
  check_random_data(&mut random(), &f.sentence, 200 * random_multiplier(), 20)?;
  check_random_data(
    &mut random(),
    &f.sentence_and_word,
    200 * random_multiplier(),
    20,
  )?;
  f.tear_down()
}

// The test token attributes hold scalar values while sentence offsets count UTF-16 units.
fn copy_buffer(att: &mut Attributes, text: &[u16]) -> Result<()> {
  let term = att.resize_buffer(text.len())?;
  let mut length = 0;
  for ch in char::decode_utf16(text.iter().copied()) {
    term[length] = ch.unwrap_or(char::REPLACEMENT_CHARACTER);
    length += 1;
  }
  att.set_length(length)?;
  Ok(())
}

// Return whole sentences as tokens.
#[derive(Default)]
struct WholeSentenceTokenizer {
  sentence_start: usize,
  sentence_end: usize,
  has_sentence: bool,
}
impl SentenceTokenizer for WholeSentenceTokenizer {
  fn set_next_sentence(&mut self, _buffer: &[u16], start: usize, end: usize) {
    self.sentence_start = start;
    self.sentence_end = end;
    self.has_sentence = true;
  }
  fn increment_word(
    &mut self,
    buffer: &[u16],
    offset: i32,
    input: &ReaderEnum,
    att: &mut Attributes,
  ) -> Result<bool> {
    if self.has_sentence {
      self.has_sentence = false;
      att.clear_attributes()?;
      copy_buffer(att, &buffer[self.sentence_start..self.sentence_end])?;
      att.set_offset(
        input.correct_offset(offset + self.sentence_start as i32),
        input.correct_offset(offset + self.sentence_end as i32),
      )?;
      Ok(true)
    } else {
      Ok(false)
    }
  }
}

// Add one position after a sentence boundary to inhibit exact phrase queries across sentences.
#[derive(Default)]
struct SentenceAndWordTokenizer {
  sentence_start: usize,
  sentence_end: usize,
  word_start: usize,
  word_end: usize,
  pos_boost: i32,
}
impl SentenceTokenizer for SentenceAndWordTokenizer {
  fn set_next_sentence(&mut self, _buffer: &[u16], start: usize, end: usize) {
    self.sentence_start = start;
    self.word_end = self.sentence_start;
    self.word_start = self.word_end;
    self.sentence_end = end;
    self.pos_boost += 1;
  }
  fn reset(&mut self) {
    // The next sentence increments this value. Start at -1 so the first word in the document gets
    // no extra position.
    self.pos_boost = -1;
  }
  fn increment_word(
    &mut self,
    buffer: &[u16],
    offset: i32,
    input: &ReaderEnum,
    att: &mut Attributes,
  ) -> Result<bool> {
    let is_letter_or_digit = |unit: u16| {
      char::from_u32(u32::from(unit))
        .is_some_and(|c| Character::is_letter(c) || Character::is_digit(c))
    };
    self.word_start = self.word_end;
    while self.word_start < self.sentence_end {
      if is_letter_or_digit(buffer[self.word_start]) {
        break;
      }
      self.word_start += 1;
    }
    if self.word_start == self.sentence_end {
      return Ok(false);
    }
    self.word_end = self.word_start + 1;
    while self.word_end < self.sentence_end && is_letter_or_digit(buffer[self.word_end]) {
      self.word_end += 1;
    }
    att.clear_attributes()?;
    copy_buffer(att, &buffer[self.word_start..self.word_end])?;
    att.set_offset(
      input.correct_offset(offset + self.word_start as i32),
      input.correct_offset(offset + self.word_end as i32),
    )?;
    att.set_position_increment(att.get_position_increment()? + self.pos_boost)?;
    self.pos_boost = 0;
    Ok(true)
  }
}
