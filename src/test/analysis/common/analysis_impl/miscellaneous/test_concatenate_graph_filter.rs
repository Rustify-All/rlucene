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
use crate::analysis::common::analysis_impl::miscellaneous::concatenate_graph_filter::{
  BytesRefBuilderTermAttributeImpl, ConcatenateGraphFilter, SEP_LABEL,
};
use crate::analysis::common::analysis_impl::synonym::{
  synonym_filter::SynonymFilter, synonym_graph_filter::SynonymGraphFilter, synonym_map::Builder,
};
use crate::core::analysis::stop_filter::StopFilter;
use crate::core::analysis::token_attributes::term_to_bytes_ref_attribute::TermToBytesRefAttribute;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, assert_token_stream_contents17,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, SIMPLE, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestConcatenateGraphFilter;
const SEP: char = SEP_LABEL as u8 as char;

#[test]
fn test_basic() -> Result<()> {
  let mut token_stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), true);
  let input = "mykeyword";
  token_stream.set_reader(input.into())?;
  let mut stream = ConcatenateGraphFilter::new(token_stream);
  assert_token_stream_contents17(&mut stream, &[input], None, None, Some(&[1]))
}
#[test]
fn test_with_no_preserve_sep() -> Result<()> {
  let mut token_stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), true);
  let input = "mykeyword another keyword";
  token_stream.set_reader(input.into())?;
  let mut stream = ConcatenateGraphFilter::with_options(token_stream, None, false, 100);
  assert_token_stream_contents17(
    &mut stream,
    &["mykeywordanotherkeyword"],
    None,
    None,
    Some(&[1]),
  )
}
#[test]
fn test_with_multiple_tokens() -> Result<()> {
  let mut token_stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), true);
  let input = "mykeyword another keyword";
  token_stream.set_reader(input.into())?;
  let mut stream = ConcatenateGraphFilter::new(token_stream);
  let mut builder = String::new();
  builder.push_str("mykeyword");
  builder.push(SEP);
  builder.push_str("another");
  builder.push(SEP);
  builder.push_str("keyword");
  assert_token_stream_contents17(&mut stream, &[&builder], None, None, Some(&[1]))
}
#[test]
fn test_with_synonym() -> Result<()> {
  let mut builder = Builder::with_dedup(true)?;
  builder.add("mykeyword", "mysynonym", true)?;
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), true);
  tokenizer.set_reader("mykeyword".into())?;
  let filter = SynonymFilter::new(tokenizer, builder.build()?, true)?;
  let mut stream = ConcatenateGraphFilter::new(filter);
  assert_token_stream_contents17(
    &mut stream,
    &["mykeyword", "mysynonym"],
    None,
    None,
    Some(&[1, 0]),
  )
}
// Both choices at the first position must retain the same two-token suffix.
#[test]
fn test_with_synonyms() -> Result<()> {
  let mut builder = Builder::with_dedup(true)?;
  builder.add("mykeyword", "mysynonym", true)?;
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), true);
  tokenizer.set_reader("mykeyword another keyword".into())?;
  let filter = SynonymFilter::new(tokenizer, builder.build()?, true)?;
  let mut stream = ConcatenateGraphFilter::with_options(filter, Some(SEP), false, 100);
  let mut expected_output = String::new();
  expected_output.push_str("mykeyword");
  expected_output.push(SEP);
  expected_output.push_str("another");
  expected_output.push(SEP);
  expected_output.push_str("keyword");
  let first = expected_output.clone();
  expected_output.clear();
  expected_output.push_str("mysynonym");
  expected_output.push(SEP);
  expected_output.push_str("another");
  expected_output.push(SEP);
  expected_output.push_str("keyword");
  assert_token_stream_contents17(
    &mut stream,
    &[&first, &expected_output],
    None,
    None,
    Some(&[1, 0]),
  )
}
// Removing "a" leaves one leading and one internal hole. Each hole adds one separator only when
// position increments are preserved.
#[test]
fn test_with_stopword() -> Result<()> {
  for preserve_pos_inc in [true, false] {
    let mut token_stream =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), true);
    let input = "a mykeyword a keyword";
    token_stream.set_reader(input.into())?;
    let token_filter = StopFilter::new(token_stream, StopFilter::make_stop_set(["a"]));
    let mut concat_stream =
      ConcatenateGraphFilter::with_options(token_filter, Some(SEP), preserve_pos_inc, 10);
    let mut builder = String::new();
    if preserve_pos_inc {
      builder.push(SEP);
    }
    builder.push_str("mykeyword");
    builder.push(SEP);
    if preserve_pos_inc {
      builder.push(SEP);
    }
    builder.push_str("keyword");
    assert_token_stream_contents12(&mut concat_stream, &[&builder])?;
  }
  Ok(())
}
// The eight input positions each have two choices, the original number and its synonym. All 256
// paths must produce a nonempty byte term.
#[test]
fn test_valid_number_of_expansions() -> Result<()> {
  let mut builder = Builder::with_dedup(true)?;
  for i in 0..256 {
    builder.add(&(i + 1).to_string(), &(1000 + (i + 1)).to_string(), true)?;
  }
  let mut value_builder = String::new();
  for i in 0..8 {
    value_builder.push_str(&(i + 1).to_string());
    value_builder.push(' ');
  }
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), true);
  tokenizer.set_reader(value_builder.as_str().into())?;
  let filter = SynonymFilter::new(tokenizer, builder.build()?, true)?;
  let mut stream = ConcatenateGraphFilter::new(filter);
  stream.reset()?;
  let mut count = 0;
  while stream.increment_token()? {
    count += 1;
    let attr = stream
      .get_attribute_source_mut()
      .get_attribute_mut::<BytesRefBuilderTermAttributeImpl>(AttributeKey::of::<
        BytesRefBuilderTermAttributeImpl,
      >())
      .expect("registered bytes builder");
    let bytes = attr.get_bytes_ref()?.expect("non-null bytes");
    assert!(bytes.length > 0);
  }
  stream.close()?;
  assert_eq!(count, 256);
  Ok(())
}
#[test]
fn test_empty() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("".into())?;
  let mut filter = ConcatenateGraphFilter::new(tokenizer);
  assert_token_stream_contents12(&mut filter, &[])
}
// Use a space in place of the default unit separator between the three terms.
#[test]
fn test_separator() -> Result<()> {
  let mut token_stream =
    MockTokenizer::with_default_max_token_length(random(), SIMPLE.clone(), true);
  let input = "...mykeyword.another.keyword.";
  token_stream.set_reader(input.into())?;
  let mut stream = ConcatenateGraphFilter::with_options(token_stream, Some(' '), false, 100);
  assert_token_stream_contents17(
    &mut stream,
    &["mykeyword another keyword"],
    None,
    None,
    Some(&[1]),
  )
}
// With gaps collapsed, a single hyphen separates each pair of surviving terms.
#[test]
fn test_separator_with_stop_words() -> Result<()> {
  let mut token_stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  let input = "A B C D E F J H";
  token_stream.set_reader(input.into())?;
  let token_filter = StopFilter::new(
    token_stream,
    StopFilter::make_stop_set(["A", "D", "E", "J"]),
  );
  let mut stream = ConcatenateGraphFilter::with_options(token_filter, Some('-'), false, 100);
  assert_token_stream_contents17(&mut stream, &["B-C-F-H"], None, None, Some(&[1]))
}
// Keep a leading hyphen for "A" and one additional hyphen per missing position between the
// surviving words.
#[test]
fn test_separator_with_stop_words_and_preserve_position_increments() -> Result<()> {
  let mut token_stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  let input = "A B C D E F J H";
  token_stream.set_reader(input.into())?;
  let token_filter = StopFilter::new(
    token_stream,
    StopFilter::make_stop_set(["A", "D", "E", "J"]),
  );
  let mut stream = ConcatenateGraphFilter::with_options(token_filter, Some('-'), true, 100);
  assert_token_stream_contents17(&mut stream, &["-B-C---F--H"], None, None, Some(&[1]))
}
// Spaces inside the single synonym term "three words synonym" survive. Only token boundaries
// receive hyphens.
#[test]
fn test_separator_with_synonyms() -> Result<()> {
  let mut builder = Builder::with_dedup(true)?;
  builder.add("mykeyword", "mysynonym", true)?;
  builder.add("mykeyword", "three words synonym", true)?;
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), true);
  let input = " mykeyword another keyword   ";
  tokenizer.set_reader(input.into())?;
  let filter = SynonymGraphFilter::new(tokenizer, builder.build()?, true)?;
  let mut stream = ConcatenateGraphFilter::with_options(filter, Some('-'), false, 100);
  assert_token_stream_contents17(
    &mut stream,
    &[
      "mykeyword-another-keyword",
      "mysynonym-another-keyword",
      "three words synonym-another-keyword",
    ],
    None,
    None,
    Some(&[1, 0, 0]),
  )
}
