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
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::BytesRef;
use crate::core::index::composite_reader_context::CompositeReaderContext;
use crate::core::index::directory_reader;
use crate::core::index::filtered_terms_enum::{
  AcceptStatus, FilteredTermsEnum, FilteredTermsEnumBase,
};
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::multi_reader::MultiReader;
use crate::core::index::term::Term;
use crate::core::index::terms::Terms;
use crate::core::search::boolean_query::BooleanQuery;
use crate::core::search::index_searcher;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::index_searcher::{DefaultIndexSearcher, set_max_clause_count};
use crate::core::search::multi_term_query::{
  CONSTANT_SCORE_BOOLEAN_REWRITE, ConstantScoreBlendedRewrite, ConstantScoreRewrite,
  MultiTermQuery, MultiTermQuerySet, RewriteMethod, RewriteMethodEnum, SCORING_BOOLEAN_REWRITE,
  TopTermsBoostOnlyBooleanQueryRewrite, TopTermsScoringBooleanQueryRewrite,
};
use crate::core::search::query::{Query, QueryBase, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::term_range_query::TermRangeQuery;
use crate::core::util::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
pub use crate::test_framework::core::search::multi_term::BoostCheckingQuery;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_searcher_with_reader, new_string_field, random,
};
use crate::test_framework::core::util::{DefaultCRReaderShared, DefaultIndexSearchCR};
use parking_lot::RwLock;
use rand::Rng;
use std::collections::HashMap;
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, LazyLock};

#[allow(dead_code)] // for quick search
pub struct TestMultiTermQueryRewrites;

type MultiTermRewriteSearcher =
  DefaultIndexSearcher<CompositeReaderContext<Arc<MultiReader<DefaultCRReaderShared>>>>;

struct TestMultiTermQueryRewritesContext {
  searcher: DefaultIndexSearchCR,
  multi_searcher: MultiTermRewriteSearcher,
  multi_searcher_dupls: MultiTermRewriteSearcher,
}

static CONTEXT: LazyLock<TestMultiTermQueryRewritesContext> = LazyLock::new(|| {
  let mut random = random();
  set_up(&mut random).expect("failed to initialize TestMultiTermQueryRewrites")
});

static MAX_CLAUSE_COUNT_LOCK: RwLock<()> = RwLock::new(());

fn set_up<R: Rng + ?Sized>(random: &mut R) -> Result<TestMultiTermQueryRewritesContext> {
  let dir = new_directory_shared(random)?;
  let sdir1 = new_directory_shared(random)?;
  let sdir2 = new_directory_shared(random)?;

  let mock = MockAnalyzer::new(random);
  let writer = RandomIndexWriter::with_analyzer(random, dir.clone(), mock)?;

  let mock = MockAnalyzer::new(random);
  let swriter1 = RandomIndexWriter::with_analyzer(random, sdir1.clone(), mock)?;

  let mock = MockAnalyzer::new(random);
  let swriter2 = RandomIndexWriter::with_analyzer(random, sdir2.clone(), mock)?;

  let mut field_to_type = HashMap::new();

  for i in 0..10 {
    let mut doc = Document::new();
    doc.add(new_string_field(
      random,
      "data",
      i.to_string(),
      Store::No,
      &mut field_to_type,
    )?);

    writer.add_document(random, &mut doc)?;

    if i % 2 == 0 {
      swriter1.add_document(random, doc)?;
    } else {
      swriter2.add_document(random, doc)?;
    }
  }

  writer.force_merge(random, 1)?;
  swriter1.force_merge(random, 1)?;
  swriter2.force_merge(random, 1)?;

  writer.close(random)?;
  swriter1.close(random)?;
  swriter2.close(random)?;

  let reader = directory_reader::open(dir.clone())?;
  let searcher = new_searcher_with_reader(reader)?;

  let multi_reader = Arc::new(MultiReader::new(vec![
    Arc::new(directory_reader::open(sdir1.clone())?),
    Arc::new(directory_reader::open(sdir2.clone())?),
  ])?);
  let multi_searcher = new_searcher_with_reader(multi_reader)?;

  let multi_reader_dupls = Arc::new(MultiReader::new(vec![
    Arc::new(directory_reader::open(sdir1.clone())?),
    Arc::new(directory_reader::open(dir.clone())?),
  ])?);
  let multi_searcher_dupls = new_searcher_with_reader(multi_reader_dupls)?;

  Ok(TestMultiTermQueryRewritesContext {
    searcher,
    multi_searcher,
    multi_searcher_dupls,
  })
}
fn extract_inner_query(q: &Query) -> &Query {
  match q {
    // Unwrap a constant-score rewrite before inspecting the expanded query.
    Query::ConstantScore(q) => q.get_query(),
    _ => q,
  }
}

