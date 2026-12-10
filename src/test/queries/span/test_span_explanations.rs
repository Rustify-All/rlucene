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
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder as BooleanQueryBuilder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::disjunction_max_query::DisjunctionMaxQuery;
use crate::core::search::phrase_query::PhraseQuery;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::term_query::TermQuery;
use crate::core::search::weight::Weight;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::Number;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::test_framework::core::search::base_explanation_test_case::{
  BaseExplanationTestCase, BaseExplanationTestContext, FIELD, before_class_test_explanations,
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

#[test]
fn test_sf1() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.sf("w1", 1);
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1, 2, 3])
}

#[test]
fn test_sf2() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.sf("w1", 1);
  let q = BoostQuery::new(Query::from(q), 1000.0)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1, 2, 3])
}

#[test]
fn test_sf4() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.sf("xx", 2);
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[2])
}

#[test]
fn test_sf5() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.sf("yy", 2);
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[])
}

#[test]
fn test_sf6() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.sf("yy", 4);
  let q = BoostQuery::new(Query::from(q), 1000.0)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[2])
}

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

#[test]
fn test_s_not1() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snot(test.sf("w1", 10), test.st("QQ"))?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1, 2, 3])
}

#[test]
fn test_s_not2() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snot(test.sf("w1", 10), test.st("QQ"))?;
  let q = BoostQuery::new(Query::from(q), 1000.0)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1, 2, 3])
}

#[test]
fn test_s_not4() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snot(test.sf("w1", 10), test.st("xx"))?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1, 2, 3])
}

#[test]
fn test_s_not5() -> Result<()> {
  let test = TestSpanExplanations;
  let q = test.snot(test.sf("w1", 10), test.st("xx"))?;
  let q = BoostQuery::new(Query::from(q), 1000.0)?;
  test.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1, 2, 3])
}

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

#[test]
fn test1() -> Result<()> {
  let test = TestSpanExplanations;
  let mut q = BooleanQueryBuilder::new();

  let phrase_query = PhraseQuery::from_terms(1, FIELD, ["w1", "w2"])?;
  q.add(phrase_query, Occur::Must)?;
  q.add(
    test.snear_with_clauses([test.st("w2"), test.sor(&["w5", "zz"])?], 4, true)?,
    Occur::Should,
  )?;
  q.add(
    test.snear_with_clauses([test.sf("w3", 2), test.st("w2"), test.st("w3")], 5, true)?,
    Occur::Should,
  )?;

  let mut t = BooleanQueryBuilder::new();
  t.add(TermQuery::new(Term::from_text(FIELD, "xx")), Occur::Must)?;
  t.add(test.match_these_items(&[1, 3])?, Occur::Filter)?;
  q.add(BoostQuery::new(t.build(), 1000.0)?, Occur::Should)?;

  let t = ConstantScoreQuery::new(test.match_these_items(&[0, 2])?);
  q.add(BoostQuery::new(t, 30.0)?, Occur::Should)?;

  let mut disjuncts = vec![
    test
      .snear_with_clauses([test.st("w2"), test.sor(&["w5", "zz"])?], 4, true)?
      .into(),
    TermQuery::new(Term::from_text(FIELD, "QQ")).into(),
  ];

  let mut xx_yy_zz = BooleanQueryBuilder::new();
  xx_yy_zz.add(TermQuery::new(Term::from_text(FIELD, "xx")), Occur::Should)?;
  xx_yy_zz.add(TermQuery::new(Term::from_text(FIELD, "yy")), Occur::Should)?;
  xx_yy_zz.add(TermQuery::new(Term::from_text(FIELD, "zz")), Occur::MustNot)?;
  disjuncts.push(xx_yy_zz.build().into());

  let mut xx_w1 = BooleanQueryBuilder::new();
  xx_w1.add(TermQuery::new(Term::from_text(FIELD, "xx")), Occur::MustNot)?;
  xx_w1.add(TermQuery::new(Term::from_text(FIELD, "w1")), Occur::MustNot)?;
  disjuncts.push(xx_w1.build().into());

  let disjuncts2 = [
    TermQuery::new(Term::from_text(FIELD, "w1")).into(),
    TermQuery::new(Term::from_text(FIELD, "w2")).into(),
    TermQuery::new(Term::from_text(FIELD, "w3")).into(),
  ];
  disjuncts.push(DisjunctionMaxQuery::new(disjuncts2, 0.5)?.into());
  q.add(DisjunctionMaxQuery::new(disjuncts, 0.2)?, Occur::Should)?;

  let mut b = BooleanQueryBuilder::new();
  b.set_minimum_number_should_match(2);
  b.add(test.snear(["w1", "w2"], 1, true)?, Occur::Should)?;
  b.add(test.snear(["w2", "w3"], 1, true)?, Occur::Should)?;
  b.add(test.snear(["w1", "w3"], 3, true)?, Occur::Should)?;
  q.add(b.build(), Occur::Should)?;

  test.q_test(&mut random(), &CONTEXT.searcher, q.build(), &[0, 1, 2])
}

