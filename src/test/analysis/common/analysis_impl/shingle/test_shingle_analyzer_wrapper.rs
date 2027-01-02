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
use crate::analysis::common::analysis_impl::shingle::{
  shingle_analyzer_wrapper::ShingleAnalyzerWrapper,
  shingle_filter::{
    DEFAULT_FILLER_TOKEN, DEFAULT_MAX_SHINGLE_SIZE, DEFAULT_MIN_SHINGLE_SIZE,
    DEFAULT_TOKEN_SEPARATOR,
  },
};
use crate::core::analysis::analyzer::{
  Analyzer, AnalyzerEnum, AnalyzerStoredValue, TokenStreamComponents,
};
use crate::core::analysis::stop_filter::StopFilter;
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::document::{document::Document, field::Store, text_field::TextField};
use crate::core::index::{
  directory_reader,
  index_reader::{IndexReader, IndexReaderContextType},
  index_writer::IndexWriter,
  index_writer_config::IndexWriterConfig,
  standard_directory_reader::StandardDirectoryReader,
  term::Term,
};
use crate::core::search::{
  boolean_clause::Occur,
  boolean_query,
  index_searcher::DefaultIndexSearcher,
  phrase_query,
  score_doc::{ScoreDoc, ScoreDocLike},
  term_query::TermQuery,
  top_docs::TopDocsLike,
};
use crate::core::store::directory::DirEnum;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_analyzes_to1;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_searcher, random,
};
use std::sync::Arc;

struct TestShingleAnalyzerWrapper {
  analyzer: Arc<ShingleAnalyzerWrapper<MockAnalyzer>>,
  searcher: DefaultIndexSearcher<IndexReaderContextType<StandardDirectoryReader<DirEnum>>>,
  directory: Arc<DirEnum>,
}
impl TestShingleAnalyzerWrapper {
  fn set_up() -> Result<Self> {
    let mut rng = random();
    let analyzer = Arc::new(ShingleAnalyzerWrapper::with_max_shingle_size(
      MockAnalyzer::with_automaton(&mut rng, WHITESPACE.clone(), false),
      2,
    )?);
    let directory = new_directory_shared(&mut rng)?;
    let writer = IndexWriter::new(
      directory.clone(),
      IndexWriterConfig::with_analyzer(AnalyzerEnum::Custom(Box::new(analyzer.clone())))?,
    )?;
    for content in [
      "please divide this sentence into shingles",
      "just another test sentence",
      "a sentence which contains no test",
    ] {
      let mut doc = Document::new();
      doc.add(TextField::from_string(
        "content",
        content.to_owned(),
        Store::Yes,
      )?);
      writer.add_document(&mut doc)?;
    }
    writer.close()?;
    let reader = directory_reader::open(directory.clone())?;
    let searcher = new_searcher(&mut rng, reader)?;
    Ok(Self {
      analyzer,
      searcher,
      directory,
    })
  }
  fn tear_down(self) -> Result<()> {
    self.searcher.get_index_reader().close()?;
    self.directory.close()?;
    Arc::into_inner(self.analyzer)
      .expect("writer released the analyzer")
      .close()
  }
  fn compare_ranks(hits: &[ScoreDoc], ranks: &[i32]) {
    assert_eq!(ranks.len(), hits.len());
    for (i, rank) in ranks.iter().enumerate() {
      assert_eq!(*rank, hits[i].doc());
    }
  }
}