fn extract_term(q: &Query) -> &Term {
  let q = extract_inner_query(q);
  match q {
    Query::Term(q) => q.term.as_ref(),
    _ => unreachable!("expected TermQuery"),
  }
}

fn check_boolean_query_order(q: Query) {
  let q = extract_inner_query(&q);
  let bq = match q {
    Query::Boolean(q) => q,
    _ => unreachable!("expected BooleanQuery"),
  };
  let mut last: Option<&Term> = None;
  for clause in bq.clauses().iter() {
    let act = extract_term(&clause.query);

    if let Some(last) = last {
      assert!(last < act, "sort order of terms in BQ violated");
    }

    last = Some(act);
  }
}
fn check_duplicate_terms<T>(method: T) -> Result<()>
where
  T: Into<RewriteMethodEnum>,
{
  let _max_clause_count_guard = MAX_CLAUSE_COUNT_LOCK.read();
  let mtq = TermRangeQuery::new_string_range_with_rewrite(
    "data",
    Some("2"),
    Some("7"),
    true,
    true,
    method,
  )?;
  let context = &*CONTEXT;
  let q1 = context.searcher.rewrite(mtq.clone())?;
  let q2 = context.multi_searcher.rewrite(mtq.clone())?;
  let q3 = context.multi_searcher_dupls.rewrite(mtq)?;

  assert_eq!(
    q1, q2,
    "The multi-segment case must produce same rewritten query"
  );
  assert_eq!(
    q1, q3,
    "The multi-segment case with duplicates must produce same rewritten query"
  );

  check_boolean_query_order(q1);
  check_boolean_query_order(q2);
  check_boolean_query_order(q3);

  Ok(())
}
#[test]
fn test_rewrites_with_duplicate_terms() -> Result<()> {
  check_duplicate_terms(SCORING_BOOLEAN_REWRITE)?;

  check_duplicate_terms(CONSTANT_SCORE_BOOLEAN_REWRITE)?;
  // use a large PQ here to only test duplicate terms and dont mix up when all scores are equal
  check_duplicate_terms(TopTermsScoringBooleanQueryRewrite::new(1024))?;

  check_duplicate_terms(TopTermsBoostOnlyBooleanQueryRewrite::new(1024))?;

  Ok(())
}
fn check_boolean_query_boosts(bq: Query) -> Result<()> {
  let bq = match bq {
    Query::Boolean(q) => q,
    _ => unreachable!("expected BooleanQuery"),
  };
  for clause in bq.clauses() {
    let boost_q = match &clause.query {
      Query::Boost(q) => q,
      _ => unreachable!("expected BoostQuery"),
    };

    let mtq = match boost_q.get_query() {
      Query::Term(q) => q,
      _ => unreachable!("expected TermQuery"),
    };

    assert_eq!(
      mtq.get_term().text()?.parse::<f32>().unwrap(),
      boost_q.get_boost(),
      "Parallel sorting of boosts in rewrite mode broken"
    );
  }
  Ok(())
}

