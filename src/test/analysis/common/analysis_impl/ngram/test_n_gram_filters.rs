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
use crate::analysis::common::analysis_impl::ngram::{
  edge_n_gram_filter_factory::EdgeNGramFilterFactory,
  edge_n_gram_tokenizer_factory::EdgeNGramTokenizerFactory,
  n_gram_filter_factory::NGramFilterFactory, n_gram_tokenizer_factory::NGramTokenizerFactory,
};
use crate::analysis::common::analysis_impl::payloads::{
  delimited_payload_token_filter_factory::DelimitedPayloadTokenFilterFactory,
  payload_helper::PayloadHelper,
};
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::{
  token_filter_factory, tokenizer_factory,
};
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, whitespace_mock_tokenizer,
};

#[allow(dead_code)] // for quick search
struct TestNGramFilters;

// The default tokenizer emits unigrams and bigrams.
#[test]
fn test_ngram_tokenizer() -> Result<()> {
  let reader = StringReader::new("test");
  let mut stream = tokenizer_factory(NGramTokenizerFactory::new, &[])?.create()?;
  stream.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut stream, &["t", "te", "e", "es", "s", "st", "t"])
}

// Limit the tokenizer to bigrams and trigrams.
#[test]
fn test_ngram_tokenizer2() -> Result<()> {
  let reader = StringReader::new("test");
  let mut stream = tokenizer_factory(
    NGramTokenizerFactory::new,
    &["minGramSize", "2", "maxGramSize", "3"],
  )?
  .create()?;
  stream.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut stream, &["te", "tes", "es", "est", "st"])
}

// Specify the former filter defaults explicitly.
#[test]
fn test_ngram_filter() -> Result<()> {
  let reader = StringReader::new("test");
  let stream = whitespace_mock_tokenizer(reader)?;
  let mut stream = token_filter_factory(
    NGramFilterFactory::new,
    &["minGramSize", "1", "maxGramSize", "2"],
  )?
  .create(stream);
  assert_token_stream_contents12(&mut stream, &["t", "te", "e", "es", "s", "st", "t"])
}

// Test both inclusive gram bounds on a token.
#[test]
fn test_ngram_filter2() -> Result<()> {
  let reader = StringReader::new("test");
  let stream = whitespace_mock_tokenizer(reader)?;
  let mut stream = token_filter_factory(
    NGramFilterFactory::new,
    &["minGramSize", "2", "maxGramSize", "3"],
  )?
  .create(stream);
  assert_token_stream_contents12(&mut stream, &["te", "tes", "es", "est", "st"])
}

// Retain the original token after the shorter grams.
#[test]
fn test_ngram_filter3() -> Result<()> {
  let reader = StringReader::new("test");
  let stream = whitespace_mock_tokenizer(reader)?;
  let mut stream = token_filter_factory(
    NGramFilterFactory::new,
    &[
      "minGramSize",
      "2",
      "maxGramSize",
      "3",
      "preserveOriginal",
      "true",
    ],
  )?
  .create(stream);
  assert_token_stream_contents12(&mut stream, &["te", "tes", "es", "est", "st", "test"])
}

// Decode the suffix before splitting the token. Each one- or two-character gram must retain the
// same binary float payload.
#[test]
fn test_ngram_filter_payload() -> Result<()> {
  let reader = StringReader::new("test|0.1");
  let stream = whitespace_mock_tokenizer(reader)?;
  let stream = token_filter_factory(
    DelimitedPayloadTokenFilterFactory::new_float,
    &["encoder", "float"],
  )?
  .create(stream);
  let mut stream = token_filter_factory(
    NGramFilterFactory::new,
    &["minGramSize", "1", "maxGramSize", "2"],
  )?
  .create(stream);
  stream.reset()?;
  while stream.increment_token()? {
    let att = stream.get_attribute_source();
    assert!(att.has_attribute(AttributeKey::Payload));
    let data = att.get_payload()?.expect("payload");
    let value = PayloadHelper::decode_float(&data.bytes)?;
    assert_eq!(0.1_f32, value);
  }
  stream.end()?;
  stream.close()
}

// The default edge tokenizer emits the first character only.
#[test]
fn test_edge_ngram_tokenizer() -> Result<()> {
  let reader = StringReader::new("test");
  let mut stream = tokenizer_factory(EdgeNGramTokenizerFactory::new, &[])?.create()?;
  stream.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut stream, &["t"])
}

