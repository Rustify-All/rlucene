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

use super::function_test_setup::FunctionTestSetup;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::document::text_field::TextField;
use crate::core::index::directory_reader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::term::Term;
use crate::core::index::two_phase_commit::TwoPhaseCommit;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::double_values_source::{
  DoubleValuesSourceEnum, SCORES, constant, from_double_field, from_int_field, from_long_field,
};
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::phrase_query::PhraseQuery;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::term_query::TermQuery;
use crate::core::search::top_docs::TopDocsLike;
use crate::core::search::weight::Weight;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_score_query::FunctionScoreQuery;
use crate::test_framework::core::search::query::AssertNeedsScores;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::util::DefaultIndexSearchCR;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_searcher, new_searcher_with_reader, random,
  rarely,
};
use std::sync::LazyLock;

struct TestFunctionScoreQuery;

impl FunctionTestSetup for TestFunctionScoreQuery {}

static SEARCHER: LazyLock<DefaultIndexSearchCR> = LazyLock::new(|| {
  TestFunctionScoreQuery::before_class().expect("create the FunctionScoreQuery test index")
});

impl TestFunctionScoreQuery {
  fn before_class() -> Result<DefaultIndexSearchCR> {
    let directory = Self::create_index(&mut random(), true)?;
    new_searcher_with_reader(directory_reader::open(directory)?)
  }
}

#[test]
fn test_equalities() {
  let term_query = |term: &str| -> Query {
    TermQuery::new(Term::from_text(TestFunctionScoreQuery::TEXT_FIELD, term)).into()
  };

  let q1: Query = FunctionScoreQuery::new(term_query("a"), constant(1.0).into()).into();
  let q2: Query = FunctionScoreQuery::new(term_query("b"), constant(1.0).into()).into();
  let q3: Query = FunctionScoreQuery::new(term_query("b"), constant(2.0).into()).into();
  let q4: Query = FunctionScoreQuery::new(term_query("b"), constant(2.0).into()).into();

  QueryUtils::check_from_query(&q1);
  QueryUtils::check_unequal(&q1, &q3);
  QueryUtils::check_unequal(&q1, &q2);
  QueryUtils::check_unequal(&q2, &q3);
  QueryUtils::check_equal(&q3, &q4);

  let bq1: Query = FunctionScoreQuery::boost_by_value(term_query("a"), constant(2.0).into()).into();
  QueryUtils::check_from_query(&bq1);
  let bq2: Query = FunctionScoreQuery::boost_by_value(term_query("a"), constant(4.0).into()).into();
  QueryUtils::check_unequal(&bq1, &bq2);
  let bq3: Query = FunctionScoreQuery::boost_by_value(term_query("b"), constant(4.0).into()).into();
  QueryUtils::check_unequal(&bq1, &bq3);
  QueryUtils::check_unequal(&bq2, &bq3);
  let bq4: Query = FunctionScoreQuery::boost_by_value(term_query("b"), constant(4.0).into()).into();
  QueryUtils::check_equal(&bq3, &bq4);

  let qq1: Query = FunctionScoreQuery::boost_by_query(term_query("a"), term_query("z"), 0.1).into();
  QueryUtils::check_from_query(&qq1);
  let qq2: Query = FunctionScoreQuery::boost_by_query(term_query("a"), term_query("z"), 0.2).into();
  QueryUtils::check_unequal(&qq1, &qq2);
  let qq3: Query = FunctionScoreQuery::boost_by_query(term_query("b"), term_query("z"), 0.1).into();
  QueryUtils::check_unequal(&qq1, &qq3);
  QueryUtils::check_unequal(&qq2, &qq3);
  let qq4: Query =
    FunctionScoreQuery::boost_by_query(term_query("a"), term_query("zz"), 0.1).into();
  QueryUtils::check_unequal(&qq1, &qq4);
  QueryUtils::check_unequal(&qq2, &qq4);
  QueryUtils::check_unequal(&qq3, &qq4);
  let qq5: Query = FunctionScoreQuery::boost_by_query(term_query("a"), term_query("z"), 0.1).into();
  QueryUtils::check_equal(&qq1, &qq5);
}

