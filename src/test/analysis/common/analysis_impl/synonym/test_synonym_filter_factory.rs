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
use crate::analysis::common::analysis_impl::synonym::synonym_filter_factory::SynonymFilterFactory;
use crate::analysis::common::analysis_impl::synonym::synonym_map::SynonymMap;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::analysis::token_stream::TokenStreamEnum2;
use crate::core::util::error::lucene_error::LuceneErrorKind;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory_with_loader;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents14;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::string_mock_resource_loader::StringMockResourceLoader;
use std::path::Path;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestSynonymFilterFactory;

fn token_filter_factory(args: &[&str]) -> Result<SynonymFilterFactory<Arc<SynonymMap>>> {
  let loader = Path::new(file!())
    .parent()
    .expect("test resource directory");
  token_filter_factory_with_loader(SynonymFilterFactory::new, loader, args)
}

// The Solr rule expands "GB" into three alternatives at the same position as the original.
fn check_solr_synonyms(factory: SynonymFilterFactory<Arc<SynonymMap>>) -> Result<()> {
  let reader = StringReader::new("GB");
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader.into())?;
  let mut stream = factory.create(stream);
  assert!(matches!(stream, TokenStreamEnum2::B(_)));
  assert_token_stream_contents14(
    &mut stream,
    &["GB", "gib", "gigabyte", "gigabytes"],
    Some(&[1, 0, 0, 0]),
  )
}

// The WordNet fixture gives "second" two alternatives with zero position increments.
fn check_wordnet_synonyms(factory: SynonymFilterFactory<Arc<SynonymMap>>) -> Result<()> {
  let reader = StringReader::new("second");
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader.into())?;
  let mut stream = factory.create(stream);
  assert!(matches!(stream, TokenStreamEnum2::B(_)));
  assert_token_stream_contents14(&mut stream, &["second", "2nd", "two"], Some(&[1, 0, 0]))
}
#[test]
fn test_synonyms() -> Result<()> {
  check_solr_synonyms(token_filter_factory(&["synonyms", "synonyms.txt"])?)
}
// An empty rule file must pass "GB" through without adding synonyms.
#[test]
fn test_empty_synonyms() -> Result<()> {
  let reader = StringReader::new("GB");
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader.into())?;
  let mut stream = token_filter_factory_with_loader(
    SynonymFilterFactory::new,
    &StringMockResourceLoader::new(""),
    &["synonyms", "synonyms.txt"],
  )?
  .create(stream);
  assert_token_stream_contents12(&mut stream, &["GB"])
}

// Check both short format names and the fully qualified name of the Solr parser.
#[test]
fn test_format() -> Result<()> {
  check_solr_synonyms(token_filter_factory(&[
    "synonyms",
    "synonyms.txt",
    "format",
    "solr",
  ])?)?;
  check_wordnet_synonyms(token_filter_factory(&[
    "synonyms",
    "synonyms-wordnet.txt",
    "format",
    "wordnet",
  ])?)?;
  check_solr_synonyms(token_filter_factory(&[
    "synonyms",
    "synonyms.txt",
    "format",
    "org.apache.lucene.analysis.synonym.SolrSynonymParser",
  ])?)
}

#[test]
fn test_bogus_arguments() {
  let expected = token_filter_factory(&["synonyms", "synonyms.txt", "bogusArg", "bogusValue"])
    .err()
    .expect("bogus argument");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(expected.to_string().contains("Unknown parameters"));
}

// The configured analyzer already supplies a tokenizer. Specifying a separate tokenizer factory
// is an error.
#[test]
fn test_analyzer() -> Result<()> {
  let analyzer = "org.apache.lucene.analysis.cjk.CJKAnalyzer";
  let tokenizer_factory = "org.apache.lucene.analysis.pattern.PatternTokenizerFactory";
  let _factory = token_filter_factory(&["synonyms", "synonyms2.txt", "analyzer", analyzer])?;
  let expected = token_filter_factory(&[
    "synonyms",
    "synonyms.txt",
    "analyzer",
    analyzer,
    "tokenizerFactory",
    tokenizer_factory,
  ])
  .err()
  .expect("conflicting arguments");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(
    expected
      .to_string()
      .contains("Analyzer and TokenizerFactory can't be specified both")
  );
  Ok(())
}

#[test]
fn test_tokenizer_factory_arguments() -> Result<()> {
  let clazz = "org.apache.lucene.analysis.pattern.PatternTokenizerFactory";
  // Pass the tokenizer arguments directly, then repeat with the optional namespace prefix.
  let _factory = token_filter_factory(&[
    "synonyms",
    "synonyms.txt",
    "tokenizerFactory",
    clazz,
    "pattern",
    "(.*)",
    "group",
    "0",
  ])?;
  let _factory = token_filter_factory(&[
    "synonyms",
    "synonyms.txt",
    "tokenizerFactory",
    clazz,
    "tokenizerFactory.pattern",
    "(.*)",
    "tokenizerFactory.group",
    "0",
  ])?;
  // Both a missing pattern and an unrecognized tokenizer option must fail when loading the rules.
  assert!(token_filter_factory(&["synonyms", "synonyms.txt", "tokenizerFactory", clazz]).is_err());
  assert!(
    token_filter_factory(&[
      "synonyms",
      "synonyms.txt",
      "tokenizerFactory",
      clazz,
      "tokenizerFactory.pattern",
      "(.*)",
      "tokenizerFactory.bogusbogusbogus",
      "bogus",
      "tokenizerFactory.group",
      "0"
    ])
    .is_err()
  );
  Ok(())
}