#[test]
fn test_shingle_analyzer_wrapper_phrase_query() -> Result<()> {
  let case = TestShingleAnalyzerWrapper::set_up()?;
  let mut builder = phrase_query::Builder::new();
  {
    let mut ts = case
      .analyzer
      .token_stream("content", "this sentence".into())?;
    let mut j = -1;
    ts.reset()?;
    while ts.increment_token()? {
      let att = ts.get_attribute_source();
      j += att.get_position_increment()?;
      let term_text: String = att.buffer()?[..att.length()?].iter().collect();
      builder.add(
        Term::from_text("content", &term_text),
        usize::try_from(j).expect("nonnegative token position"),
      )?;
    }
    ts.end()?;
    ts.close()?;
  }
  let q = builder.build()?;
  let hits = case.searcher.search(q, 1000)?;
  TestShingleAnalyzerWrapper::compare_ranks(hits.score_docs(), &[0]);
  case.tear_down()
}
#[test]
fn test_shingle_analyzer_wrapper_boolean_query() -> Result<()> {
  let case = TestShingleAnalyzerWrapper::set_up()?;
  let mut q = boolean_query::Builder::new();
  {
    let mut ts = case
      .analyzer
      .token_stream("content", "test sentence".into())?;
    ts.reset()?;
    while ts.increment_token()? {
      let att = ts.get_attribute_source();
      let term_text: String = att.buffer()?[..att.length()?].iter().collect();
      q.add(
        TermQuery::new(Term::from_text("content", &term_text)),
        Occur::Should,
      )?;
    }
    ts.end()?;
    ts.close()?;
  }
  let hits = case.searcher.search(q.build(), 1000)?;
  TestShingleAnalyzerWrapper::compare_ranks(hits.score_docs(), &[1, 2, 0]);
  case.tear_down()
}
#[test]
fn test_reusable_token_stream() -> Result<()> {
  let case = TestShingleAnalyzerWrapper::set_up()?;
  let mut analyzer = ShingleAnalyzerWrapper::with_max_shingle_size(
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    2,
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please divide into shingles",
    &[
      "please",
      "please divide",
      "divide",
      "divide into",
      "into",
      "into shingles",
      "shingles",
    ],
    Some(&[0, 0, 7, 7, 14, 14, 19]),
    Some(&[6, 13, 13, 18, 18, 27, 27]),
    None,
    Some(&[1, 0, 1, 0, 1, 0, 1]),
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "divide me up again",
    &[
      "divide",
      "divide me",
      "me",
      "me up",
      "up",
      "up again",
      "again",
    ],
    Some(&[0, 0, 7, 7, 10, 10, 13]),
    Some(&[6, 9, 9, 12, 12, 18, 18]),
    None,
    Some(&[1, 0, 1, 0, 1, 0, 1]),
  )?;
  analyzer.close()?;
  case.tear_down()
}
#[test]
fn test_non_default_min_shingle_size() -> Result<()> {
  let case = TestShingleAnalyzerWrapper::set_up()?;
  let mut analyzer = ShingleAnalyzerWrapper::with_sizes(
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    3,
    4,
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please divide this sentence into shingles",
    &[
      "please",
      "please divide this",
      "please divide this sentence",
      "divide",
      "divide this sentence",
      "divide this sentence into",
      "this",
      "this sentence into",
      "this sentence into shingles",
      "sentence",
      "sentence into shingles",
      "into",
      "shingles",
    ],
    Some(&[0, 0, 0, 7, 7, 7, 14, 14, 14, 19, 19, 28, 33]),
    Some(&[6, 18, 27, 13, 27, 32, 18, 32, 41, 27, 41, 32, 41]),
    None,
    Some(&[1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 1, 1]),
  )?;
  analyzer.close()?;
  let mut analyzer = ShingleAnalyzerWrapper::with_options(
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    3,
    4,
    Some(DEFAULT_TOKEN_SEPARATOR),
    false,
    false,
    Some(DEFAULT_FILLER_TOKEN),
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please divide this sentence into shingles",
    &[
      "please divide this",
      "please divide this sentence",
      "divide this sentence",
      "divide this sentence into",
      "this sentence into",
      "this sentence into shingles",
      "sentence into shingles",
    ],
    Some(&[0, 0, 7, 7, 14, 14, 19]),
    Some(&[18, 27, 27, 32, 32, 41, 41]),
    None,
    Some(&[1, 0, 1, 0, 1, 0, 1]),
  )?;
  analyzer.close()?;
  case.tear_down()
}
#[test]
fn test_non_default_min_and_same_max_shingle_size() -> Result<()> {
  let case = TestShingleAnalyzerWrapper::set_up()?;
  let mut analyzer = ShingleAnalyzerWrapper::with_sizes(
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    3,
    3,
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please divide this sentence into shingles",
    &[
      "please",
      "please divide this",
      "divide",
      "divide this sentence",
      "this",
      "this sentence into",
      "sentence",
      "sentence into shingles",
      "into",
      "shingles",
    ],
    Some(&[0, 0, 7, 7, 14, 14, 19, 19, 28, 33]),
    Some(&[6, 18, 13, 27, 18, 32, 27, 41, 32, 41]),
    None,
    Some(&[1, 0, 1, 0, 1, 0, 1, 0, 1, 1]),
  )?;
  analyzer.close()?;
  let mut analyzer = ShingleAnalyzerWrapper::with_options(
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    3,
    3,
    Some(DEFAULT_TOKEN_SEPARATOR),
    false,
    false,
    Some(DEFAULT_FILLER_TOKEN),
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please divide this sentence into shingles",
    &[
      "please divide this",
      "divide this sentence",
      "this sentence into",
      "sentence into shingles",
    ],
    Some(&[0, 7, 14, 19]),
    Some(&[18, 27, 32, 41]),
    None,
    Some(&[1, 1, 1, 1]),
  )?;
  analyzer.close()?;
  case.tear_down()
}
#[test]
fn test_no_token_separator() -> Result<()> {
  let case = TestShingleAnalyzerWrapper::set_up()?;
  let mut analyzer = ShingleAnalyzerWrapper::with_options(
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    DEFAULT_MIN_SHINGLE_SIZE,
    DEFAULT_MAX_SHINGLE_SIZE,
    Some(""),
    true,
    false,
    Some(DEFAULT_FILLER_TOKEN),
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please divide into shingles",
    &[
      "please",
      "pleasedivide",
      "divide",
      "divideinto",
      "into",
      "intoshingles",
      "shingles",
    ],
    Some(&[0, 0, 7, 7, 14, 14, 19]),
    Some(&[6, 13, 13, 18, 18, 27, 27]),
    None,
    Some(&[1, 0, 1, 0, 1, 0, 1]),
  )?;
  analyzer.close()?;
  let mut analyzer = ShingleAnalyzerWrapper::with_options(
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    DEFAULT_MIN_SHINGLE_SIZE,
    DEFAULT_MAX_SHINGLE_SIZE,
    Some(""),
    false,
    false,
    Some(DEFAULT_FILLER_TOKEN),
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please divide into shingles",
    &["pleasedivide", "divideinto", "intoshingles"],
    Some(&[0, 7, 14]),
    Some(&[13, 18, 27]),
    None,
    Some(&[1, 1, 1]),
  )?;
  analyzer.close()?;
  case.tear_down()
}
#[test]
fn test_null_token_separator() -> Result<()> {
  let case = TestShingleAnalyzerWrapper::set_up()?;
  let mut analyzer = ShingleAnalyzerWrapper::with_options(
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    DEFAULT_MIN_SHINGLE_SIZE,
    DEFAULT_MAX_SHINGLE_SIZE,
    None,
    true,
    false,
    Some(DEFAULT_FILLER_TOKEN),
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please divide into shingles",
    &[
      "please",
      "pleasedivide",
      "divide",
      "divideinto",
      "into",
      "intoshingles",
      "shingles",
    ],
    Some(&[0, 0, 7, 7, 14, 14, 19]),
    Some(&[6, 13, 13, 18, 18, 27, 27]),
    None,
    Some(&[1, 0, 1, 0, 1, 0, 1]),
  )?;
  analyzer.close()?;
  let mut analyzer = ShingleAnalyzerWrapper::with_options(
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    DEFAULT_MIN_SHINGLE_SIZE,
    DEFAULT_MAX_SHINGLE_SIZE,
    Some(""),
    false,
    false,
    Some(DEFAULT_FILLER_TOKEN),
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please divide into shingles",
    &["pleasedivide", "divideinto", "intoshingles"],
    Some(&[0, 7, 14]),
    Some(&[13, 18, 27]),
    None,
    Some(&[1, 1, 1]),
  )?;
  analyzer.close()?;
  case.tear_down()
}
#[test]
fn test_alt_token_separator() -> Result<()> {
  let case = TestShingleAnalyzerWrapper::set_up()?;
  let mut analyzer = ShingleAnalyzerWrapper::with_options(
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    DEFAULT_MIN_SHINGLE_SIZE,
    DEFAULT_MAX_SHINGLE_SIZE,
    Some("<SEP>"),
    true,
    false,
    Some(DEFAULT_FILLER_TOKEN),
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please divide into shingles",
    &[
      "please",
      "please<SEP>divide",
      "divide",
      "divide<SEP>into",
      "into",
      "into<SEP>shingles",
      "shingles",
    ],
    Some(&[0, 0, 7, 7, 14, 14, 19]),
    Some(&[6, 13, 13, 18, 18, 27, 27]),
    None,
    Some(&[1, 0, 1, 0, 1, 0, 1]),
  )?;
  analyzer.close()?;
  let mut analyzer = ShingleAnalyzerWrapper::with_options(
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    DEFAULT_MIN_SHINGLE_SIZE,
    DEFAULT_MAX_SHINGLE_SIZE,
    Some("<SEP>"),
    false,
    false,
    Some(DEFAULT_FILLER_TOKEN),
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please divide into shingles",
    &["please<SEP>divide", "divide<SEP>into", "into<SEP>shingles"],
    Some(&[0, 7, 14]),
    Some(&[13, 18, 27]),
    None,
    Some(&[1, 1, 1]),
  )?;
  analyzer.close()?;
  case.tear_down()
}
#[test]
fn test_alt_filler_token() -> Result<()> {
  let case = TestShingleAnalyzerWrapper::set_up()?;
  struct Delegate(AnalyzerStoredValue);
  impl Analyzer for Delegate {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let stop_set = StopFilter::make_stop_set(["into"]);
      let tokenizer =
        MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
      let filter = StopFilter::new(tokenizer, stop_set);
      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(filter)),
        None,
      ))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.0
    }
  }
  impl Closeable for Delegate {
    fn close(&mut self) -> Result<()> {
      self.0.close()
    }
  }
  let mut analyzer = ShingleAnalyzerWrapper::with_options(
    Delegate(AnalyzerStoredValue::new()),
    DEFAULT_MIN_SHINGLE_SIZE,
    DEFAULT_MAX_SHINGLE_SIZE,
    Some(DEFAULT_TOKEN_SEPARATOR),
    true,
    false,
    Some("--"),
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please divide into shingles",
    &[
      "please",
      "please divide",
      "divide",
      "divide --",
      "-- shingles",
      "shingles",
    ],
    Some(&[0, 0, 7, 7, 19, 19]),
    Some(&[6, 13, 13, 19, 27, 27]),
    None,
    Some(&[1, 0, 1, 0, 1, 1]),
  )?;
  analyzer.close()?;
  let mut analyzer = ShingleAnalyzerWrapper::with_options(
    Delegate(AnalyzerStoredValue::new()),
    DEFAULT_MIN_SHINGLE_SIZE,
    DEFAULT_MAX_SHINGLE_SIZE,
    Some(DEFAULT_TOKEN_SEPARATOR),
    false,
    false,
    None,
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please divide into shingles",
    &["please divide", "divide ", " shingles"],
    Some(&[0, 7, 19]),
    Some(&[13, 19, 27]),
    None,
    Some(&[1, 1, 1]),
  )?;
  analyzer.close()?;
  let mut analyzer = ShingleAnalyzerWrapper::with_options(
    Delegate(AnalyzerStoredValue::new()),
    DEFAULT_MIN_SHINGLE_SIZE,
    DEFAULT_MAX_SHINGLE_SIZE,
    Some(DEFAULT_TOKEN_SEPARATOR),
    false,
    false,
    Some(""),
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please divide into shingles",
    &["please divide", "divide ", " shingles"],
    Some(&[0, 7, 19]),
    Some(&[13, 19, 27]),
    None,
    Some(&[1, 1, 1]),
  )?;
  analyzer.close()?;
  case.tear_down()
}
#[test]
fn test_output_unigrams_if_no_shingles_single_token() -> Result<()> {
  let case = TestShingleAnalyzerWrapper::set_up()?;
  let mut analyzer = ShingleAnalyzerWrapper::with_options(
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    DEFAULT_MIN_SHINGLE_SIZE,
    DEFAULT_MAX_SHINGLE_SIZE,
    Some(""),
    false,
    true,
    Some(DEFAULT_FILLER_TOKEN),
  )?;
  assert_analyzes_to1(
    &mut random(),
    &analyzer,
    "please",
    &["please"],
    Some(&[0]),
    Some(&[6]),
    None,
    Some(&[1]),
  )?;
  analyzer.close()?;
  case.tear_down()
}
