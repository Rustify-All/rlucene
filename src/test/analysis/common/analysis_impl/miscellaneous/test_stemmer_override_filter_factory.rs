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
use crate::analysis::common::analysis_impl::miscellaneous::stemmer_override_filter_factory::StemmerOverrideFilterFactory;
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
struct TestStemmerOverrideFilterFactory;

// Porter stems "testing" normally. The dictionary replaces "dogs" with the protected term "cat".
#[test]
fn test_keywords() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("testing dogs".into())?;
  let factory = token_filter_factory_with_loader(
    StemmerOverrideFilterFactory::new,
    &StringMockResourceLoader::new("dogs\tcat"),
    &["dictionary", "stemdict.txt"],
  )?;
  let factory = factory
    .with_factory(Some, |_| None)
    .expect("loaded dictionary");
  let stream = factory.create(tokenizer);
  let mut stream = token_filter_factory(PorterStemFilterFactory::new, &[])?.create(stream);
  assert_token_stream_contents12(&mut stream, &["test", "cat"])
}

// The mixed-case token must find the lowercase dictionary entry before Porter runs.
#[test]
fn test_keywords_case_insensitive() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("testing DoGs".into())?;
  let factory = token_filter_factory_with_loader(
    StemmerOverrideFilterFactory::new,
    &StringMockResourceLoader::new("dogs\tcat"),
    &["dictionary", "stemdict.txt", "ignoreCase", "true"],
  )?;
  let factory = factory
    .with_factory(Some, |_| None)
    .expect("loaded dictionary");
  let stream = factory.create(tokenizer);
  let mut stream = token_filter_factory(PorterStemFilterFactory::new, &[])?.create(stream);
  assert_token_stream_contents12(&mut stream, &["test", "cat"])
}

#[test]
fn test_bogus_arguments() -> Result<()> {
  let error = token_filter_factory_with_loader(
    StemmerOverrideFilterFactory::new,
    &StringMockResourceLoader::new(""),
    &["bogusArg", "bogusValue"],
  )
  .err()
  .expect("invalid arguments");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(error.to_string().contains("Unknown parameters"), "{error}");
  Ok(())
}
