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
  keyword_tokenizer::KeywordTokenizer, letter_tokenizer::LetterTokenizer,
  whitespace_tokenizer::WhitespaceTokenizer,
};
use crate::analysis::common::analysis_impl::util::char_tokenizer::{
  CharTokenizerBase, from_separator_char_predicate, from_token_char_predicate,
};
use crate::core::analysis::character::Character;
use crate::core::analysis::lower_case_filter::LowerCaseFilter;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12 as assert_contents, new_attribute_factory,
};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use rand::RngExt;
#[allow(dead_code)] // for quick search
struct TestCharTokenizers;

// Check that a supplementary letter spanning the original Lucene test boundary survives
// conversion to a scalar and tokenization.
#[test]
fn test_read_supplementary_chars() -> Result<()> {
  // Vary the input length and separate every tenth group with a space.
  let mut builder = Vec::new();
  let num = (1024 + random().random_range(0..1024)) * random_multiplier();
  for i in 1..num {
    builder.extend("\u{1041c}abc".encode_utf16());
    if i % 10 == 0 {
      builder.push(u16::from(b' '));
    }
  }
  // Place the two UTF-16 units on opposite sides of offset 1024. The Rust reader then processes
  // the decoded string one scalar at a time.
  builder.splice(1023..1023, "\u{1041c}".encode_utf16());
  let text = String::from_utf16(&builder).unwrap();
  let mut tokenizer = LetterTokenizer::with_att(new_attribute_factory()?)?;
  tokenizer.set_reader(StringReader::new(&text).into())?;
  let expected = text.to_lowercase();
  assert_contents(
    &mut LowerCaseFilter::new(tokenizer),
    &expected.split_terminator(' ').collect::<Vec<_>>(),
  )
}

// Vary the prefix so the term buffer may need to grow at a supplementary letter. It occupies one
// Rust char and contributes two UTF-16 units.
#[test]
fn test_extend_char_buffer() -> Result<()> {
  for i in 0..40 {
    let mut builder = "a".repeat(1 + i);
    builder.push_str("\u{1041c}abc");
    let mut tokenizer = LetterTokenizer::with_att(new_attribute_factory()?)?;
    tokenizer.set_reader(StringReader::new(&builder).into())?;
    assert_contents(
      &mut LowerCaseFilter::new(tokenizer),
      &[&builder.to_lowercase()],
    )?;
  }
  Ok(())
}

// Two adjacent copies must split at the default limit of 255 UTF-16 units.
#[test]
fn test_max_word_length() -> Result<()> {
  let builder = "A".repeat(255);
  let mut tokenizer = LetterTokenizer::with_att(new_attribute_factory()?)?;
  tokenizer.set_reader(StringReader::new(builder.repeat(2)).into())?;
  assert_contents(
    &mut LowerCaseFilter::new(tokenizer),
    &[&builder.to_lowercase(), &builder.to_lowercase()],
  )
}

