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

use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder as BooleanQueryBuilder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::double_values_source::{SCORES, constant};
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::similarities_impl::bm25_similarity::BM25Similarity;
use crate::core::search::similarities_impl::classic_similarity;
use crate::core::search::term_query::TermQuery;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_score_query::FunctionScoreQuery;
use crate::test_framework::core::search::base_explanation_test_case::{
  BaseExplanationTestCase, BaseExplanationTestContext, FIELD, before_class_test_explanations,
};
use crate::test_framework::core::search::similarity::search_similarity;
use crate::test_framework::core::util::lucene_test_case::{
  new_searcher_with_reader, new_searcher_with_reader_and_similarity, random,
};
use std::sync::{Arc, LazyLock};

struct TestFunctionScoreExplanations;

impl BaseExplanationTestCase for TestFunctionScoreExplanations {}

static CONTEXT: LazyLock<BaseExplanationTestContext> = LazyLock::new(|| {
  before_class_test_explanations(&mut random())
    .expect("failed to initialize TestFunctionScoreExplanations")
});

#[test]
fn test_one_term() -> Result<()> {
  let q = TermQuery::new(Term::from_text(FIELD, "w1"));
  let fsq = FunctionScoreQuery::new(q.into(), constant(5.0).into());
  TestFunctionScoreExplanations.q_test(&mut random(), &CONTEXT.searcher, fsq, &[0, 1, 2, 3])
}

#[test]
fn test_boost() -> Result<()> {
  let q = TermQuery::new(Term::from_text(FIELD, "w1"));
  let csq = FunctionScoreQuery::new(q.into(), constant(5.0).into());
  TestFunctionScoreExplanations.q_test(
    &mut random(),
    &CONTEXT.searcher,
    BoostQuery::new(csq, 4.0)?,
    &[0, 1, 2, 3],
  )
}

#[test]
fn test_top_level_boost() -> Result<()> {
  let q = TermQuery::new(Term::from_text(FIELD, "w1"));
  let csq = FunctionScoreQuery::new(q.into(), constant(5.0).into());
  let mut bq_b = BooleanQueryBuilder::new();
  bq_b.add(MatchAllDocsQuery::new(), Occur::Must)?;
  bq_b.add(csq, Occur::Must)?;
  let bq = bq_b.build();
  TestFunctionScoreExplanations.q_test(
    &mut random(),
    &CONTEXT.searcher,
    BoostQuery::new(bq, 6.0)?,
    &[0, 1, 2, 3],
  )
}

#[test]
fn test_explanations_including_score() -> Result<()> {
  let q = TermQuery::new(Term::from_text(FIELD, "w1"));
  let fsq = FunctionScoreQuery::new(q.clone().into(), SCORES);

  let searcher = &CONTEXT.searcher;
  TestFunctionScoreExplanations.q_test(&mut random(), searcher, fsq.clone(), &[0, 1, 2, 3])?;

  let e1 = searcher.explain(q, 0)?;
  let e = searcher.explain(fsq, 0)?;

  assert_eq!(e.get_value(), e1.get_value());
  assert!(e.get_details()[0] == e1, "{e}\n{e1}");
  Ok(())
}

#[test]
fn test_sub_explanations() -> Result<()> {
  let query = FunctionScoreQuery::new(MatchAllDocsQuery::new().into(), constant(5.0).into());
  let mut searcher = new_searcher_with_reader(CONTEXT.searcher.get_index_reader().clone())?;
  // Use a fixed BM25 similarity and check that a boost adds a separate detail to the function
  // explanation.
  searcher.set_similarity(BM25Similarity::new()?);

  let expl = searcher.explain(query.clone(), 0)?;
  let sub_expl = &expl.get_details()[0];
  assert_eq!("constant(5.0)", sub_expl.get_description());
  assert_eq!(0, sub_expl.get_details().len());

  let query = BoostQuery::new(query, 2.0)?;
  let expl = searcher.explain(query.clone(), 0)?;
  assert_eq!(2, expl.get_details().len());
  // function
  assert_eq!(Some(5.0), expl.get_details()[1].get_value().to_f64());
  // boost
  assert_eq!("boost", expl.get_details()[0].get_description());
  assert_eq!(Some(2.0), expl.get_details()[0].get_value().to_f64());

  // Repeat with ClassicSimilarity to exercise a different scoring model.
  let searcher = new_searcher_with_reader_and_similarity(
    searcher.get_index_reader().clone(),
    search_similarity(classic_similarity::new()),
  )?;
  let expl = searcher.explain(query, 0)?;
  assert_eq!(2, expl.get_details().len());
  // function
  assert_eq!(Some(5.0), expl.get_details()[1].get_value().to_f64());
  // boost
  assert_eq!("boost", expl.get_details()[0].get_description());
  assert_eq!(Some(2.0), expl.get_details()[0].get_value().to_f64());
  Ok(())
}
