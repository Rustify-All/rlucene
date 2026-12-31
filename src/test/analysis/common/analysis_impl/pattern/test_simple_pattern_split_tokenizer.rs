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
use crate::analysis::common::analysis_impl::charfilter::{
  mapping_char_filter::MappingCharFilter, normalize_char_map::Builder,
};
use crate::analysis::common::analysis_impl::pattern::simple_pattern_split_tokenizer::SimplePatternSplitTokenizer;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::automation::automaton::Automaton;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::LuceneErrorKind;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents18, check_random_data,
};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use crate::test_framework::core::util::test_util::TestUtil;
use std::sync::Arc;
#[allow(dead_code)] // for quick search
struct TestSimplePatternSplitTokenizer;

#[test]
fn test_greedy() -> Result<()> {
  let mut t = SimplePatternSplitTokenizer::new("(foo)+")?;
  t.set_reader("bar foofoo baz".into())?;
  assert_token_stream_contents18(
    &mut t,
    &["bar ", " baz"],
    Some(&[0, 10]),
    Some(&[4, 14]),
    None,
    None,
  )
}

#[test]
fn test_back_to_back() -> Result<()> {
  let mut t = SimplePatternSplitTokenizer::new("foo")?;
  t.set_reader("bar foofoo baz".into())?;
  assert_token_stream_contents18(
    &mut t,
    &["bar ", " baz"],
    Some(&[0, 10]),
    Some(&[4, 14]),
    None,
    None,
  )
}

#[test]
fn test_big_lookahead() -> Result<()> {
  let mut b = "a".repeat(100);
  b.push('b');
  let mut t = SimplePatternSplitTokenizer::new(&b)?;
  let b = "a".repeat(200);
  t.set_reader(b.as_str().into())?;
  t.reset()?;
  assert!(t.increment_token()?);
  assert_eq!(b, term(&t)?);
  assert!(!t.increment_token()?);
  Ok(())
}

#[test]
fn test_no_tokens() -> Result<()> {
  let mut t = SimplePatternSplitTokenizer::new(".*")?;
  let mut rng = random();
  let s = loop {
    let s = TestUtil::random_unicode_string(&mut rng);
    if !s.is_empty() {
      break s;
    }
  };
  t.set_reader(s.as_str().into())?;
  t.reset()?;
  assert!(!t.increment_token()?);
  Ok(())
}

#[test]
fn test_empty_string_pattern_no_match() -> Result<()> {
  let mut t = SimplePatternSplitTokenizer::new("a*")?;
  t.set_reader("bbb".into())?;
  t.reset()?;
  assert!(t.increment_token()?);
  assert_eq!("bbb", term(&t)?);
  assert!(!t.increment_token()?);
  Ok(())
}

#[test]
fn test_split_single_char_whitespace() -> Result<()> {
  let mut t = SimplePatternSplitTokenizer::new("[ \t\r\n]")?;
  t.set_reader("a \tb   c".into())?;
  assert_token_stream_contents18(
    &mut t,
    &["a", "b", "c"],
    Some(&[0, 3, 7]),
    Some(&[1, 4, 8]),
    None,
    None,
  )
}

#[test]
fn test_split_multi_char_whitespace() -> Result<()> {
  let mut t = SimplePatternSplitTokenizer::new("[ \t\r\n]*")?;
  t.set_reader("a \tb   c".into())?;
  assert_token_stream_contents18(
    &mut t,
    &["a", "b", "c"],
    Some(&[0, 3, 7]),
    Some(&[1, 4, 8]),
    None,
    None,
  )
}

#[test]
fn test_leading_non_token() -> Result<()> {
  let mut t = SimplePatternSplitTokenizer::new("[ \t\r\n]*")?;
  t.set_reader("    a c".into())?;
  assert_token_stream_contents18(
    &mut t,
    &["a", "c"],
    Some(&[4, 6]),
    Some(&[5, 7]),
    None,
    None,
  )
}

#[test]
fn test_trailing_non_token() -> Result<()> {
  let mut t = SimplePatternSplitTokenizer::new("[ \t\r\n]*")?;
  t.set_reader("a c   ".into())?;
  assert_token_stream_contents18(
    &mut t,
    &["a", "c"],
    Some(&[0, 2]),
    Some(&[1, 3]),
    None,
    None,
  )
}

#[test]
fn test_empty_string_pattern_one_match() -> Result<()> {
  let mut t = SimplePatternSplitTokenizer::new("a*")?;
  t.set_reader("bbab".into())?;
  assert_token_stream_contents18(
    &mut t,
    &["bb", "b"],
    Some(&[0, 3]),
    Some(&[2, 4]),
    None,
    None,
  )
}

