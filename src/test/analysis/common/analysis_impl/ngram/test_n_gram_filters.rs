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
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::index::BytesRef;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::{
  token_filter_factory, tokenizer_factory,
};
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use rand::rngs::StdRng;
use std::collections::HashMap;

#[allow(dead_code)] // for quick search
struct TestNGramFilters;

fn whitespace_mock_tokenizer(reader: StringReader) -> Result<MockTokenizer<StdRng>> {
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader.into())?;
  Ok(stream)
}

// Test fixture for the float payload encoder and the default '|' delimiter.
struct DelimitedPayloadTokenFilterFactory;

impl DelimitedPayloadTokenFilterFactory {
  fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    AbstractAnalysisFactory::new(args)?;
    assert_eq!(AbstractAnalysisFactory::require(args, "encoder")?, "float");
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self)
  }
}
impl TokenFilterFactory for DelimitedPayloadTokenFilterFactory {
  type Stream<T: TokenStream> = DelimitedPayloadTokenFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, mut input: T) -> Self::Stream<T> {
    input.get_attribute_source_mut().ensure_payload_attribute();
    DelimitedPayloadTokenFilter(input)
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}

struct DelimitedPayloadTokenFilter<T>(T);
impl<T: TokenStream> TokenStream for DelimitedPayloadTokenFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.0.increment_token()? {
      return Ok(false);
    }
    let att = self.0.get_attribute_source_mut();
    let (len, buf) = att.char_term_buffer()?;
    if let Some(i) = buf[..len].iter().position(|&ch| ch == '|') {
      let value = buf[i + 1..len]
        .iter()
        .collect::<String>()
        .parse::<f32>()
        .expect("float payload");
      att.set_payload(Some(BytesRef::from_bytes(value.to_be_bytes().to_vec())))?;
      att.set_length(i)?;
    } else {
      att.set_payload(None)?;
    }
    Ok(true)
  }
  fn get_attribute_source(&self) -> &T::Attrs {
    self.0.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut T::Attrs {
    self.0.get_attribute_source_mut()
  }
  fn reset(&mut self) -> Result<()> {
    self.0.reset()
  }
  fn end(&mut self) -> Result<()> {
    self.0.end()
  }
}
impl<T: TokenStream> Closeable for DelimitedPayloadTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.0.close()
  }
}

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

// Every gram must carry the original floating-point payload.
#[test]
fn test_ngram_filter_payload() -> Result<()> {
  let reader = StringReader::new("test|0.1");
  let stream = whitespace_mock_tokenizer(reader)?;
  let stream = token_filter_factory(
    DelimitedPayloadTokenFilterFactory::new,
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
    let value = f32::from_be_bytes(data.as_byte_slice().try_into().expect("four bytes"));
    assert_eq!(value, 0.1_f32);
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

// Every prefix must carry the original floating-point payload.
#[test]
fn test_edge_ngram_filter_payload() -> Result<()> {
  let reader = StringReader::new("test|0.1");
  let stream = whitespace_mock_tokenizer(reader)?;
  let stream = token_filter_factory(
    DelimitedPayloadTokenFilterFactory::new,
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
    let value = f32::from_be_bytes(data.as_byte_slice().try_into().expect("four bytes"));
    assert_eq!(value, 0.1_f32);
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