// Verify explicit length limits, invalid settings and terms that span more than one refill.
#[test]
fn test_custom_max_token_length() -> Result<()> {
  fn invalid<T>(result: Result<T>, length: i32) {
    let Err(e) = result else {
      panic!("accepted invalid length")
    };
    let LuceneErrorKind::IllegalArgument(cause) = e.kind() else {
      panic!("{e}")
    };
    assert_eq!(
      format!("maxTokenLen must be greater than 0 and less than 1048576 passed: {length}"),
      cause.message
    );
  }
  let builder = "A".repeat(100);
  let mut tokenizer = LetterTokenizer::with_max_token_len_and_att(new_attribute_factory()?, 100)?;
  // Pass two adjacent copies without adding a separator at the expected split.
  tokenizer.set_reader(StringReader::new(builder.repeat(2)).into())?;
  assert_contents(
    &mut LowerCaseFilter::new(tokenizer),
    &[&builder.to_lowercase(), &builder.to_lowercase()],
  )?;
  invalid(
    LetterTokenizer::with_max_token_len_and_att(new_attribute_factory()?, -1),
    -1,
  );
  let mut tokenizer = LetterTokenizer::with_max_token_len_and_att(new_attribute_factory()?, 100)?;
  tokenizer.set_reader(StringReader::new(builder.repeat(2)).into())?;
  assert_contents(&mut tokenizer, &[&builder, &builder])?;

  // A token longer than 255.
  let builder = "Z".repeat(500);
  let mut tokenizer = LetterTokenizer::with_max_token_len_and_att(new_attribute_factory()?, 500)?;
  tokenizer.set_reader(StringReader::new(&builder).into())?;
  assert_contents(&mut tokenizer, &[&builder])?;

  // Six hundred eight-character blocks give 4,800 characters, longer than the 4,096-character
  // input buffer.
  let builder = "aUrOkIjq".repeat(600);
  invalid(
    LetterTokenizer::with_max_token_len_and_att(new_attribute_factory()?, 0),
    0,
  );
  invalid(
    LetterTokenizer::with_max_token_len_and_att(new_attribute_factory()?, 10_000_000),
    10_000_000,
  );
  let mut tokenizer = LetterTokenizer::with_max_token_len_and_att(new_attribute_factory()?, 4800)?;
  tokenizer.set_reader(StringReader::new(&builder).into())?;
  assert_contents(
    &mut LowerCaseFilter::new(tokenizer),
    &[&builder.to_lowercase()],
  )?;

  invalid(
    KeywordTokenizer::with_att_and_buffer_size(new_attribute_factory()?, 0),
    0,
  );
  invalid(
    KeywordTokenizer::with_att_and_buffer_size(new_attribute_factory()?, 10_000_000),
    10_000_000,
  );
  let mut tokenizer = KeywordTokenizer::with_att_and_buffer_size(new_attribute_factory()?, 4800)?;
  tokenizer.set_reader(StringReader::new(&builder).into())?;
  assert_contents(&mut tokenizer, &[&builder])?;

  invalid(
    LetterTokenizer::with_max_token_len_and_att(new_attribute_factory()?, 0),
    0,
  );
  invalid(
    LetterTokenizer::with_max_token_len_and_att(new_attribute_factory()?, 2_000_000),
    2_000_000,
  );
  let mut tokenizer = LetterTokenizer::with_max_token_len_and_att(new_attribute_factory()?, 4800)?;
  tokenizer.set_reader(StringReader::new(&builder).into())?;
  assert_contents(&mut tokenizer, &[&builder])?;

  invalid(
    WhitespaceTokenizer::with_max_token_len_and_att(new_attribute_factory()?, 0),
    0,
  );
  invalid(
    WhitespaceTokenizer::with_max_token_len_and_att(new_attribute_factory()?, 3_000_000),
    3_000_000,
  );
  let mut tokenizer =
    WhitespaceTokenizer::with_max_token_len_and_att(new_attribute_factory()?, 4800)?;
  tokenizer.set_reader(StringReader::new(&builder).into())?;
  assert_contents(&mut tokenizer, &[&builder])
}

// A supplementary letter starting at unit 255 takes the token to 256 units. Keep it whole.
#[test]
fn test_max_word_length_with_supplementary() -> Result<()> {
  let mut builder = "A".repeat(254);
  builder.push('\u{1041c}');
  let mut tokenizer = LetterTokenizer::with_att(new_attribute_factory()?)?;
  tokenizer.set_reader(StringReader::new(builder.repeat(2)).into())?;
  assert_contents(
    &mut LowerCaseFilter::new(tokenizer),
    &[&builder.to_lowercase(), &builder.to_lowercase()],
  )
}

fn is_whitespace(cp: i32) -> bool {
  char::from_u32(cp as u32).is_some_and(|ch| !WhitespaceTokenizer.is_token_char(&ch))
}

#[test]
fn test_definition_using_method_reference1() -> Result<()> {
  let reader = StringReader::new("Tokenizer Test");
  let mut tokenizer = from_separator_char_predicate(is_whitespace)?;
  tokenizer.set_reader(reader.into())?;
  assert_contents(&mut tokenizer, &["Tokenizer", "Test"])
}

#[test]
fn test_definition_using_method_reference2() -> Result<()> {
  let reader = StringReader::new("Tokenizer(Test)");
  let mut tokenizer =
    from_token_char_predicate(|cp| char::from_u32(cp as u32).is_some_and(Character::is_letter))?;
  tokenizer.set_reader(reader.into())?;
  assert_contents(&mut tokenizer, &["Tokenizer", "Test"])
}

#[test]
fn test_definition_using_lambda() -> Result<()> {
  let reader = StringReader::new("Tokenizer\u{a0}Test Foo");
  let mut tokenizer = from_separator_char_predicate(|c| c == 0xa0 || is_whitespace(c))?;
  tokenizer.set_reader(reader.into())?;
  assert_contents(&mut tokenizer, &["Tokenizer", "Test", "Foo"])
}
