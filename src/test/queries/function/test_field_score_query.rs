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
use super::function_test_setup::log;
use super::function_test_setup::{FunctionTestSetup, N_DOCS};
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::stored_fields::StoredFields;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::top_docs::TopDocsLike;
use crate::core::store::directory::DirEnum;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_query::FunctionQuery;
use crate::queries::function::function_range_query::FunctionRangeQuery;
use crate::queries::function::value_source::ValueSourceEnum;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::util::lucene_test_case::{new_searcher, random};
use rand::RngExt;
use std::sync::Arc;

/// Tests FieldScoreQuery searches.
///
/// The index contains documents with an `i32` field and an `f32` field.
/// Their values are used for scoring.
///
/// The rank tests verify that documents are returned in the expected score order.
/// The exact score tests use TopDocs to verify the scores.
#[allow(dead_code)] // for quick search
struct TestFieldScoreQuery;

impl FunctionTestSetup for TestFieldScoreQuery {}
impl TestFieldScoreQuery {
  fn before_class() -> Result<Arc<DirEnum>> {
    Self::create_index(&mut random(), true)
  }
}

/// Tests the order of documents scored using `IntFieldSource`.
#[test]
fn test_rank_int() -> Result<()> {
  let dir = TestFieldScoreQuery::before_class()?;
  do_test_rank(&dir, TestFieldScoreQuery::int_value_source().into())?;
  dir.close()
}

#[test]
fn test_rank_int_multi_valued() -> Result<()> {
  let dir = TestFieldScoreQuery::before_class()?;
  do_test_rank(&dir, TestFieldScoreQuery::int_mv_max_value_source().into())?;
  do_test_rank(&dir, TestFieldScoreQuery::int_mv_min_value_source().into())?;
  dir.close()
}

/// Tests the order of documents scored using `FloatFieldSource`.
#[test]
fn test_rank_float() -> Result<()> {
  // Use the same values as the integer test, stored as floats.
  let dir = TestFieldScoreQuery::before_class()?;
  do_test_rank(&dir, TestFieldScoreQuery::float_value_source().into())?;
  dir.close()
}

#[test]
fn test_rank_float_multi_valued() -> Result<()> {
  // Both selectors should reproduce the integer ranks using float values.
  let dir = TestFieldScoreQuery::before_class()?;
  do_test_rank(
    &dir,
    TestFieldScoreQuery::float_mv_max_value_source().into(),
  )?;
  do_test_rank(
    &dir,
    TestFieldScoreQuery::float_mv_min_value_source().into(),
  )?;
  dir.close()
}

// Test that FieldScoreQuery returns documents in the expected order.
fn do_test_rank(dir: &Arc<DirEnum>, value_source: ValueSourceEnum) -> Result<()> {
  let function_query = get_function_query(value_source);
  let r = directory_reader::open(dir.clone())?;
  let s = new_searcher(&mut random(), r)?;
  log(format_args!("test: {}", function_query.to_string("")?));
  QueryUtils::check_from_searcher(&mut random(), function_query.clone(), &s)?;
  let hits = s.search(function_query.clone(), 1000)?;
  let h = hits.score_docs();
  assert_eq!(N_DOCS, h.len(), "All docs should be matched!");
  let mut prev_id = format!("ID{}", N_DOCS + 1); // Greater than every ID in this test.
  for (i, hit) in h.iter().enumerate() {
    let res_id = s
      .stored_fields()?
      .document(hit.doc)?
      .get(TestFieldScoreQuery::ID_FIELD)?
      .unwrap()
      .to_string();
    log(format_args!("{i}.   score={}  -  {res_id}", hit.score));
    log(s.explain(function_query.clone(), hit.doc)?);
    assert!(
      res_id < prev_id,
      "res id {res_id} should be < prev res id {prev_id}"
    );
    prev_id = res_id;
  }
  s.get_index_reader().close()
}

/// Tests the scores of documents scored using `IntFieldSource`.
#[test]
fn test_exact_score_int() -> Result<()> {
  let dir = TestFieldScoreQuery::before_class()?;
  do_test_exact_score(&dir, TestFieldScoreQuery::int_value_source().into())?;
  dir.close()
}

#[test]
fn test_exact_score_int_multi_valued() -> Result<()> {
  let dir = TestFieldScoreQuery::before_class()?;
  do_test_exact_score(&dir, TestFieldScoreQuery::int_mv_max_value_source().into())?;
  do_test_exact_score(&dir, TestFieldScoreQuery::int_mv_min_value_source().into())?;
  dir.close()
}

/// Tests the scores of documents scored using `FloatFieldSource`.
#[test]
fn test_exact_score_float() -> Result<()> {
  // Use the same values as the integer test, stored as floats.
  let dir = TestFieldScoreQuery::before_class()?;
  do_test_exact_score(&dir, TestFieldScoreQuery::float_value_source().into())?;
  dir.close()
}

#[test]
fn test_exact_score_float_multi_valued() -> Result<()> {
  // Both selectors should reproduce the integer scores using float values.
  let dir = TestFieldScoreQuery::before_class()?;
  do_test_exact_score(
    &dir,
    TestFieldScoreQuery::float_mv_max_value_source().into(),
  )?;
  do_test_exact_score(
    &dir,
    TestFieldScoreQuery::float_mv_min_value_source().into(),
  )?;
  dir.close()
}

// Test that FieldScoreQuery returns documents with the expected scores.
fn do_test_exact_score(dir: &Arc<DirEnum>, value_source: ValueSourceEnum) -> Result<()> {
  let function_query = get_function_query(value_source);
  let r = directory_reader::open(dir.clone())?;
  let s = new_searcher(&mut random(), r)?;
  let td = s.search(function_query.clone(), 1000)?;
  assert_eq!(N_DOCS, td.total_hits().value, "All docs should be matched!");
  for hit in td.score_docs() {
    let score = hit.score;
    log(s.explain(function_query.clone(), hit.doc)?);
    let doc = s.stored_fields()?.document(hit.doc)?;
    let id = doc.get(TestFieldScoreQuery::ID_FIELD)?.unwrap();
    // For example, ID7 corresponds to a score of 7.0.
    let expected_score = TestFieldScoreQuery::expected_field_score(&id)?;
    assert!(
      (score - expected_score).abs() <= TestFieldScoreQuery::TEST_SCORE_TOLERANCE_DELTA,
      "score of {id} should be {expected_score} != {score}"
    );
  }
  s.get_index_reader().close()
}

fn get_function_query(value_source: ValueSourceEnum) -> Query {
  let mut random = random();
  if random.random() {
    FunctionQuery::new(value_source).into()
  } else {
    let lower = if random.random() { None } else { Some(1) }; // Lowest value.
    let upper = if random.random() {
      None
    } else {
      Some(N_DOCS as i32)
    }; // Highest value.
    // All indexed values fall in this range.
    FunctionRangeQuery::new(value_source, lower, upper, true, true).into()
  }
}