// Equivalent to FunctionQuery.
#[test]
fn test_simple_source_score() -> Result<()> {
  let searcher = &*SEARCHER;
  let q = FunctionScoreQuery::new(
    TermQuery::new(Term::from_text(TestFunctionScoreQuery::TEXT_FIELD, "first")).into(),
    from_int_field(TestFunctionScoreQuery::INT_FIELD).into(),
  );

  let mut random = random();
  let wrap = rarely(&mut random);
  QueryUtils::check_from_searcher_with_wrap(&mut random, q.clone(), searcher, wrap)?;

  let expected_docs = [4, 7, 9];
  let docs = searcher.search(q, 4)?;
  assert_eq!(expected_docs.len(), docs.total_hits().value());
  for (i, expected) in expected_docs.into_iter().enumerate() {
    assert_eq!(expected, docs.score_docs()[i].doc);
  }
  Ok(())
}

// Equivalent to CustomScoreQuery and BoostedQuery.
#[test]
fn test_score_modifying_source() -> Result<()> {
  let searcher = &*SEARCHER;
  let text_field = TestFunctionScoreQuery::TEXT_FIELD;
  let mut builder = Builder::new();
  builder.add(
    TermQuery::new(Term::from_text(text_field, "first")),
    Occur::Should,
  )?;
  builder.add(
    TermQuery::new(Term::from_text(text_field, "text")),
    Occur::Should,
  )?;
  let bq = builder.build();
  let plain = searcher.search(bq.clone(), 1)?;

  let fq = FunctionScoreQuery::boost_by_value(bq.into(), from_int_field("iii").into());

  let mut random = random();
  let wrap = rarely(&mut random);
  QueryUtils::check_from_searcher_with_wrap(&mut random, fq.clone(), searcher, wrap)?;

  let expected_docs = [4, 7, 9, 8, 12];
  let docs = searcher.search(fq.clone(), 5)?;
  assert_eq!(plain.total_hits().value(), docs.total_hits().value());
  for (i, expected) in expected_docs.into_iter().enumerate() {
    assert_eq!(expected, docs.score_docs()[i].doc);
  }

  let explanation = searcher.explain(fq, 4)?.to_string();
  assert!(explanation.contains("first"));
  assert!(explanation.contains("iii"));
  Ok(())
}

// Equivalent to BoostingQuery.
#[test]
fn test_combining_multiple_query_scores() -> Result<()> {
  let searcher = &*SEARCHER;
  let text_field = TestFunctionScoreQuery::TEXT_FIELD;
  let q = TermQuery::new(Term::from_text(text_field, "text"));
  let plain = searcher.search(q.clone(), 1)?;

  let fq = FunctionScoreQuery::boost_by_query(
    q.into(),
    TermQuery::new(Term::from_text(text_field, "rechecking")).into(),
    100.0,
  );

  let mut random = random();
  let wrap = rarely(&mut random);
  QueryUtils::check_from_searcher_with_wrap(&mut random, fq.clone(), searcher, wrap)?;

  let expected_docs = [6, 1, 0, 2, 8];
  let docs = searcher.search(fq.clone(), 20)?;
  assert_eq!(plain.total_hits().value(), docs.total_hits().value());
  for (i, expected) in expected_docs.into_iter().enumerate() {
    assert_eq!(expected, docs.score_docs()[i].doc);
  }

  let explanation = searcher.explain(fq, 6)?.to_string();
  assert!(explanation.contains("rechecking"));
  assert!(explanation.contains("text"));
  Ok(())
}