#[test]
fn test2() -> Result<()> {
  let test = TestSpanExplanations;
  let mut q = BooleanQueryBuilder::new();

  let phrase_query = PhraseQuery::from_terms(1, FIELD, ["w1", "w2"])?;
  q.add(phrase_query, Occur::Must)?;
  q.add(
    test.snear_with_clauses([test.st("w2"), test.sor(&["w5", "zz"])?], 4, true)?,
    Occur::Should,
  )?;
  q.add(
    test.snear_with_clauses([test.sf("w3", 2), test.st("w2"), test.st("w3")], 5, true)?,
    Occur::Should,
  )?;

  let mut t = BooleanQueryBuilder::new();
  t.add(TermQuery::new(Term::from_text(FIELD, "xx")), Occur::Must)?;
  t.add(test.match_these_items(&[1, 3])?, Occur::Filter)?;
  q.add(BoostQuery::new(t.build(), 1000.0)?, Occur::Should)?;

  let t = ConstantScoreQuery::new(test.match_these_items(&[0, 2])?);
  q.add(BoostQuery::new(t, 20.0)?, Occur::Should)?;

  let mut disjuncts = vec![
    test
      .snear_with_clauses([test.st("w2"), test.sor(&["w5", "zz"])?], 4, true)?
      .into(),
    TermQuery::new(Term::from_text(FIELD, "QQ")).into(),
  ];

  let mut xx_yy_zz = BooleanQueryBuilder::new();
  xx_yy_zz.add(TermQuery::new(Term::from_text(FIELD, "xx")), Occur::Should)?;
  xx_yy_zz.add(TermQuery::new(Term::from_text(FIELD, "yy")), Occur::Should)?;
  xx_yy_zz.add(TermQuery::new(Term::from_text(FIELD, "zz")), Occur::MustNot)?;
  disjuncts.push(xx_yy_zz.build().into());

  let mut xx_w1 = BooleanQueryBuilder::new();
  xx_w1.add(TermQuery::new(Term::from_text(FIELD, "xx")), Occur::MustNot)?;
  xx_w1.add(TermQuery::new(Term::from_text(FIELD, "w1")), Occur::MustNot)?;
  disjuncts.push(xx_w1.build().into());

  let dm2 = DisjunctionMaxQuery::new(
    [
      TermQuery::new(Term::from_text(FIELD, "w1")).into(),
      TermQuery::new(Term::from_text(FIELD, "w2")).into(),
      TermQuery::new(Term::from_text(FIELD, "w3")).into(),
    ],
    0.5,
  )?;
  disjuncts.push(dm2.into());
  q.add(DisjunctionMaxQuery::new(disjuncts, 0.2)?, Occur::Should)?;

  let mut builder = BooleanQueryBuilder::new();
  builder.set_minimum_number_should_match(2);
  builder.add(test.snear(["w1", "w2"], 1, true)?, Occur::Should)?;
  builder.add(test.snear(["w2", "w3"], 1, true)?, Occur::Should)?;
  builder.add(test.snear(["w1", "w3"], 3, true)?, Occur::Should)?;
  let b = builder.build();
  q.add(BoostQuery::new(b, 0.0)?, Occur::Should)?;

  test.q_test(&mut random(), &CONTEXT.searcher, q.build(), &[0, 1, 2])
}
