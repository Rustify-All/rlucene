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
use crate::analysis::common::analysis_impl::miscellaneous::concatenate_graph_filter::SEP_LABEL;
use crate::analysis::common::analysis_impl::miscellaneous::concatenate_graph_filter_factory::ConcatenateGraphFilterFactory;
use crate::core::analysis::stop_filter::StopFilter;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestConcatenateGraphFilterFactory;

#[test]
fn test() -> Result<()> {
  for consume_all in [true, false] {
    let input = "A1 B2 A1 D4 C3";
    let mut tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    tokenizer.set_reader(input.into())?;
    tokenizer.set_enable_checks(consume_all);
    let mut stream = token_filter_factory(
      ConcatenateGraphFilterFactory::new,
      &["tokenSeparator", "\u{001F}"],
    )?
    .create(tokenizer);
    assert_token_stream_contents12(
      &mut stream,
      &[&input.replace(' ', &(SEP_LABEL as u8 as char).to_string())],
    )?;
  }
  Ok(())
}
// With no separator, the terms on either side of the removed "B2" join directly.
#[test]
fn test_empty_token_separator() -> Result<()> {
  let input = "A1 B2 A1 D4 C3";
  let output = "A1A1D4C3";
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(input.into())?;
  let stream = StopFilter::new(tokenizer, StopFilter::make_stop_set(["B2"]));
  let mut stream =
    token_filter_factory(ConcatenateGraphFilterFactory::new, &["tokenSeparator", ""])?
      .create(stream);
  assert_token_stream_contents12(&mut stream, &[output])
}
// Disabling position preservation collapses the gap left by "B2" to one separator.
#[test]
fn test_preserve_position_increments() -> Result<()> {
  let input = "A1 B2 A1 D4 C3";
  let output = "A1 A1 D4 C3";
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(input.into())?;
  let stream = StopFilter::new(tokenizer, StopFilter::make_stop_set(["B2"]));
  let mut stream = token_filter_factory(
    ConcatenateGraphFilterFactory::new,
    &[
      "tokenSeparator",
      "\u{001F}",
      "preservePositionIncrements",
      "false",
    ],
  )?
  .create(stream);
  assert_token_stream_contents12(
    &mut stream,
    &[&output.replace(' ', &(SEP_LABEL as u8 as char).to_string())],
  )
}
// The factory can be constructed with defaults for all options.
#[test]
fn test_required() -> Result<()> {
  token_filter_factory(ConcatenateGraphFilterFactory::new, &[])?;
  Ok(())
}
#[test]
fn test_bogus_arguments() -> Result<()> {
  let expected = token_filter_factory(
    ConcatenateGraphFilterFactory::new,
    &["bogusArg", "bogusValue"],
  )
  .unwrap_err();
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(expected.to_string().contains("Unknown parameters"));
  Ok(())
}
#[test]
fn test_separator() -> Result<()> {
  let input = "A B C D E F J H";
  let output = "B-C-F-H";
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(input.into())?;
  let stream = StopFilter::new(tokenizer, StopFilter::make_stop_set(["A", "D", "E", "J"]));
  let mut stream = token_filter_factory(
    ConcatenateGraphFilterFactory::new,
    &["tokenSeparator", "-", "preservePositionIncrements", "false"],
  )?
  .create(stream);
  assert_token_stream_contents12(&mut stream, &[output])
}