// Generate both one- and two-character prefixes.
#[test]
fn test_edge_ngram_tokenizer2() -> Result<()> {
  let reader = StringReader::new("test");
  let mut stream = tokenizer_factory(
    EdgeNGramTokenizerFactory::new,
    &["minGramSize", "1", "maxGramSize", "2"],
  )?
  .create()?;
  stream.set_reader(reader.into())?;
  assert_token_stream_contents12(&mut stream, &["t", "te"])
}

// Reproduce the old edge filter default with both bounds set to one.
#[test]
fn test_edge_ngram_filter() -> Result<()> {
  let reader = StringReader::new("test");
  let stream = whitespace_mock_tokenizer(reader)?;
  let mut stream = token_filter_factory(
    EdgeNGramFilterFactory::new,
    &["minGramSize", "1", "maxGramSize", "1"],
  )?
  .create(stream);
  assert_token_stream_contents12(&mut stream, &["t"])
}

// Apply the configured prefix range to each token.
#[test]
fn test_edge_ngram_filter2() -> Result<()> {
  let reader = StringReader::new("test");
  let stream = whitespace_mock_tokenizer(reader)?;
  let mut stream = token_filter_factory(
    EdgeNGramFilterFactory::new,
    &["minGramSize", "1", "maxGramSize", "2"],
  )?
  .create(stream);
  assert_token_stream_contents12(&mut stream, &["t", "te"])
}

// Preserve the original term alongside the prefixes.
#[test]
fn test_edge_ngram_filter3() -> Result<()> {
  let reader = StringReader::new("test");
  let stream = whitespace_mock_tokenizer(reader)?;
  let mut stream = token_filter_factory(
    EdgeNGramFilterFactory::new,
    &[
      "minGramSize",
      "1",
      "maxGramSize",
      "2",
      "preserveOriginal",
      "true",
    ],
  )?
  .create(stream);
  assert_token_stream_contents12(&mut stream, &["t", "te", "test"])
}

// The edge filter emits prefixes of the text before the delimiter. Every prefix must carry the
// float encoded by the upstream filter.
#[test]
fn test_edge_ngram_filter_payload() -> Result<()> {
  let reader = StringReader::new("test|0.1");
  let stream = whitespace_mock_tokenizer(reader)?;
  let stream = token_filter_factory(
    DelimitedPayloadTokenFilterFactory::new_float,
    &["encoder", "float"],
  )?
  .create(stream);
  let mut stream = token_filter_factory(
    EdgeNGramFilterFactory::new,
    &["minGramSize", "1", "maxGramSize", "2"],
  )?
  .create(stream);
  stream.reset()?;
  while stream.increment_token()? {
    let att = stream.get_attribute_source();
    assert!(att.has_attribute(AttributeKey::Payload));
    let data = att.get_payload()?.expect("payload");
    let value = PayloadHelper::decode_float(&data.bytes)?;
    assert_eq!(0.1_f32, value);
  }
  stream.end()?;
  stream.close()
}

// Reject unknown factory arguments instead of silently ignoring them.
#[test]
fn test_bogus_arguments() -> Result<()> {
  let expected =
    tokenizer_factory(NGramTokenizerFactory::new, &["bogusArg", "bogusValue"]).unwrap_err();
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(expected.to_string().contains("Unknown parameters"));
  let expected =
    tokenizer_factory(EdgeNGramTokenizerFactory::new, &["bogusArg", "bogusValue"]).unwrap_err();
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(expected.to_string().contains("Unknown parameters"));
  let expected = token_filter_factory(
    NGramFilterFactory::new,
    &[
      "minGramSize",
      "2",
      "maxGramSize",
      "5",
      "bogusArg",
      "bogusValue",
    ],
  )
  .unwrap_err();
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(expected.to_string().contains("Unknown parameters"));
  let expected = token_filter_factory(
    EdgeNGramFilterFactory::new,
    &[
      "minGramSize",
      "2",
      "maxGramSize",
      "5",
      "bogusArg",
      "bogusValue",
    ],
  )
  .unwrap_err();
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(expected.to_string().contains("Unknown parameters"));
  Ok(())
}