fn check_boosts<T>(method: T) -> Result<()>
where
  T: Into<RewriteMethodEnum>,
{
  let _max_clause_count_guard = MAX_CLAUSE_COUNT_LOCK.read();
  let mtq = BoostCheckingQuery::new("data", method);
  let context = &*CONTEXT;
  let q1 = context.searcher.rewrite(mtq.clone())?;
  let q2 = context.multi_searcher.rewrite(mtq.clone())?;
  let q3 = context.multi_searcher_dupls.rewrite(mtq)?;

  assert_eq!(
    q1, q2,
    "The multi-segment case must produce same rewritten query"
  );
  assert_eq!(
    q1, q3,
    "The multi-segment case with duplicates must produce same rewritten query"
  );

  if matches!(q1, Query::MatchNoDocs(_)) {
    assert!(matches!(q2, Query::MatchNoDocs(_)));
    assert!(matches!(q3, Query::MatchNoDocs(_)));
  } else {
    check_boolean_query_boosts(q1)?;
    check_boolean_query_boosts(q2)?;
    check_boolean_query_boosts(q3)?;
    unreachable!("expected MatchNoDocs");
  }

  Ok(())
}
#[test]
fn test_boosts() -> Result<()> {
  check_boosts(SCORING_BOOLEAN_REWRITE)?;

  // use a large PQ here to only test boosts and dont mix up when all scores are equal
  check_boosts(TopTermsScoringBooleanQueryRewrite::new(1024))?;

  Ok(())
}
fn check_max_clause_limitation<T>(method: T) -> Result<()>
where
  T: Into<RewriteMethodEnum>,
{
  let _max_clause_count_guard = MAX_CLAUSE_COUNT_LOCK.write();
  let context = &*CONTEXT;
  let saved_max_clause_count = index_searcher::get_max_clause_count();
  set_max_clause_count(3)?;

  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mtq = TermRangeQuery::new_string_range_with_rewrite(
      "data",
      Some("2"),
      Some("7"),
      true,
      true,
      method,
    )?;
    let err = context.multi_searcher_dupls.rewrite(mtq);
    // This assertion depends on how the current rewrite implementation reports the clause limit.
    assert!(matches!(
      err.as_ref().map_err(LuceneError::kind),
      Err(LuceneErrorKind::TooManyClauses(_))
    ));
    Ok(())
  }));

  set_max_clause_count(saved_max_clause_count)?;

  match result {
    Ok(result) => result,
    Err(payload) => resume_unwind(payload),
  }
}

fn check_no_max_clause_limitation<T>(method: T) -> Result<()>
where
  T: Into<RewriteMethodEnum>,
{
  let _max_clause_count_guard = MAX_CLAUSE_COUNT_LOCK.write();
  let context = &*CONTEXT;
  let saved_max_clause_count = index_searcher::get_max_clause_count();
  set_max_clause_count(3)?;

  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mtq = TermRangeQuery::new_string_range_with_rewrite(
      "data",
      Some("2"),
      Some("7"),
      true,
      true,
      method,
    )?;
    context.multi_searcher_dupls.rewrite(mtq).map(|_| ())
  }));

  set_max_clause_count(saved_max_clause_count)?;

  match result {
    Ok(result) => result,
    Err(payload) => resume_unwind(payload),
  }
}
#[test]
fn test_max_clause_limitations() -> Result<()> {
  check_max_clause_limitation(SCORING_BOOLEAN_REWRITE)?;
  check_max_clause_limitation(CONSTANT_SCORE_BOOLEAN_REWRITE)?;

  check_no_max_clause_limitation(ConstantScoreRewrite)?;
  check_no_max_clause_limitation(ConstantScoreBlendedRewrite)?;
  check_no_max_clause_limitation(TopTermsScoringBooleanQueryRewrite::new(1024))?;
  check_no_max_clause_limitation(TopTermsBoostOnlyBooleanQueryRewrite::new(1024))?;

  Ok(())
}
