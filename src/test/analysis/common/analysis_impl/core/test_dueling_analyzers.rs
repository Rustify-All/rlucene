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
//! Compare the buffered letter tokenizer with a simple mock tokenizer. Both must use the same
//! Unicode definition of a letter so property differences cannot cause false failures.
use crate::analysis::common::analysis_impl::core::letter_tokenizer::LetterTokenizer;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::character::Character;
use crate::core::analysis::reader::{ReaderEnum, StringReader};
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::automation::automaton::Automaton;
use crate::core::util::automation::character_run_automaton::CharacterRunAutomaton;
use crate::core::util::automation::operations::Operations;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::new_attribute_factory;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_reader_wrapper::MockReaderWrapper;
use crate::test_framework::core::util::lucene_test_case::{at_least, random};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;
use std::sync::LazyLock;

#[allow(dead_code)] // for quick search
struct TestDuelingAnalyzers;

static JVM_LETTER: LazyLock<CharacterRunAutomaton> =
  LazyLock::new(|| before_class().expect("letter automaton"));

fn before_class() -> Result<CharacterRunAutomaton> {
  let mut single = Automaton::new();
  let initial = single.create_state()?;
  let accept = single.create_state()?;
  single.set_accept(accept, true);

  // Build an automaton matching Character's letter definition.
  for i in 0..=0x10ffff {
    if char::from_u32(i).is_some_and(Character::is_letter) {
      single.add_transition_label(initial, accept, i as i32)?;
    }
  }
  single.finish_state()?;
  let repeat = Operations::repeat(&single)?;
  CharacterRunAutomaton::new(repeat.into_owned())
}

#[derive(Default)]
struct LetterAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl Analyzer for LetterAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = LetterTokenizer::with_att(new_attribute_factory()?)?;
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(tokenizer)),
      None,
    ))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(LetterAnalyzer);

#[test]
fn test_letter_ascii() -> Result<()> {
  let mut rng = random();
  let mut left = MockAnalyzer::with_automaton(&mut rng, JVM_LETTER.clone(), false);
  let mut right = LetterAnalyzer::default();
  for _ in 0..200 {
    let s = TestUtil::random_simple_string(&mut rng);
    assert_equals(
      &s,
      left.token_stream("foo", new_string_reader(&mut rng, &s))?,
      right.token_stream("foo", new_string_reader(&mut rng, &s))?,
    )?;
  }
  left.close()?;
  right.close()
}

// Even a single run of letters can span more than one input buffer.
#[test]
fn test_letter_ascii_huge() -> Result<()> {
  let mut rng = random();
  let max_length = 8192; // twice the CharTokenizer I/O buffer size
  let mut left = MockAnalyzer::with_automaton(&mut rng, JVM_LETTER.clone(), false);
  left.set_max_token_length(255); // match CharTokenizer's default limit
  let mut right = LetterAnalyzer::default();
  let num_iterations = at_least(&mut rng, 10);
  for _ in 0..num_iterations {
    let s = TestUtil::random_simple_string_with_len(&mut rng, max_length);
    assert_equals(
      &s,
      left.token_stream("foo", new_string_reader(&mut rng, &s))?,
      right.token_stream("foo", new_string_reader(&mut rng, &s))?,
    )?;
  }
  left.close()?;
  right.close()
}

#[test]
fn test_letter_htmlish() -> Result<()> {
  let mut rng = random();
  let mut left = MockAnalyzer::with_automaton(&mut rng, JVM_LETTER.clone(), false);
  let mut right = LetterAnalyzer::default();
  for _ in 0..200 {
    let s = TestUtil::random_htmlish_string(&mut rng, 20);
    assert_equals(
      &s,
      left.token_stream("foo", new_string_reader(&mut rng, &s))?,
      right.token_stream("foo", new_string_reader(&mut rng, &s))?,
    )?;
  }
  left.close()?;
  right.close()
}

