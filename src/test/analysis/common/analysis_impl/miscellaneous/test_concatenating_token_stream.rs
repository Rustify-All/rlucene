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
use crate::analysis::common::analysis_impl::miscellaneous::concatenating_token_stream::ConcatenatingTokenStream;
use crate::analysis::common::analysis_impl::miscellaneous::empty_token_stream::EmptyTokenStream;
use crate::core::analysis::token_attributes::char_term_attribute_impl::{
  CharTermAttributeImpl, EmptyAttributeImpl,
};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::analysis::token_stream::TokenStreamAttributes;
use crate::core::util::attribute_source::{AttributeBinding, AttributeKey, Attributes};
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents1, new_attribute_factory,
};
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::mock_tokenizer::{
  DEFAULT_MAX_TOKEN_LENGTH, MockTokenizer, WHITESPACE,
};
use crate::test_framework::core::analysis::token::with_range;
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestConcatenatingTokenStream;

#[test]
fn test_basic() -> Result<()> {
  let factory = new_attribute_factory()?;
  let mut first = MockTokenizer::with_automaton_and_att(
    random(),
    factory.clone_attributes()?,
    WHITESPACE.clone(),
    false,
    DEFAULT_MAX_TOKEN_LENGTH,
  );
  first.set_reader("first words ".into())?;
  let mut second = MockTokenizer::with_automaton_and_att(
    random(),
    factory.clone_attributes()?,
    WHITESPACE.clone(),
    false,
    DEFAULT_MAX_TOKEN_LENGTH,
  );
  second.set_reader("second words".into())?;
  let mut third = MockTokenizer::with_automaton_and_att(
    random(),
    factory,
    WHITESPACE.clone(),
    false,
    DEFAULT_MAX_TOKEN_LENGTH,
  );
  third.set_reader(" third words".into())?;
  let sources: Vec<Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>> = vec![
    Box::new(first),
    Box::new(second),
    Box::new(EmptyTokenStream::new()),
    Box::new(third),
  ];
  let mut ts = ConcatenatingTokenStream::new(sources)?;
  assert_token_stream_contents1(
    &mut ts,
    &["first", "words", "second", "words", "third", "words"],
    Some(&[0, 6, 12, 19, 25, 31]),
    Some(&[5, 11, 18, 24, 30, 36]),
    None,
    None,
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )?;
  // Replace the readers on the nonempty sources. Offsets and positions must start over on reuse.
  let sources = ts.sources_mut();
  sources[0].set_reader("first words ".into())?;
  sources[1].set_reader("second words".into())?;
  sources[3].set_reader(" third words".into())?;
  assert_token_stream_contents1(
    &mut ts,
    &["first", "words", "second", "words", "third", "words"],
    Some(&[0, 6, 12, 19, 25, 31]),
    Some(&[5, 11, 18, 24, 30, 36]),
    None,
    Some(&[1, 1, 1, 1, 1, 1]),
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )
}
// The first stream ends at offset 10 with two trailing positions. Thus "c" starts at 10 with
// increment 3. The last stream contributes its own trailing gap at end().
#[test]
fn test_offset_gaps() -> Result<()> {
  let cts1 = CannedTokenStream::with_offset_pos_inc(
    10,
    2,
    vec![with_range(Some("a"), 0, 1)?, with_range(Some("b"), 2, 3)?],
  );
  let cts2 = CannedTokenStream::with_offset_pos_inc(
    10,
    2,
    vec![with_range(Some("c"), 0, 1)?, with_range(Some("d"), 2, 3)?],
  );
  let mut ts = ConcatenatingTokenStream::new(vec![cts1, cts2])?;
  assert_token_stream_contents1(
    &mut ts,
    &["a", "b", "c", "d"],
    Some(&[0, 2, 10, 12]),
    Some(&[1, 3, 11, 13]),
    None,
    Some(&[1, 1, 3, 1]),
    None,
    Some(20),
    Some(2),
    None,
    false,
    None,
    None,
  )
}
// The combined stream exposes both the payload from the first source and the flags from the
// second.
#[test]
fn test_inconsistent_attributes() -> Result<()> {
  let factory = new_attribute_factory()?;
  let mut first = MockTokenizer::with_automaton_and_att(
    random(),
    factory.clone_attributes()?,
    WHITESPACE.clone(),
    false,
    DEFAULT_MAX_TOKEN_LENGTH,
  );
  first.set_reader("first words ".into())?;
  first.get_attribute_source_mut().ensure_payload_attribute();
  let mut second = MockTokenizer::with_automaton_and_att(
    random(),
    factory,
    WHITESPACE.clone(),
    false,
    DEFAULT_MAX_TOKEN_LENGTH,
  );
  second.set_reader("second words".into())?;
  second.get_attribute_source_mut().ensure_flags_attribute();
  let mut ts = ConcatenatingTokenStream::new(vec![first, second])?;
  assert!(ts.get_attribute_source().has_attribute(AttributeKey::Flags));
  assert!(
    ts.get_attribute_source()
      .has_attribute(AttributeKey::Payload)
  );
  assert_token_stream_contents1(
    &mut ts,
    &["first", "words", "second", "words"],
    Some(&[0, 6, 12, 19]),
    Some(&[5, 11, 18, 24]),
    None,
    None,
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )
}
// Two implementations of the same attribute must agree on how its state is stored.
#[test]
fn test_inconsistent_attribute_factories() -> Result<()> {
  // Bind the term separately in the first source and use the packed implementation in the second.
  let mut separate = Attributes::new();
  separate.add_attribute_impl(
    CharTermAttributeImpl::<EmptyAttributeImpl>::new()?,
    [AttributeBinding::char_term()],
  );
  let first = MockTokenizer::with_att(random(), separate);
  let second = MockTokenizer::with_att(random(), Attributes::default());
  let error = ConcatenatingTokenStream::new(vec![first, second])
    .err()
    .expect("incompatible attributes");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}
