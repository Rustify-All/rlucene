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
use crate::analysis::common::analysis_impl::classic::classic_filter_factory::ClassicFilterFactory;
use crate::analysis::common::analysis_impl::classic::classic_tokenizer_factory::ClassicTokenizerFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::{token_stream::TokenStream, tokenizer_factory::TokenizerFactory};
use crate::core::util::error::lucene_error::LuceneErrorKind;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::tokenizer_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, new_attribute_factory,
};
#[allow(dead_code)] // for quick search
struct TestClassicFactories;

// The bare tokenizer preserves the case and suffix of `What's`.
#[test]
fn test_classic_tokenizer() -> Result<()> {
  let reader = "What's this thing do?".into();
  let mut stream = tokenizer_factory(ClassicTokenizerFactory::new, &[])?
    .create_with_att(new_attribute_factory()?)?;
  stream.set_reader(reader)?;
  assert_token_stream_contents12(&mut stream, &["What's", "this", "thing", "do"])?;

  Ok(())
}

#[test]
fn test_classic_tokenizer_max_token_length() -> Result<()> {
  // The 700-character word exceeds the default limit but fits the configured limit of 1,000.
  let long_word = "abcdefg".repeat(100);
  let content = format!("one two three {long_word} four five six");
  let reader = content.into();
  let mut stream = tokenizer_factory(ClassicTokenizerFactory::new, &["maxTokenLength", "1000"])?
    .create_with_att(new_attribute_factory()?)?;
  stream.set_reader(reader)?;
  assert_token_stream_contents12(
    &mut stream,
    &["one", "two", "three", &long_word, "four", "five", "six"],
  )?;

  Ok(())
}

// Adding the classic filter removes `'s` without lowercasing the term.
#[test]
fn test_classic_filter() -> Result<()> {
  let reader = "What's this thing do?".into();
  let mut tokenizer = tokenizer_factory(ClassicTokenizerFactory::new, &[])?
    .create_with_att(new_attribute_factory()?)?;
  tokenizer.set_reader(reader)?;
  let mut stream = token_filter_factory(ClassicFilterFactory::new, &[])?.create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["What", "this", "thing", "do"])?;

  Ok(())
}

// Both factories reject unknown parameters while parsing the argument map.
#[test]
fn test_bogus_arguments() -> Result<()> {
  let err = tokenizer_factory(ClassicTokenizerFactory::new, &["bogusArg", "bogusValue"])
    .expect_err("bogus argument");
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(err.to_string().contains("Unknown parameters"));
  let err = token_filter_factory(ClassicFilterFactory::new, &["bogusArg", "bogusValue"])
    .expect_err("bogus argument");
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(err.to_string().contains("Unknown parameters"));

  Ok(())
}