#[test]
fn test_letter_htmlish_huge() -> Result<()> {
  let mut rng = random();
  let max_length = 1024; // number of elements, not characters
  let mut left = MockAnalyzer::with_automaton(&mut rng, JVM_LETTER.clone(), false);
  left.set_max_token_length(255); // match CharTokenizer's default limit
  let mut right = LetterAnalyzer::default();
  let num_iterations = at_least(&mut rng, 10);
  for _ in 0..num_iterations {
    let s = TestUtil::random_htmlish_string(&mut rng, max_length);
    assert_equals(
      &s,
      left.token_stream("foo", new_string_reader(&mut rng, &s))?,
      right.token_stream("foo", new_string_reader(&mut rng, &s))?,
    )?;
  }
  left.close()?;
  right.close()
}

#[test]
fn test_letter_unicode() -> Result<()> {
  let mut rng = random();
  let mut left = MockAnalyzer::with_automaton(&mut random(), JVM_LETTER.clone(), false);
  let mut right = LetterAnalyzer::default();
  for _ in 0..200 {
    let s = TestUtil::random_unicode_string(&mut rng);
    assert_equals(
      &s,
      left.token_stream("foo", new_string_reader(&mut rng, &s))?,
      right.token_stream("foo", new_string_reader(&mut rng, &s))?,
    )?;
  }
  left.close()?;
  right.close()
}

#[test]
fn test_letter_unicode_huge() -> Result<()> {
  let mut rng = random();
  let max_length = 4300; // slightly larger than the CharTokenizer I/O buffer
  let mut left = MockAnalyzer::with_automaton(&mut rng, JVM_LETTER.clone(), false);
  left.set_max_token_length(255); // match CharTokenizer's default limit
  let mut right = LetterAnalyzer::default();
  let num_iterations = at_least(&mut rng, 10);
  for _ in 0..num_iterations {
    let s = TestUtil::random_unicode_string_with_len(&mut rng, max_length);
    assert_equals(
      &s,
      left.token_stream("foo", new_string_reader(&mut rng, &s))?,
      right.token_stream("foo", new_string_reader(&mut rng, &s))?,
    )?;
  }
  left.close()?;
  right.close()
}

// Compare the core token attributes and the final offset.
fn assert_equals<L: TokenStream<Attrs = Attributes>, R: TokenStream<Attrs = Attributes>>(
  s: &str,
  mut left: L,
  mut right: R,
) -> Result<()> {
  left.reset()?;
  right.reset()?;
  for key in [
    AttributeKey::CharTerm,
    AttributeKey::Offset,
    AttributeKey::PositionIncrement,
  ] {
    left
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[key]);
    right
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[key]);
  }
  while left.increment_token()? {
    assert!(
      right.increment_token()?,
      "wrong number of tokens for input: {s}"
    );
    let l = left.get_attribute_source();
    let r = right.get_attribute_source();
    assert_eq!(
      l.to_string(),
      r.to_string(),
      "wrong term text for input: {s}"
    );
    assert_eq!(
      l.get_position_increment()?,
      r.get_position_increment()?,
      "wrong position for input: {s}"
    );
    assert_eq!(
      l.start_offset()?,
      r.start_offset()?,
      "wrong start offset for input: {s}"
    );
    assert_eq!(
      l.end_offset()?,
      r.end_offset()?,
      "wrong end offset for input: {s}"
    );
  }
  assert!(
    !right.increment_token()?,
    "wrong number of tokens for input: {s}"
  );
  left.end()?;
  right.end()?;
  assert_eq!(
    left.get_attribute_source().end_offset()?,
    right.get_attribute_source().end_offset()?,
    "wrong final offset for input: {s}"
  );
  left.close()?;
  right.close()
}

fn new_string_reader<R: RngExt>(rng: &mut R, s: &str) -> ReaderEnum {
  let reader = StringReader::new(s);
  if rng.random() {
    ReaderEnum::MockReaderWrapper(MockReaderWrapper::new(rng.random(), reader))
  } else {
    reader.into()
  }
}
