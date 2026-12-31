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
use crate::analysis::common::analysis_impl::util::elision_filter_factory::ElisionFilterFactory;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory_with_loader;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use std::path::Path;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestElisionFilterFactory;

fn token_filter_factory(args: &[&str]) -> Result<ElisionFilterFactory<Arc<CharArraySet>>> {
  let loader = Path::new(file!())
    .parent()
    .expect("test resource directory");
  token_filter_factory_with_loader(ElisionFilterFactory::new, loader, args)
}

// Load French articles from a resource and remove the elided article.
#[test]
fn test_elision() -> Result<()> {
  let reader = StringReader::new("l'avion");
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader.into())?;
  let mut stream = token_filter_factory(&["articles", "frenchArticles.txt"])?.create(stream);
  assert_token_stream_contents12(&mut stream, &["avion"])
}

// Without an articles file the factory should recognize the default French articles.
#[test]
fn test_default_articles() -> Result<()> {
  let reader = StringReader::new("l'avion");
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader.into())?;
  let mut stream = token_filter_factory(&[])?.create(stream);
  assert_token_stream_contents12(&mut stream, &["avion"])
}

// With ignoreCase enabled, the lowercase article in the file also matches uppercase L.
#[test]
fn test_case_insensitive() -> Result<()> {
  let reader = StringReader::new("L'avion");
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader.into())?;
  let mut stream =
    token_filter_factory(&["articles", "frenchArticles.txt", "ignoreCase", "true"])?.create(stream);
  assert_token_stream_contents12(&mut stream, &["avion"])
}

// Reject unknown factory arguments instead of silently ignoring them.
#[test]
fn test_bogus_arguments() {
  let Err(expected) = token_filter_factory(&["bogusArg", "bogusValue"]) else {
    panic!("accepted bogus parameter")
  };
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(expected.to_string().contains("Unknown parameters"));
}
