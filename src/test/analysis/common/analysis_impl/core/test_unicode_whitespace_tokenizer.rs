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
use crate::analysis::common::analysis_impl::core::unicode_whitespace_tokenizer::UnicodeWhitespaceTokenizer;
use crate::analysis::common::analysis_impl::core::whitespace_tokenizer_factory::WhitespaceTokenizerFactory;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, new_attribute_factory,
};
use std::collections::HashMap;
#[allow(dead_code)] // for quick search
struct TestUnicodeWhitespaceTokenizer;
// Same input as the WhitespaceTokenizer test.
#[test]
fn test_simple() -> Result<()> {
  let reader = StringReader::new("Tokenizer \u{1041c}test");
  let mut tokenizer = UnicodeWhitespaceTokenizer::new()?;
  tokenizer.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut tokenizer, &["Tokenizer", "\u{1041c}test"])
}

#[test]
fn test_nbsp() -> Result<()> {
  let reader = StringReader::new("Tokenizer\u{00a0}test");
  let mut tokenizer = UnicodeWhitespaceTokenizer::new()?;
  tokenizer.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut tokenizer, &["Tokenizer", "test"])
}

#[test]
fn test_factory() -> Result<()> {
  let mut args = HashMap::new();
  args.insert("rule".to_owned(), "unicode".to_owned());
  let factory = WhitespaceTokenizerFactory::new(&mut args)?;
  let attribute_factory = new_attribute_factory()?;
  let tokenizer = factory.create_with_att(attribute_factory)?;
  assert!(matches!(
    tokenizer,
    AnalyzerTokenStreams::UnicodeWhitespace(_)
  ));
  Ok(())
}

fn make_args(args: &[&str]) -> HashMap<String, String> {
  let mut ret = HashMap::new();
  for &[key, value] in args.as_chunks::<2>().0 {
    ret.insert(key.to_owned(), value.to_owned());
  }
  ret
}

#[test]
fn test_params_factory() -> Result<()> {
  // Negative maxTokenLen.
  let iae =
    WhitespaceTokenizerFactory::new(&mut make_args(&["rule", "unicode", "maxTokenLen", "-1"]))
      .expect_err("negative length");
  let LuceneErrorKind::IllegalArgument(cause) = iae.kind() else {
    panic!("{iae}")
  };
  assert_eq!(
    "maxTokenLen must be greater than 0 and less than 1048576 passed: -1",
    cause.message
  );

  // Zero maxTokenLen.
  let iae =
    WhitespaceTokenizerFactory::new(&mut make_args(&["rule", "unicode", "maxTokenLen", "0"]))
      .expect_err("zero length");
  let LuceneErrorKind::IllegalArgument(cause) = iae.kind() else {
    panic!("{iae}")
  };
  assert_eq!(
    "maxTokenLen must be greater than 0 and less than 1048576 passed: 0",
    cause.message
  );

  // Unknown parameters must be rejected.
  let iae = WhitespaceTokenizerFactory::new(&mut make_args(&[
    "rule",
    "unicode",
    "maxTokenLen",
    "255",
    "randomParam",
    "rValue",
  ]))
  .expect_err("unknown parameter");
  let LuceneErrorKind::IllegalArgument(cause) = iae.kind() else {
    panic!("{iae}")
  };
  assert_eq!("Unknown parameters: {randomParam=rValue}", cause.message);

  // Split at five UTF-16 units.
  let factory =
    WhitespaceTokenizerFactory::new(&mut make_args(&["rule", "unicode", "maxTokenLen", "5"]))?;
  let attribute_factory = new_attribute_factory()?;
  let mut tokenizer = factory.create_with_att(attribute_factory)?;
  let reader = StringReader::new("Tokenizer \u{1041c}test");
  tokenizer.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut tokenizer, &["Token", "izer", "\u{1041c}tes", "t"])?;

  // Split at two units, even within a word.
  let factory =
    WhitespaceTokenizerFactory::new(&mut make_args(&["rule", "unicode", "maxTokenLen", "2"]))?;
  let attribute_factory = new_attribute_factory()?;
  let mut tokenizer = factory.create_with_att(attribute_factory)?;
  let reader = StringReader::new("Tokenizer\u{00a0}test");
  tokenizer.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut tokenizer, &["To", "ke", "ni", "ze", "r", "te", "st"])?;

  // Both tokens fit within the limit of ten.
  let factory =
    WhitespaceTokenizerFactory::new(&mut make_args(&["rule", "unicode", "maxTokenLen", "10"]))?;
  let attribute_factory = new_attribute_factory()?;
  let mut tokenizer = factory.create_with_att(attribute_factory)?;
  let reader = StringReader::new("Tokenizer\u{00a0}test");
  tokenizer.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut tokenizer, &["Tokenizer", "test"])
}
