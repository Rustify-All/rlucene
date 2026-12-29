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
use super::function_test_setup::{FunctionTestSetup, N_DOCS};
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::search::top_docs::TopDocsLike;
use crate::core::store::directory::DirEnum;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_range_query::FunctionRangeQuery;
use crate::queries::function::value_source::ValueSourceEnum;
use crate::test_framework::core::util::lucene_test_case::{new_searcher, random};
use std::sync::Arc;

use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::index::two_phase_commit::TwoPhaseCommit;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::score_doc::ScoreDoc;
use crate::core::util::close::CloseableRef;
use crate::test_framework::core::util::DefaultIndexSearchCR;
use crate::test_framework::core::util::lucene_test_case::new_searcher_with_reader;

struct TestFunctionRangeQuery {
  dir: Arc<DirEnum>,
  index_searcher: DefaultIndexSearchCR,
}
impl FunctionTestSetup for TestFunctionRangeQuery {}
impl TestFunctionRangeQuery {
  fn before_class() -> Result<Arc<DirEnum>> {
    // Allow multiple segments.
    Self::create_index(&mut random(), true)
  }
  fn before() -> Result<Self> {
    // Each test owns its directory so concurrent deletes cannot share a writer lock.
    let dir = Self::before_class()?;
    let index_reader = directory_reader::open(dir.clone())?;
    let index_searcher = new_searcher(&mut random(), index_reader)?;
    Ok(Self {
      dir,
      index_searcher,
    })
  }
  fn after(self) -> Result<()> {
    self.index_searcher.get_index_reader().close()?;
    self.dir.close()
  }
}

#[test]
fn test_range_int() -> Result<()> {
  let test = TestFunctionRangeQuery::before()?;
  test.do_test_range(TestFunctionRangeQuery::int_value_source().into())?;
  test.after()
}

#[test]
fn test_range_int_multi_valued() -> Result<()> {
  let test = TestFunctionRangeQuery::before()?;
  test.do_test_range(TestFunctionRangeQuery::int_mv_max_value_source().into())?;
  test.do_test_range(TestFunctionRangeQuery::int_mv_min_value_source().into())?;
  test.after()
}

#[test]
fn test_range_float() -> Result<()> {
  let test = TestFunctionRangeQuery::before()?;
  test.do_test_range(TestFunctionRangeQuery::float_value_source().into())?;
  test.after()
}

#[test]
fn test_range_float_multi_valued() -> Result<()> {
  let test = TestFunctionRangeQuery::before()?;
  test.do_test_range(TestFunctionRangeQuery::float_mv_max_value_source().into())?;
  test.do_test_range(TestFunctionRangeQuery::float_mv_min_value_source().into())?;
  test.after()
}

impl TestFunctionRangeQuery {
  fn do_test_range(&self, value_source: ValueSourceEnum) -> Result<()> {
    let range_query = FunctionRangeQuery::new(value_source.clone(), Some(2), Some(4), true, false);
    let hits = self.index_searcher.search(range_query, N_DOCS)?;
    expect_scores(hits.score_docs(), &[3, 2]);
    let range_query = FunctionRangeQuery::new(value_source, Some(2), Some(4), false, true);
    let hits = self.index_searcher.search(range_query, N_DOCS)?;
    expect_scores(hits.score_docs(), &[4, 3]);
    Ok(())
  }
}

#[test]
fn test_deleted() -> Result<()> {
  let test = TestFunctionRangeQuery::before()?;
  test.do_test_deleted(TestFunctionRangeQuery::int_value_source().into())?;
  test.after()
}

#[test]
fn test_deleted_multi_valued() -> Result<()> {
  let test = TestFunctionRangeQuery::before()?;
  test.do_test_deleted(TestFunctionRangeQuery::int_mv_max_value_source().into())?;
  test.do_test_deleted(TestFunctionRangeQuery::int_mv_min_value_source().into())?;
  test.after()
}

impl TestFunctionRangeQuery {
  fn do_test_deleted(&self, value_source: ValueSourceEnum) -> Result<()> {
    // Delete document #3 without committing, then search with a near-real-time reader.
    let writer = IndexWriter::new(self.dir.clone(), IndexWriterConfig::new()?)?;
    // Use an inclusive range containing only the value 3.
    writer.delete_documents_with_queries([FunctionRangeQuery::new(
      value_source.clone(),
      Some(3),
      Some(3),
      true,
      true,
    )
    .into()])?;
    assert!(writer.has_deletions()?);
    let index_reader2 = directory_reader::open_from_writer(&writer)?;
    let index_searcher2 = new_searcher_with_reader(index_reader2)?;
    let top_docs = index_searcher2.search(
      FunctionRangeQuery::new(value_source, Some(3), Some(4), true, true),
      N_DOCS,
    )?;
    expect_scores(top_docs.score_docs(), &[4]); // #3 was deleted.
    index_searcher2.get_index_reader().close()?;
    writer.rollback()?;
    writer.close()
  }
}

#[test]
fn test_explain() -> Result<()> {
  let test = TestFunctionRangeQuery::before()?;
  let range_query = FunctionRangeQuery::new(
    TestFunctionRangeQuery::int_value_source(),
    Some(2),
    Some(2),
    true,
    true,
  );
  let hits = test.index_searcher.search(range_query.clone(), N_DOCS)?;
  let explain = test
    .index_searcher
    .explain(range_query, hits.score_docs()[0].doc)?;
  // Just validate that the explanation looks reasonable.
  let field = TestFunctionRangeQuery::INT_FIELD;
  assert_eq!(
    format!("2.0 = frange(int({field})):[2 TO 2]\n  2.0 = int({field})=2\n"),
    explain.to_string()
  );
  test.after()
}

#[test]
fn test_explain_multi_valued() -> Result<()> {
  let test = TestFunctionRangeQuery::before()?;
  let range_query = FunctionRangeQuery::new(
    TestFunctionRangeQuery::int_mv_min_value_source(),
    Some(2),
    Some(2),
    true,
    true,
  );
  let hits = test.index_searcher.search(range_query.clone(), N_DOCS)?;
  let explain = test
    .index_searcher
    .explain(range_query, hits.score_docs()[0].doc)?;
  // Just validate that the explanation looks reasonable.
  let field = TestFunctionRangeQuery::INT_FIELD_MV_MIN;
  assert_eq!(
    format!("2.0 = frange(int({field},MIN)):[2 TO 2]\n  2.0 = int({field},MIN)=2\n"),
    explain.to_string()
  );
  test.after()
}

#[test]
fn test_two_range_queries() -> Result<()> {
  let test = TestFunctionRangeQuery::before()?;
  let rq1 = FunctionRangeQuery::new(
    TestFunctionRangeQuery::int_value_source(),
    Some(2),
    Some(4),
    true,
    true,
  );
  let rq2 = FunctionRangeQuery::new(
    TestFunctionRangeQuery::int_value_source(),
    Some(8),
    Some(10),
    true,
    true,
  );
  let mut builder = Builder::new();
  builder.add(rq1, Occur::Should)?;
  builder.add(rq2, Occur::Should)?;
  let bq = builder.build();
  let hits = test.index_searcher.search(bq, N_DOCS)?;
  expect_scores(hits.score_docs(), &[10, 9, 8, 4, 3, 2]);
  test.after()
}

fn expect_scores(score_docs: &[ScoreDoc], doc_scores: &[i32]) {
  assert_eq!(doc_scores.len(), score_docs.len());
  for (doc, &score) in score_docs.iter().zip(doc_scores) {
    assert_eq!(score as f32, doc.score);
  }
}