// Check boosts with a non-distributive score source.
#[test]
fn test_boosts_are_applied_last() -> Result<()> {
  use super::test_value_sources::ScoreValueSource;
  use crate::core::index::index_reader::Identity;
  use crate::core::search::boost_query::BoostQuery;
  use crate::queries::function::value_source::ValueSource;

  // Evaluate the same function as the Java expression without a scripting engine.
  let source = ScoreValueSource::LogPlusFour(Identity::new());
  let term = TermQuery::new(Term::from_text(TestFunctionScoreQuery::TEXT_FIELD, "text"));
  let raw = SEARCHER.search(term.clone(), 5)?;
  let query = FunctionScoreQuery::new(term.into(), source.as_double_values_source().into());
  let plain = SEARCHER.search(query.clone(), 5)?;
  let boosted = SEARCHER.search(BoostQuery::new(Query::from(query), 2.0)?, 5)?;
  assert_eq!(plain.total_hits().value(), boosted.total_hits().value());
  for i in 0..5 {
    let before = &raw.score_docs()[i];
    let score = &plain.score_docs()[i];
    let after = &boosted.score_docs()[i];
    assert_eq!(before.doc, score.doc);
    assert!(((before.score as f64 + 4.0).ln() - score.score as f64).abs() <= 0.0001);
    assert_eq!(score.doc, after.doc);
    assert!((score.score - after.score / 2.0).abs() <= 0.0001);
  }
  Ok(())
}

#[test]
fn test_truncate_negative_scores() -> Result<()> {
  let mut random = random();
  let directory = new_directory_shared(&mut random)?;
  let writer = IndexWriter::new(directory, new_index_writer_config(&mut random)?)?;
  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("foo", -2));
  writer.add_document(doc)?;
  let reader = directory_reader::open_from_writer(&writer)?;
  writer.close()?;
  let searcher = new_searcher(&mut random, reader)?;
  let q = FunctionScoreQuery::new(
    MatchAllDocsQuery::new().into(),
    from_long_field("foo").into(),
  );
  QueryUtils::check_from_searcher(&mut random, q.clone(), &searcher)?;
  let explanation = searcher.explain(q, 0)?;
  assert_eq!(Some(0.0), explanation.get_value().to_f64());
  assert!(
    explanation.get_details()[0]
      .get_description()
      .contains("truncated score"),
    "{explanation}"
  );
  Ok(())
}

#[test]
fn test_nan() -> Result<()> {
  let mut random = random();
  let directory = new_directory_shared(&mut random)?;
  let writer = IndexWriter::new(directory, new_index_writer_config(&mut random)?)?;
  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("foo", f64::NAN.to_bits() as i64));
  writer.add_document(doc)?;
  let reader = directory_reader::open_from_writer(&writer)?;
  writer.close()?;
  let searcher = new_searcher(&mut random, reader)?;
  let q = FunctionScoreQuery::new(
    MatchAllDocsQuery::new().into(),
    from_double_field("foo").into(),
  );
  QueryUtils::check_from_searcher(&mut random, q.clone(), &searcher)?;
  let explanation = searcher.explain(q, 0)?;
  assert_eq!(Some(0.0), explanation.get_value().to_f64());
  assert!(
    explanation.get_details()[0]
      .get_description()
      .contains("NaN is an illegal score"),
    "{explanation}"
  );
  Ok(())
}

// Check access to a FunctionScoreQuery's score source.
#[test]
fn test_access_to_value_source() {
  let text_field = TestFunctionScoreQuery::TEXT_FIELD;
  let q1 = FunctionScoreQuery::new(
    TermQuery::new(Term::from_text(text_field, "a")).into(),
    constant(31.0).into(),
  );
  let q2: Query =
    FunctionScoreQuery::new(q1.get_wrapped_query().clone(), q1.get_source().clone()).into();
  QueryUtils::check_from_query(&q2);
  QueryUtils::check_equal(&q2, &q1.into());

  let q3 = FunctionScoreQuery::new(
    TermQuery::new(Term::from_text(text_field, "first")).into(),
    from_int_field(TestFunctionScoreQuery::INT_FIELD).into(),
  );
  let q4 = FunctionScoreQuery::new(q3.get_wrapped_query().clone(), q3.get_source().clone());
  QueryUtils::check_equal(&q3, &q4);

  // The final score-source equality assertion requires the Expressions module.
}

