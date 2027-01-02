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
use crate::analysis::common::analysis_impl::shingle::shingle_filter_factory::ShingleFilterFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestShingleFilterFactory;
#[test]
fn test_defaults() -> Result<()> {
  let reader = "this is a test".into();
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader)?;
  let mut stream = token_filter_factory(ShingleFilterFactory::new, &[])?.create(stream);
  assert_token_stream_contents12(
    &mut stream,
    &["this", "this is", "is", "is a", "a", "a test", "test"],
  )
}
#[test]
fn test_no_unigrams() -> Result<()> {
  let reader = "this is a test".into();
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader)?;
  let mut stream =
    token_filter_factory(ShingleFilterFactory::new, &["outputUnigrams", "false"])?.create(stream);
  assert_token_stream_contents12(&mut stream, &["this is", "is a", "a test"])
}
#[test]
fn test_max_shingle_size() -> Result<()> {
  let reader = "this is a test".into();
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader)?;
  let mut stream =
    token_filter_factory(ShingleFilterFactory::new, &["maxShingleSize", "3"])?.create(stream);
  assert_token_stream_contents12(
    &mut stream,
    &[
      "this",
      "this is",
      "this is a",
      "is",
      "is a",
      "is a test",
      "a",
      "a test",
      "test",
    ],
  )
}
#[test]
fn test_min_shingle_size() -> Result<()> {
  let reader = "this is a test".into();
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader)?;
  let mut stream = token_filter_factory(
    ShingleFilterFactory::new,
    &["minShingleSize", "3", "maxShingleSize", "4"],
  )?
  .create(stream);
  assert_token_stream_contents12(
    &mut stream,
    &[
      "this",
      "this is a",
      "this is a test",
      "is",
      "is a test",
      "a",
      "test",
    ],
  )
}
#[test]
fn test_min_shingle_size_no_unigrams() -> Result<()> {
  let reader = "this is a test".into();
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader)?;
  let mut stream = token_filter_factory(
    ShingleFilterFactory::new,
    &[
      "minShingleSize",
      "3",
      "maxShingleSize",
      "4",
      "outputUnigrams",
      "false",
    ],
  )?
  .create(stream);
  assert_token_stream_contents12(&mut stream, &["this is a", "this is a test", "is a test"])
}
#[test]
fn test_equal_min_and_max_shingle_size() -> Result<()> {
  let reader = "this is a test".into();
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader)?;
  let mut stream = token_filter_factory(
    ShingleFilterFactory::new,
    &["minShingleSize", "3", "maxShingleSize", "3"],
  )?
  .create(stream);
  assert_token_stream_contents12(
    &mut stream,
    &["this", "this is a", "is", "is a test", "a", "test"],
  )
}
#[test]
fn test_equal_min_and_max_shingle_size_no_unigrams() -> Result<()> {
  let reader = "this is a test".into();
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader)?;
  let mut stream = token_filter_factory(
    ShingleFilterFactory::new,
    &[
      "minShingleSize",
      "3",
      "maxShingleSize",
      "3",
      "outputUnigrams",
      "false",
    ],
  )?
  .create(stream);
  assert_token_stream_contents12(&mut stream, &["this is a", "is a test"])
}
#[test]
fn test_token_separator() -> Result<()> {
  let reader = "this is a test".into();
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader)?;
  let mut stream =
    token_filter_factory(ShingleFilterFactory::new, &["tokenSeparator", "=BLAH="])?.create(stream);
  assert_token_stream_contents12(
    &mut stream,
    &[
      "this",
      "this=BLAH=is",
      "is",
      "is=BLAH=a",
      "a",
      "a=BLAH=test",
      "test",
    ],
  )
}
#[test]
fn test_token_separator_no_unigrams() -> Result<()> {
  let reader = "this is a test".into();
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader)?;
  let mut stream = token_filter_factory(
    ShingleFilterFactory::new,
    &["tokenSeparator", "=BLAH=", "outputUnigrams", "false"],
  )?
  .create(stream);
  assert_token_stream_contents12(&mut stream, &["this=BLAH=is", "is=BLAH=a", "a=BLAH=test"])
}
#[test]
fn test_empty_token_separator() -> Result<()> {
  let reader = "this is a test".into();
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader)?;
  let mut stream =
    token_filter_factory(ShingleFilterFactory::new, &["tokenSeparator", ""])?.create(stream);
  assert_token_stream_contents12(
    &mut stream,
    &["this", "thisis", "is", "isa", "a", "atest", "test"],
  )
}
#[test]
fn test_min_shingle_size_and_token_separator() -> Result<()> {
  let reader = "this is a test".into();
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader)?;
  let mut stream = token_filter_factory(
    ShingleFilterFactory::new,
    &[
      "minShingleSize",
      "3",
      "maxShingleSize",
      "4",
      "tokenSeparator",
      "=BLAH=",
    ],
  )?
  .create(stream);
  assert_token_stream_contents12(
    &mut stream,
    &[
      "this",
      "this=BLAH=is=BLAH=a",
      "this=BLAH=is=BLAH=a=BLAH=test",
      "is",
      "is=BLAH=a=BLAH=test",
      "a",
      "test",
    ],
  )
}
#[test]
fn test_min_shingle_size_and_token_separator_no_unigrams() -> Result<()> {
  let reader = "this is a test".into();
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader)?;
  let mut stream = token_filter_factory(
    ShingleFilterFactory::new,
    &[
      "minShingleSize",
      "3",
      "maxShingleSize",
      "4",
      "tokenSeparator",
      "=BLAH=",
      "outputUnigrams",
      "false",
    ],
  )?
  .create(stream);
  assert_token_stream_contents12(
    &mut stream,
    &[
      "this=BLAH=is=BLAH=a",
      "this=BLAH=is=BLAH=a=BLAH=test",
      "is=BLAH=a=BLAH=test",
    ],
  )
}
#[test]
fn test_output_unigrams_if_no_shingles() -> Result<()> {
  let reader = "test".into();
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader)?;
  let mut stream = token_filter_factory(
    ShingleFilterFactory::new,
    &[
      "outputUnigrams",
      "false",
      "outputUnigramsIfNoShingles",
      "true",
    ],
  )?
  .create(stream);
  assert_token_stream_contents12(&mut stream, &["test"])
}
#[test]
fn test_bogus_arguments() -> Result<()> {
  let expected = token_filter_factory(ShingleFilterFactory::new, &["bogusArg", "bogusValue"])
    .err()
    .expect("unknown argument");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(expected.to_string().contains("Unknown parameters"));
  Ok(())
}