#[test]
fn test_end_offset() -> Result<()> {
  let mut t = SimplePatternSplitTokenizer::new("a+")?;
  t.set_reader("aaabbb".into())?;
  t.reset()?;
  assert!(t.increment_token()?);
  assert_eq!("bbb", term(&t)?);
  assert!(!t.increment_token()?);
  t.end()?;
  assert_eq!(6, t.get_attribute_source().end_offset()?);
  Ok(())
}

#[test]
fn test_fixed_token() -> Result<()> {
  let mut t = SimplePatternSplitTokenizer::new("aaaa")?;
  t.set_reader("aaaaaaaaaaaaaaa".into())?;
  assert_token_stream_contents18(&mut t, &["aaa"], Some(&[12]), Some(&[15]), None, None)
}

#[test]
fn test_basic() -> Result<()> {
  // Each row gives the separator expression, input and expected terms.
  for (pattern, input, expected) in [
    ("--", "aaa--bbb--ccc", "aaa bbb ccc"),
    (":", "aaa:bbb:ccc", "aaa bbb ccc"),
    (":", "boo:and:foo", "boo and foo"),
    ("o", "boo:and:foo", "b :and:f"),
  ] {
    let mut stream = SimplePatternSplitTokenizer::new(pattern)?;
    stream.set_reader(input.into())?;
    assert_eq!(expected, ts_to_string(&mut stream)?, "{pattern} on {input}");
  }
  Ok(())
}

#[test]
fn test_not_determinized() -> Result<()> {
  let mut a = Automaton::new();
  let start = a.create_state()?;
  let mid1 = a.create_state()?;
  let mid2 = a.create_state()?;
  let end = a.create_state()?;
  a.set_accept(end, true);
  a.add_transition(start, mid1, 'a' as i32, 'z' as i32)?;
  a.add_transition(start, mid2, 'a' as i32, 'z' as i32)?;
  a.add_transition_label(mid1, end, 'b' as i32)?;
  a.add_transition_label(mid2, end, 'b' as i32)?;
  let err = SimplePatternSplitTokenizer::from_automaton(a)
    .err()
    .expect("non-deterministic automaton");
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}

#[test]
fn test_offset_correction() -> Result<()> {
  const INPUT: &str = "G&uuml;nther G&uuml;nther is here";
  // Collapse each entity to one character so the tokenizer must correct offsets back to the
  // original text.
  let mut builder = Builder::new();
  builder.add("&uuml;", "ü")?;
  let norm_map = builder.build()?;
  // Use the normalized name as the separator and check offsets in the unfiltered text.
  let mut stream = SimplePatternSplitTokenizer::new("Günther")?;
  stream.set_reader(MappingCharFilter::new(norm_map, INPUT.into()).into())?;
  assert_token_stream_contents18(
    &mut stream,
    &[" ", " is here"],
    Some(&[12, 25]),
    Some(&[13, 33]),
    None,
    Some(INPUT.len() as i32),
  )
}
fn term<T: TokenStream>(stream: &T) -> Result<String> {
  let att = stream.get_attribute_source();
  Ok(att.buffer()?[..att.length()?].iter().collect())
}
// Compare the terms joined by spaces. Empty terms are deliberately omitted from the expected
// output.
fn ts_to_string<T: TokenStream>(stream: &mut T) -> Result<String> {
  let mut output = String::new();
  // Seed the term with bogus text to catch a tokenizer that depends on the previous attribute
  // state.
  stream.get_attribute_source_mut().clear_attributes()?;
  stream
    .get_attribute_source_mut()
    .set_empty()?
    .append_str(Some("bogusTerm"))?;
  stream.reset()?;
  while stream.increment_token()? {
    if !output.is_empty() {
      output.push(' ');
    }
    output.push_str(&term(stream)?);
    // Overwrite the term again between tokens to expose accidental state reuse.
    stream.get_attribute_source_mut().clear_attributes()?;
    stream
      .get_attribute_source_mut()
      .set_empty()?
      .append_str(Some("bogusTerm"))?;
  }
  stream.close()?;
  Ok(output)
}

struct PatternAnalyzer {
  stored_value: AnalyzerStoredValue,
}
impl Analyzer for PatternAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let stream = SimplePatternSplitTokenizer::new("a")?;
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(stream)),
      None,
    ))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(PatternAnalyzer);
// Exercise the automaton on random strings.
#[test]
fn test_random_strings() -> Result<()> {
  for _ in 0..2 {
    let a = Arc::new(PatternAnalyzer {
      stored_value: AnalyzerStoredValue::global(),
    });
    check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
    Arc::into_inner(a).expect("released analyzer").close()?;
  }
  Ok(())
}

#[test]
fn test_end_lookahead() -> Result<()> {
  let mut t = SimplePatternSplitTokenizer::new("(ab)+")?;
  t.set_reader("aba".into())?;
  assert_token_stream_contents18(&mut t, &["a"], Some(&[2]), Some(&[3]), None, Some(3))
}
