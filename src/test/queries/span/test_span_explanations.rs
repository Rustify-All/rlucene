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

use super::base_span_explanation_test_case::BaseSpanExplanationTestCase;
use crate::core::analysis::analyzer::Analyzer;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::term::Term;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::weight::Weight;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::Number;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::test_framework::core::search::base_explanation_test_case::{
  BaseExplanationTestCase, BaseExplanationTestContext, before_class_test_explanations,
};
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_searcher, new_text_field, random,
};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

/// Span query explanation tests.
struct TestSpanExplanations;

impl BaseExplanationTestCase for TestSpanExplanations {}
impl BaseSpanExplanationTestCase for TestSpanExplanations {}

const FIELD_CONTENT: &str = "content";

static CONTEXT: LazyLock<BaseExplanationTestContext> = LazyLock::new(|| {
  before_class_test_explanations(&mut random()).expect("failed to initialize TestSpanExplanations")
});

// Simple SpanTermQueries.

#[test]
fn test_st1() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.st("w1");
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1, 2, 3])
}

#[test]
fn test_st2() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.st("w1");
  let q = BoostQuery::new(Query::from(q), 1000.0)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1, 2, 3])
}

#[test]
fn test_st4() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.st("xx");
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[2, 3])
}

#[test]
fn test_st5() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.st("xx");
  let q = BoostQuery::new(Query::from(q), 1000.0)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[2, 3])
}

// SpanFirstQueries.

// TODO: Port TestSpanExplanations.testSF1 after implementing SpanFirstQuery.
#[test]
#[ignore = "requires SpanFirstQuery"]
fn test_sf1() {}

// TODO: Port TestSpanExplanations.testSF2 after implementing SpanFirstQuery.
#[test]
#[ignore = "requires SpanFirstQuery"]
fn test_sf2() {}

// TODO: Port TestSpanExplanations.testSF4 after implementing SpanFirstQuery.
#[test]
#[ignore = "requires SpanFirstQuery"]
fn test_sf4() {}

// TODO: Port TestSpanExplanations.testSF5 after implementing SpanFirstQuery.
#[test]
#[ignore = "requires SpanFirstQuery"]
fn test_sf5() {}

// TODO: Port TestSpanExplanations.testSF6 after implementing SpanFirstQuery.
#[test]
#[ignore = "requires SpanFirstQuery"]
fn test_sf6() {}

// SpanOrQueries.

#[test]
fn test_so1() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.sor(&["w1", "QQ"])?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1, 2, 3])
}

#[test]
fn test_so2() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.sor(&["w1", "w3", "zz"])?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1, 2, 3])
}

#[test]
fn test_so3() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.sor(&["w5", "QQ", "yy"])?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 2, 3])
}

#[test]
fn test_so4() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.sor(&["w5", "QQ", "yy"])?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 2, 3])
}

// SpanNearQueries.

#[test]
fn test_s_near1() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snear(["w1", "QQ"], 100, true)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[])
}

#[test]
fn test_s_near2() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snear(["w1", "xx"], 100, true)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[2, 3])
}

#[test]
fn test_s_near3() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snear(["w1", "xx"], 0, true)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[2])
}

#[test]
fn test_s_near4() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snear(["w1", "xx"], 1, true)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[2, 3])
}

#[test]
fn test_s_near5() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snear(["xx", "w1"], 0, false)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[2])
}

#[test]
fn test_s_near6() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snear(["w1", "w2", "QQ"], 100, true)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[])
}

#[test]
fn test_s_near7() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snear(["w1", "xx", "w2"], 100, true)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[2, 3])
}

#[test]
fn test_s_near8() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snear(["w1", "xx", "w2"], 0, true)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[2])
}

#[test]
fn test_s_near9() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snear(["w1", "xx", "w2"], 1, true)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[2, 3])
}

#[test]
fn test_s_near10() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snear(["xx", "w1", "w2"], 0, false)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[2])
}

#[test]
fn test_s_near11() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snear(["w1", "w2", "w3"], 1, true)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1])
}

// SpanNotQueries.

// TODO: Port TestSpanExplanations.testSNot1 after implementing SpanFirstQuery.
#[test]
#[ignore = "requires SpanFirstQuery"]
fn test_s_not1() {}

// TODO: Port TestSpanExplanations.testSNot2 after implementing SpanFirstQuery.
#[test]
#[ignore = "requires SpanFirstQuery"]
fn test_s_not2() {}

// TODO: Port TestSpanExplanations.testSNot4 after implementing SpanFirstQuery.
#[test]
#[ignore = "requires SpanFirstQuery"]
fn test_s_not4() {}

// TODO: Port TestSpanExplanations.testSNot5 after implementing SpanFirstQuery.
#[test]
#[ignore = "requires SpanFirstQuery"]
fn test_s_not5() {}

#[test]
fn test_s_not7() -> Result<()> {
  let test = TestSpanExplanations;
  let f = test.snear(["w1", "w3"], 10, true)?;
  let q = test.snot(f, test.st("xx"))?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1, 3])
}

#[test]
fn test_s_not10() -> Result<()> {
  let test = TestSpanExplanations;
  let t = test.st("xx");
  let q = test.snot(test.snear(["w1", "w3"], 10, true)?, t)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1, 3])
}

#[test]
fn test_explain_without_scoring() -> Result<()> {
  let query = SpanNearQuery::new(
    [
      SpanTermQuery::new(Term::from_text(FIELD_CONTENT, "dolor")).into(),
      SpanTermQuery::new(Term::from_text(FIELD_CONTENT, "lorem")).into(),
    ],
    0,
    true,
  )?;

  let mut random = random();
  let directory = new_directory_shared(&mut random)?;
  let analyzer: Box<dyn Analyzer> = Box::new(CONTEXT.analyzer.clone());
  let config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  let writer = IndexWriter::new(directory.clone(), config)?;
  let mut doc = Document::new();
  doc.add(new_text_field(
    &mut random,
    FIELD_CONTENT,
    "dolor lorem ipsum",
    Store::Yes,
    &mut HashMap::new(),
  )?);
  writer.add_document(doc)?;
  writer.close()?;

  let reader = Arc::new(directory_reader::open(directory.clone())?);
  let searcher = new_searcher(&mut random, reader.clone())?;
  let weight = query.create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?;
  let context = &searcher.get_leaf_contexts()?[0];
  let explanation = weight.explain(context, 0, &searcher)?;

  assert_eq!(&Number::F32(0.0), explanation.get_value());
  assert_eq!(
    "match spanNear([content:dolor, content:lorem], 0, true) in 0 without score",
    explanation.get_description()
  );
  reader.close()?;
  directory.close()
}

// TODO: Port TestSpanExplanations.test1 after implementing SpanFirstQuery.
#[test]
#[ignore = "requires SpanFirstQuery"]
fn test1() {}

// TODO: Port TestSpanExplanations.test2 after implementing SpanFirstQuery.
#[test]
#[ignore = "requires SpanFirstQuery"]
fn test2() {}
