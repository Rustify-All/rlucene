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
use crate::analysis::common::analysis_impl::en::porter_stem_filter_factory::PorterStemFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::keyword_marker_filter_factory::KeywordMarkerFilterFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory_with_loader;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::string_mock_resource_loader::StringMockResourceLoader;

#[allow(dead_code)] // for quick search
struct TestKeywordMarkerFilterFactory;

#[test]
fn test_keywords() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("dogs cats".into())?;
  let factory = token_filter_factory_with_loader(
    KeywordMarkerFilterFactory::new,
    &StringMockResourceLoader::new("cats"),
    &["protected", "protwords.txt"],
  )?;
  let factory = factory
    .with_factory(|_| None, Some, |_| None, |_| None)
    .expect("set marker");
  let stream = factory.create(tokenizer);
  let mut stream = token_filter_factory(PorterStemFilterFactory::new, &[])?.create(stream);
  assert_token_stream_contents12(&mut stream, &["dog", "cats"])
}

#[test]
fn test_keywords2() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("dogs cats".into())?;
  let factory = token_filter_factory_with_loader(
    KeywordMarkerFilterFactory::new,
    &StringMockResourceLoader::new("cats"),
    &["pattern", "cats|Dogs"],
  )?;
  let factory = factory
    .with_factory(Some, |_| None, |_| None, |_| None)
    .expect("pattern marker");
  let stream = factory.create(tokenizer);
  let mut stream = token_filter_factory(PorterStemFilterFactory::new, &[])?.create(stream);
  assert_token_stream_contents12(&mut stream, &["dog", "cats"])
}

// The file protects "cats" and the pattern protects "birds". Only "dogs" reaches the stemmer
// unmarked.
#[test]
fn test_keywords_mixed() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("dogs cats birds".into())?;
  let factory = token_filter_factory_with_loader(
    KeywordMarkerFilterFactory::new,
    &StringMockResourceLoader::new("cats"),
    &["protected", "protwords.txt", "pattern", "birds|Dogs"],
  )?;
  let factory = factory
    .with_factory(|_| None, |_| None, Some, |_| None)
    .expect("pattern and set marker");
  let stream = factory.create(tokenizer);
  let mut stream = token_filter_factory(PorterStemFilterFactory::new, &[])?.create(stream);
  assert_token_stream_contents12(&mut stream, &["dog", "cats", "birds"])
}

#[test]
fn test_keywords_case_insensitive() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("dogs cats Cats".into())?;
  let factory = token_filter_factory_with_loader(
    KeywordMarkerFilterFactory::new,
    &StringMockResourceLoader::new("cats"),
    &["protected", "protwords.txt", "ignoreCase", "true"],
  )?;
  let factory = factory
    .with_factory(|_| None, Some, |_| None, |_| None)
    .expect("set marker");
  let stream = factory.create(tokenizer);
  let mut stream = token_filter_factory(PorterStemFilterFactory::new, &[])?.create(stream);
  assert_token_stream_contents12(&mut stream, &["dog", "cats", "Cats"])
}

#[test]
fn test_keywords_case_insensitive2() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("dogs cats Cats".into())?;
  let factory = token_filter_factory_with_loader(
    KeywordMarkerFilterFactory::new,
    &StringMockResourceLoader::new("cats"),
    &["pattern", "Cats", "ignoreCase", "true"],
  )?;
  let factory = factory
    .with_factory(Some, |_| None, |_| None, |_| None)
    .expect("pattern marker");
  let stream = factory.create(tokenizer);
  let mut stream = token_filter_factory(PorterStemFilterFactory::new, &[])?.create(stream);
  assert_token_stream_contents12(&mut stream, &["dog", "cats", "Cats"])
}

// Case-insensitive matching applies to both sources and preserves each matched spelling.
#[test]
fn test_keywords_case_insensitive_mixed() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("dogs cats Cats Birds birds".into())?;
  let factory = token_filter_factory_with_loader(
    KeywordMarkerFilterFactory::new,
    &StringMockResourceLoader::new("cats"),
    &[
      "protected",
      "protwords.txt",
      "pattern",
      "birds",
      "ignoreCase",
      "true",
    ],
  )?;
  let factory = factory
    .with_factory(|_| None, |_| None, Some, |_| None)
    .expect("pattern and set marker");
  let stream = factory.create(tokenizer);
  let mut stream = token_filter_factory(PorterStemFilterFactory::new, &[])?.create(stream);
  assert_token_stream_contents12(&mut stream, &["dog", "cats", "Cats", "Birds", "birds"])
}

#[test]
fn test_bogus_arguments() -> Result<()> {
  let error = token_filter_factory_with_loader(
    KeywordMarkerFilterFactory::new,
    &StringMockResourceLoader::new(""),
    &["bogusArg", "bogusValue"],
  )
  .err()
  .expect("invalid arguments");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(error.to_string().contains("Unknown parameters"), "{error}");
  Ok(())
}
