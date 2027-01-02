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
use crate::analysis::common::analysis_impl::miscellaneous::type_as_synonym_filter_factory::TypeAsSynonymFilterFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents1;
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::token::{self, Token};

#[allow(dead_code)] // for quick search
struct TestTypeAsSynonymFilterFactory;

fn tokens() -> Result<Vec<Token>> {
  Ok(vec![
    token("Visit", "<ALPHANUM>")?,
    token("example.com", "<URL>")?,
  ])
}
#[test]
fn test_basic() -> Result<()> {
  let stream = CannedTokenStream::new(tokens()?);
  let mut stream = token_filter_factory(TypeAsSynonymFilterFactory::new, &[])?.create(stream);
  assert_token_stream_contents1(
    &mut stream,
    &["Visit", "<ALPHANUM>", "example.com", "<URL>"],
    None,
    None,
    Some(&["<ALPHANUM>", "<ALPHANUM>", "<URL>", "<URL>"]),
    Some(&[1, 0, 1, 0]),
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )
}

// Prefixing the synonym text leaves the type attribute unchanged.
#[test]
fn test_prefix() -> Result<()> {
  let stream = CannedTokenStream::new(tokens()?);
  let mut stream =
    token_filter_factory(TypeAsSynonymFilterFactory::new, &["prefix", "_type_"])?.create(stream);
  assert_token_stream_contents1(
    &mut stream,
    &["Visit", "_type_<ALPHANUM>", "example.com", "_type_<URL>"],
    None,
    None,
    Some(&["<ALPHANUM>", "<ALPHANUM>", "<URL>", "<URL>"]),
    Some(&[1, 0, 1, 0]),
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )
}

// Suppress the synonym for the ignored type while still emitting the prefixed URL type.
#[test]
fn test_ignore() -> Result<()> {
  let stream = CannedTokenStream::new(tokens()?);
  let mut stream = token_filter_factory(
    TypeAsSynonymFilterFactory::new,
    &["prefix", "_type_", "ignore", "<ALPHANUM>"],
  )?
  .create(stream);
  assert_token_stream_contents1(
    &mut stream,
    &["Visit", "example.com", "_type_<URL>"],
    None,
    None,
    Some(&["<ALPHANUM>", "<URL>", "<URL>"]),
    Some(&[1, 1, 0]),
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )
}

fn token(term: &str, token_type: &str) -> Result<Token> {
  let mut token = token::new()?;
  token.set_empty()?;
  token.append_str(Some(term))?;
  token.set_type(token_type)?;
  Ok(token)
}