#[test]
fn test_score_mode() -> Result<()> {
  let searcher = &*SEARCHER;
  // The value source does not need scores.
  assert_inner_score_mode(
    searcher,
    ScoreMode::CompleteNoScores,
    ScoreMode::Complete,
    from_double_field("foo").into(),
  )?;
  assert_inner_score_mode(
    searcher,
    ScoreMode::CompleteNoScores,
    ScoreMode::CompleteNoScores,
    from_double_field("foo").into(),
  )?;
  assert_inner_score_mode(
    searcher,
    ScoreMode::CompleteNoScores,
    ScoreMode::TopScores,
    from_double_field("foo").into(),
  )?;

  // The value source needs scores.
  assert_inner_score_mode(searcher, ScoreMode::Complete, ScoreMode::Complete, SCORES)?;
  assert_inner_score_mode(
    searcher,
    ScoreMode::CompleteNoScores,
    ScoreMode::CompleteNoScores,
    SCORES,
  )?;
  assert_inner_score_mode(searcher, ScoreMode::Complete, ScoreMode::TopScores, SCORES)
}

fn assert_inner_score_mode(
  searcher: &DefaultIndexSearchCR,
  expected_score_mode: ScoreMode,
  input_score_mode: ScoreMode,
  source: DoubleValuesSourceEnum,
) -> Result<()> {
  let inner = AssertNeedsScores::new(
    TermQuery::new(Term::from_text(TestFunctionScoreQuery::TEXT_FIELD, "a")),
    expected_score_mode,
  );
  let q = FunctionScoreQuery::new(inner.into(), source);
  q.create_weight(searcher, &input_score_mode, 1.0)?;
  Ok(())
}

/// The FunctionScoreQuery scorer's score method is called twice for the same document.
#[test]
fn test_score_called_twice() -> Result<()> {
  let mut random = random();
  let directory = new_directory_shared(&mut random)?;
  let writer = IndexWriter::new(directory.clone(), new_index_writer_config(&mut random)?)?;
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "ExampleText",
    "periodic function",
    Store::No,
  )?);
  doc.add(TextField::from_string(
    "ExampleText",
    "plot of the original function",
    Store::No,
  )?);
  writer.add_document(doc)?;
  writer.commit()?;
  writer.close()?;

  let searcher = new_searcher_with_reader(directory_reader::open(directory)?)?;
  let q = TermQuery::new(Term::from_text("ExampleText", "function"));
  let q = FunctionScoreQuery::boost_by_query(
    q.into(),
    PhraseQuery::from_terms(1, "ExampleText", ["function", "plot"])?.into(),
    2.0,
  );
  let q = FunctionScoreQuery::boost_by_value(q.into(), SCORES);

  assert_eq!(1, searcher.search(q, 10)?.total_hits().value());
  Ok(())
}

// Weight::count is delegated to the inner weight.
#[test]
fn test_query_matches_count() -> Result<()> {
  let searcher = &*SEARCHER;
  let query = TermQuery::new(Term::from_text(TestFunctionScoreQuery::TEXT_FIELD, "first"));
  let fq = FunctionScoreQuery::boost_by_value(query.into(), from_int_field("iii").into());

  let search_count = searcher.count(fq.clone())?;
  let weight = searcher.create_weight(fq, ScoreMode::Complete, 1.0)?;
  let mut weight_count = 0;
  for context in searcher.get_leaf_contexts()? {
    weight_count += weight.count(context, searcher)?;
  }
  assert_eq!(search_count, weight_count);
  Ok(())
}
