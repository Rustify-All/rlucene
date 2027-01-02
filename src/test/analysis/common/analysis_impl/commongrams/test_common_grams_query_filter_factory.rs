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
use crate::analysis::common::analysis_impl::commongrams::common_grams_query_filter_factory::CommonGramsQueryFilterFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory_with_loader;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_graph_strings_stream, assert_token_stream_contents12,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use std::path::Path;

#[allow(dead_code)] // for quick search
struct TestCommonGramsQueryFilterFactory;
#[test]
fn test_inform() -> Result<()> {
  let loader = Path::new(file!())
    .parent()
    .expect("test resource directory")
    .parent()
    .expect("analysis tests")
    .join("core");
  assert!(loader.is_dir());
  let factory = token_filter_factory_with_loader(
    CommonGramsQueryFilterFactory::new,
    loader.as_path(),
    &["words", "stop-1.txt", "ignoreCase", "true"],
  )?;
  let words = factory.get_common_words();
  assert_eq!(2, words.size());
  assert!(factory.is_ignore_case());
  let factory = token_filter_factory_with_loader(
    CommonGramsQueryFilterFactory::new,
    loader.as_path(),
    &["words", "stop-1.txt, stop-2.txt", "ignoreCase", "true"],
  )?;
  let words = factory.get_common_words();
  assert_eq!(4, words.size());
  assert!(factory.is_ignore_case());
  let factory = token_filter_factory_with_loader(
    CommonGramsQueryFilterFactory::new,
    loader.as_path(),
    &[
      "words",
      "stop-snowball.txt",
      "format",
      "snowball",
      "ignoreCase",
      "true",
    ],
  )?;
  let words = factory.get_common_words();
  assert_eq!(8, words.size());
  for word in [
    "he", "him", "his", "himself", "she", "her", "hers", "herself",
  ] {
    assert!(words.contains_key_str(word));
  }
  Ok(())
}
#[test]
fn test_defaults() -> Result<()> {
  let loader = Path::new(file!())
    .parent()
    .expect("test resource directory")
    .parent()
    .expect("analysis tests")
    .join("core");
  let factory =
    token_filter_factory_with_loader(CommonGramsQueryFilterFactory::new, loader.as_path(), &[])?;
  let words = factory.get_common_words();
  assert!(words.contains_key_str("the"));

  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("testing the factory".into())?;
  let mut stream = factory.create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["testing_the", "the_factory"])
}
#[test]
fn test_bogus_arguments() -> Result<()> {
  let loader = Path::new(file!())
    .parent()
    .expect("test resource directory")
    .parent()
    .expect("analysis tests")
    .join("core");
  let expected = token_filter_factory_with_loader(
    CommonGramsQueryFilterFactory::new,
    loader.as_path(),
    &["bogusArg", "bogusValue"],
  )
  .err()
  .expect("unknown argument");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(expected.to_string().contains("Unknown parameters"));
  Ok(())
}
#[test]
fn test_complete_graph() -> Result<()> {
  let loader = Path::new(file!())
    .parent()
    .expect("test resource directory")
    .parent()
    .expect("analysis tests")
    .join("core");
  let factory =
    token_filter_factory_with_loader(CommonGramsQueryFilterFactory::new, loader.as_path(), &[])?;
  let words = factory.get_common_words();
  assert!(words.contains_key_str("the"));

  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("testing the factory works".into())?;
  let mut stream = factory.create(tokenizer);
  assert_graph_strings_stream(&mut stream, &["testing_the the_factory factory works"])
}
