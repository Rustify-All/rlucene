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
use crate::core::index::directory_reader;
use crate::core::search::double_values_source::from_float_field;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::top_docs::TopDocsLike;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::Weight;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_match_query::{DEFAULT_MATCH_COST, FunctionMatchQuery};
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::util::DefaultIndexSearchCR;
use crate::test_framework::core::util::lucene_test_case::{
  new_searcher_with_reader, random, rarely,
};
use std::sync::Arc;

struct TestFunctionMatchQuery;

impl FunctionTestSetup for TestFunctionMatchQuery {}

impl TestFunctionMatchQuery {
  fn before_class() -> Result<DefaultIndexSearchCR> {
    let directory = Self::create_index(&mut random(), true)?;
    new_searcher_with_reader(directory_reader::open(directory)?)
  }
}

#[test]
fn test_range_matching() -> Result<()> {
  let searcher = TestFunctionMatchQuery::before_class()?;
  let source = from_float_field(TestFunctionMatchQuery::FLOAT_FIELD);
  let fmq = FunctionMatchQuery::new(source.into(), Arc::new(|d| (2.0..4.0).contains(&d)));
  let docs = searcher.search(fmq.clone(), 10)?;

  assert_eq!(2, docs.total_hits().value());
  assert_eq!(9, docs.score_docs()[0].doc);
  assert_eq!(13, docs.score_docs()[1].doc);

  let mut random = random();
  let wrap = rarely(&mut random);
  QueryUtils::check_from_searcher_with_wrap(&mut random, fmq, &searcher, wrap)
}

#[test]
fn test_two_phase_iterator_match_cost() -> Result<()> {
  let searcher = TestFunctionMatchQuery::before_class()?;
  let source = from_float_field(TestFunctionMatchQuery::FLOAT_FIELD);
  let predicate = Arc::new(|_| true);

  // Should use the default match cost.
  let fmq = FunctionMatchQuery::new(source.clone().into(), predicate.clone());
  assert!((DEFAULT_MATCH_COST - get_match_cost(fmq.into(), &searcher)?).abs() <= 0.1);

  // Should use the client-defined match cost.
  let fmq = FunctionMatchQuery::with_match_cost(source.into(), predicate, 200.0);
  assert!((200.0 - get_match_cost(fmq.into(), &searcher)?).abs() <= 0.1);
  Ok(())
}

fn get_match_cost(fmq: Query, searcher: &DefaultIndexSearchCR) -> Result<f32> {
  let ctx = &searcher.get_leaf_contexts()?[0];
  let weight = fmq.create_weight(searcher, &ScoreMode::TopDocs, 1.0)?;
  let scorer = weight.scorer(ctx, searcher)?.unwrap();
  Ok(scorer.match_cost())
}
