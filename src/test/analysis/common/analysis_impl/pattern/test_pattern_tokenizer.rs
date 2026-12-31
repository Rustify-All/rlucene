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
use crate::analysis::common::analysis_impl::pattern::pattern_tokenizer::PatternTokenizer;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::pattern::Pattern;
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents18, check_random_data, new_attribute_factory,
};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;
#[allow(dead_code)] // for quick search
struct TestPatternTokenizer;

#[test]
fn test_splitting() -> Result<()> {
  // Capture the contents between single quotes. Group zero includes the quotes.
  let quoted = r"\'([^\']+)\'";
  // Each row specifies the group, pattern, input and expected terms. Splitting drops empty terms
  // even between consecutive delimiters.
  for (group, pattern, input, expected) in [
    (-1, "--", "aaa--bbb--ccc", "aaa bbb ccc"),
    (-1, ":", "aaa:bbb:ccc", "aaa bbb ccc"),
    (-1, r"\p{Space}", "aaa   bbb \t\tccc  ", "aaa bbb ccc"),
    (-1, ":", "boo:and:foo", "boo and foo"),
    (-1, "o", "boo:and:foo", "b :and:f"),
    (0, ":", "boo:and:foo", ": :"),
    (0, quoted, "aaa 'bbb' 'ccc'", "'bbb' 'ccc'"),
    (1, quoted, "aaa 'bbb' 'ccc'", "bbb ccc"),
  ] {
    let mut stream =
      PatternTokenizer::with_att(new_attribute_factory()?, Pattern::compile(pattern)?, group)?;
    stream.set_reader(input.into())?;
    assert_eq!(expected, ts_to_string(&mut stream)?, "{pattern} on {input}");
  }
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
  // Check split mode with the mapping filter as input.
  let mut stream =
    PatternTokenizer::with_att(new_attribute_factory()?, Pattern::compile(r"[,;/\s]+")?, -1)?;
  stream.set_reader(MappingCharFilter::new(norm_map.clone(), INPUT.into()).into())?;
  assert_token_stream_contents18(
    &mut stream,
    &["Günther", "Günther", "is", "here"],
    Some(&[0, 13, 26, 29]),
    Some(&[12, 25, 28, 33]),
    None,
    Some(INPUT.len() as i32),
  )?;
  // The full-match mode must correct both ends of each occurrence too.
  let mut stream =
    PatternTokenizer::with_att(new_attribute_factory()?, Pattern::compile("Günther")?, 0)?;
  stream.set_reader(MappingCharFilter::new(norm_map, INPUT.into()).into())?;
  assert_token_stream_contents18(
    &mut stream,
    &["Günther", "Günther"],
    Some(&[0, 13]),
    Some(&[12, 25]),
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
  group: i32,
}
impl Analyzer for PatternAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let stream =
      PatternTokenizer::with_att(new_attribute_factory()?, Pattern::compile("a")?, self.group)?;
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
// Exercise the tokenizer with random strings.
#[test]
fn test_random_strings() -> Result<()> {
  for group in [-1, 0] {
    let a = Arc::new(PatternAnalyzer {
      stored_value: AnalyzerStoredValue::global(),
      group,
    });
    check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
    Arc::into_inner(a).expect("released analyzer").close()?;
  }
  Ok(())
}

// LUCENE-6814 keeps closed tokenizers alive to expose retention of their input buffers.
#[test]
#[cfg_attr(not(feature = "nightly"), ignore = "nightly")]
fn test_heap_freed_after_close() -> Result<()> {
  // Build 1 MiB from 1,024 repetitions of 1,023 spaces followed by the delimiter x.
  let big = Arc::new((" ".repeat(1023) + "x").repeat(1024));
  let x = Pattern::compile("x")?;
  let mut tokenizers = Vec::new();
  for _ in 0..512 {
    let mut stream = PatternTokenizer::new(x.clone(), -1)?;
    stream.set_reader(Arc::clone(&big).into())?;
    stream.reset()?;
    for _ in 0..1024 {
      assert!(stream.increment_token()?);
    }
    assert!(!stream.increment_token()?);
    stream.end()?;
    stream.close()?;
    tokenizers.push(stream);
  }
  Ok(())
}
