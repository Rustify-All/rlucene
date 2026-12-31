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
use crate::analysis::common::analysis_impl::core::keyword_tokenizer_factory::KeywordTokenizerFactory;
use crate::analysis::common::analysis_impl::core::letter_tokenizer_factory::LetterTokenizerFactory;
use crate::analysis::common::analysis_impl::core::whitespace_tokenizer_factory::WhitespaceTokenizerFactory;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::tokenizer_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, new_attribute_factory,
};

#[allow(dead_code)] // for quick search
struct TestCoreFactories;

// The keyword factory should keep the entire input together.
#[test]
fn test_keyword_tokenizer() -> Result<()> {
  let reader = StringReader::new("What's this thing do?");
  let mut stream = tokenizer_factory(KeywordTokenizerFactory::new, &[])?.create()?;
  stream.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut stream, &["What's this thing do?"])
}

// Whitespace delimits terms produced by the whitespace factory.
#[test]
fn test_whitespace_tokenizer() -> Result<()> {
  let reader = StringReader::new("What's this thing do?");
  let mut stream = tokenizer_factory(WhitespaceTokenizerFactory::new, &[])?
    .create_with_att(new_attribute_factory()?)?;
  stream.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut stream, &["What's", "this", "thing", "do?"])
}

// The letter factory should split on nonletters.
#[test]
fn test_letter_tokenizer() -> Result<()> {
  let reader = StringReader::new("What's this thing do?");
  let mut stream = tokenizer_factory(LetterTokenizerFactory::new, &[])?
    .create_with_att(new_attribute_factory()?)?;
  stream.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut stream, &["What", "s", "this", "thing", "do"])
}

// Reject unknown factory arguments instead of silently ignoring them.
#[test]
fn test_bogus_arguments() {
  let expected = tokenizer_factory(WhitespaceTokenizerFactory::new, &["bogusArg", "bogusValue"])
    .expect_err("unknown whitespace parameter");
  let LuceneErrorKind::IllegalArgument(cause) = expected.kind() else {
    panic!("{expected}")
  };
  assert!(cause.message.contains("Unknown parameters"));

  let expected = tokenizer_factory(LetterTokenizerFactory::new, &["bogusArg", "bogusValue"])
    .expect_err("unknown letter parameter");
  let LuceneErrorKind::IllegalArgument(cause) = expected.kind() else {
    panic!("{expected}")
  };
  assert!(cause.message.contains("Unknown parameters"));
}
