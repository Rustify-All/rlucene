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

/// Applies the shared explanation test cases to span queries.
struct TestSpanExplanations;

impl BaseExplanationTestCase for TestSpanExplanations {}
impl BaseSpanExplanationTestCase for TestSpanExplanations {}

const FIELD_CONTENT: &str = "content";

static CONTEXT: LazyLock<BaseExplanationTestContext> = LazyLock::new(|| {
  before_class_test_explanations(&mut random()).expect("failed to initialize TestSpanExplanations")
});

impl SpanExplanations for TestSpanExplanations {
  fn context(&self) -> &BaseExplanationTestContext {
    &CONTEXT
  }
}

pub(super) trait SpanExplanations: BaseSpanExplanationTestCase {
  fn context(&self) -> &BaseExplanationTestContext;

  // Simple SpanTermQueries.

  fn test_st1(&self) -> Result<()> {
    let q = self.st("w1");
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 1, 2, 3])
  }

  fn test_st2(&self) -> Result<()> {
    let q = self.st("w1");
    let q = BoostQuery::new(Query::from(q), 1000.0)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 1, 2, 3])
  }

  fn test_st4(&self) -> Result<()> {
    let q = self.st("xx");
    self.q_test(&mut random(), &self.context().searcher, q, &[2, 3])
  }

  fn test_st5(&self) -> Result<()> {
    let q = self.st("xx");
    let q = BoostQuery::new(Query::from(q), 1000.0)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[2, 3])
  }

  // SpanFirstQueries.

  fn test_sf1(&self) -> Result<()> {
    let q = self.sf("w1", 1);
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 1, 2, 3])
  }

  fn test_sf2(&self) -> Result<()> {
    let q = self.sf("w1", 1);
    let q = BoostQuery::new(Query::from(q), 1000.0)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 1, 2, 3])
  }

  fn test_sf4(&self) -> Result<()> {
    let q = self.sf("xx", 2);
    self.q_test(&mut random(), &self.context().searcher, q, &[2])
  }

  fn test_sf5(&self) -> Result<()> {
    let q = self.sf("yy", 2);
    self.q_test(&mut random(), &self.context().searcher, q, &[])
  }

  fn test_sf6(&self) -> Result<()> {
    let q = self.sf("yy", 4);
    let q = BoostQuery::new(Query::from(q), 1000.0)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[2])
  }

  // SpanOrQueries.

  fn test_so1(&self) -> Result<()> {
    let q = self.sor(&["w1", "QQ"])?;
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 1, 2, 3])
  }

  fn test_so2(&self) -> Result<()> {
    let q = self.sor(&["w1", "w3", "zz"])?;
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 1, 2, 3])
  }

  fn test_so3(&self) -> Result<()> {
    let q = self.sor(&["w5", "QQ", "yy"])?;
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 2, 3])
  }

  fn test_so4(&self) -> Result<()> {
    let q = self.sor(&["w5", "QQ", "yy"])?;
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 2, 3])
  }

  // SpanNearQueries.

  fn test_s_near1(&self) -> Result<()> {
    let q = self.snear(["w1", "QQ"], 100, true)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[])
  }

  fn test_s_near2(&self) -> Result<()> {
    let q = self.snear(["w1", "xx"], 100, true)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[2, 3])
  }

  fn test_s_near3(&self) -> Result<()> {
    let q = self.snear(["w1", "xx"], 0, true)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[2])
  }

  fn test_s_near4(&self) -> Result<()> {
    let q = self.snear(["w1", "xx"], 1, true)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[2, 3])
  }

  fn test_s_near5(&self) -> Result<()> {
    let q = self.snear(["xx", "w1"], 0, false)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[2])
  }

  fn test_s_near6(&self) -> Result<()> {
    let q = self.snear(["w1", "w2", "QQ"], 100, true)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[])
  }

  fn test_s_near7(&self) -> Result<()> {
    let q = self.snear(["w1", "xx", "w2"], 100, true)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[2, 3])
  }

  fn test_s_near8(&self) -> Result<()> {
    let q = self.snear(["w1", "xx", "w2"], 0, true)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[2])
  }

  fn test_s_near9(&self) -> Result<()> {
    let q = self.snear(["w1", "xx", "w2"], 1, true)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[2, 3])
  }

  fn test_s_near10(&self) -> Result<()> {
    let q = self.snear(["xx", "w1", "w2"], 0, false)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[2])
  }

  fn test_s_near11(&self) -> Result<()> {
    let q = self.snear(["w1", "w2", "w3"], 1, true)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 1])
  }

  // SpanNotQueries.

  fn test_s_not1(&self) -> Result<()> {
    let q = self.snot(self.sf("w1", 10), self.st("QQ"))?;
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 1, 2, 3])
  }

  fn test_s_not2(&self) -> Result<()> {
    let q = self.snot(self.sf("w1", 10), self.st("QQ"))?;
    let q = BoostQuery::new(Query::from(q), 1000.0)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 1, 2, 3])
  }

  fn test_s_not4(&self) -> Result<()> {
    let q = self.snot(self.sf("w1", 10), self.st("xx"))?;
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 1, 2, 3])
  }

  fn test_s_not5(&self) -> Result<()> {
    let q = self.snot(self.sf("w1", 10), self.st("xx"))?;
    let q = BoostQuery::new(Query::from(q), 1000.0)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 1, 2, 3])
  }

  fn test_s_not7(&self) -> Result<()> {
    let f = self.snear(["w1", "w3"], 10, true)?;
    let q = self.snot(f, self.st("xx"))?;
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 1, 3])
  }

  fn test_s_not10(&self) -> Result<()> {
    let t = self.st("xx");
    let q = self.snot(self.snear(["w1", "w3"], 10, true)?, t)?;
    self.q_test(&mut random(), &self.context().searcher, q, &[0, 1, 3])
  }

  fn test_explain_without_scoring(&self) -> Result<()> {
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
    let analyzer: Box<dyn Analyzer> = Box::new(self.context().analyzer.clone());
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

  fn test1(&self) -> Result<()> {
    let mut q = BooleanQueryBuilder::new();

    let phrase_query = PhraseQuery::from_terms(1, FIELD, ["w1", "w2"])?;
    q.add(phrase_query, Occur::Must)?;
    q.add(
      self.snear_with_clauses([self.st("w2"), self.sor(&["w5", "zz"])?], 4, true)?,
      Occur::Should,
    )?;
    q.add(
      self.snear_with_clauses([self.sf("w3", 2), self.st("w2"), self.st("w3")], 5, true)?,
      Occur::Should,
    )?;

    let mut t = BooleanQueryBuilder::new();
    t.add(TermQuery::new(Term::from_text(FIELD, "xx")), Occur::Must)?;
    t.add(self.match_these_items(&[1, 3])?, Occur::Filter)?;
    q.add(BoostQuery::new(t.build(), 1000.0)?, Occur::Should)?;

    let t = ConstantScoreQuery::new(self.match_these_items(&[0, 2])?);
    q.add(BoostQuery::new(t, 30.0)?, Occur::Should)?;

    let mut disjuncts = vec![
      self
        .snear_with_clauses([self.st("w2"), self.sor(&["w5", "zz"])?], 4, true)?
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
    b.add(self.snear(["w1", "w2"], 1, true)?, Occur::Should)?;
    b.add(self.snear(["w2", "w3"], 1, true)?, Occur::Should)?;
    b.add(self.snear(["w1", "w3"], 3, true)?, Occur::Should)?;
    q.add(b.build(), Occur::Should)?;

    self.q_test(
      &mut random(),
      &self.context().searcher,
      q.build(),
      &[0, 1, 2],
    )
  }

  fn test2(&self) -> Result<()> {
    let mut q = BooleanQueryBuilder::new();

    let phrase_query = PhraseQuery::from_terms(1, FIELD, ["w1", "w2"])?;
    q.add(phrase_query, Occur::Must)?;
    q.add(
      self.snear_with_clauses([self.st("w2"), self.sor(&["w5", "zz"])?], 4, true)?,
      Occur::Should,
    )?;
    q.add(
      self.snear_with_clauses([self.sf("w3", 2), self.st("w2"), self.st("w3")], 5, true)?,
      Occur::Should,
    )?;

    let mut t = BooleanQueryBuilder::new();
    t.add(TermQuery::new(Term::from_text(FIELD, "xx")), Occur::Must)?;
    t.add(self.match_these_items(&[1, 3])?, Occur::Filter)?;
    q.add(BoostQuery::new(t.build(), 1000.0)?, Occur::Should)?;

    let t = ConstantScoreQuery::new(self.match_these_items(&[0, 2])?);
    q.add(BoostQuery::new(t, 20.0)?, Occur::Should)?;

    let mut disjuncts = vec![
      self
        .snear_with_clauses([self.st("w2"), self.sor(&["w5", "zz"])?], 4, true)?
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
    builder.add(self.snear(["w1", "w2"], 1, true)?, Occur::Should)?;
    builder.add(self.snear(["w2", "w3"], 1, true)?, Occur::Should)?;
    builder.add(self.snear(["w1", "w3"], 3, true)?, Occur::Should)?;
    let b = builder.build();
    q.add(BoostQuery::new(b, 0.0)?, Occur::Should)?;

    self.q_test(
      &mut random(),
      &self.context().searcher,
      q.build(),
      &[0, 1, 2],
    )
  }
}

// Register the shared tests separately for the matching and non-matching fixtures.
macro_rules! span_explanation_tests {
  ($case:ident) => {
    span_explanation_tests!(
      $case,
      test_st1,
      test_st2,
      test_st4,
      test_st5,
      test_sf1,
      test_sf2,
      test_sf4,
      test_sf5,
      test_sf6,
      test_so1,
      test_so2,
      test_so3,
      test_so4,
      test_s_near1,
      test_s_near2,
      test_s_near3,
      test_s_near4,
      test_s_near5,
      test_s_near6,
      test_s_near7,
      test_s_near8,
      test_s_near9,
      test_s_near10,
      test_s_near11,
      test_s_not1,
      test_s_not2,
      test_s_not4,
      test_s_not5,
      test_s_not7,
      test_s_not10,
      test_explain_without_scoring,
      test1,
      test2,
    );
  };
  ($case:ident, $($name:ident),+ $(,)?) => {
    $(
      #[test]
      fn $name() -> Result<()> {
        $case.$name()
      }
    )+
  };
}
pub(super) use span_explanation_tests;

span_explanation_tests!(TestSpanExplanations);
