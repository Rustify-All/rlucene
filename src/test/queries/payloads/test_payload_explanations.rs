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
use crate::core::util::error::lucene_error::Result;
use crate::queries::payloads::average_payload_function::AveragePayloadFunction;
use crate::queries::payloads::max_payload_function::MaxPayloadFunction;
use crate::queries::payloads::min_payload_function::MinPayloadFunction;
use crate::queries::payloads::payload_decoder::PayloadDecoder;
use crate::queries::payloads::payload_function::PayloadFunctionEnum;
use crate::queries::payloads::payload_score_query::PayloadScoreQuery;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_or_query::SpanOrQuery;
use crate::queries::span::span_query::SpanQueryEnum;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::test_framework::core::search::base_explanation_test_case::{
  BaseExplanationTestCase, BaseExplanationTestContext, FIELD, before_class_test_explanations,
};
use crate::test_framework::core::util::lucene_test_case::random;
use rand::{Rng, RngExt};
use std::sync::LazyLock;

/// Explanation tests for payload queries.
struct TestPayloadExplanations;

impl BaseExplanationTestCase for TestPayloadExplanations {}

static CONTEXT: LazyLock<BaseExplanationTestContext> = LazyLock::new(|| {
  before_class_test_explanations(&mut random())
    .expect("failed to initialize TestPayloadExplanations")
});

static FUNCTIONS: LazyLock<[PayloadFunctionEnum; 3]> = LazyLock::new(|| {
  [
    AveragePayloadFunction.into(),
    MinPayloadFunction.into(),
    MaxPayloadFunction.into(),
  ]
});

/// Constructs a payload score query for a term.
fn pt<R: Rng + ?Sized>(
  random: &mut R,
  term: &str,
  function: PayloadFunctionEnum,
) -> PayloadScoreQuery {
  PayloadScoreQuery::with_span_score(
    SpanTermQuery::new(Term::from_text(FIELD, term)).into(),
    function,
    PayloadDecoder::FLOAT_DECODER,
    random.random_bool(0.5),
  )
}

// Simple payload scoring tests over individual span terms.

#[test]
fn test_pt1() -> Result<()> {
  let mut random = random();
  let test = TestPayloadExplanations;
  for function in FUNCTIONS.iter().cloned() {
    let query = pt(&mut random, "w1", function);
    test.q_test(&mut random, &CONTEXT.searcher, query, &[0, 1, 2, 3])?;
  }
  Ok(())
}

#[test]
fn test_pt4() -> Result<()> {
  let mut random = random();
  let test = TestPayloadExplanations;
  for function in FUNCTIONS.iter().cloned() {
    let query = pt(&mut random, "xx", function);
    test.q_test(&mut random, &CONTEXT.searcher, query, &[2, 3])?;
  }
  Ok(())
}

/*
The base explanation fixture indexes the following field values:
  "w1 w2 w3 w4 w5"
  "w1 w3 w2 w3 zz"
  "w1 xx w2 yy w3"
  "w1 w3 xx w2 yy w3 zz"
*/

fn test_all_functions(query: SpanQueryEnum, expected: &[i32]) -> Result<()> {
  let mut random = random();
  let test = TestPayloadExplanations;
  for function in FUNCTIONS.iter().cloned() {
    let query = PayloadScoreQuery::with_span_score(
      query.clone(),
      function,
      PayloadDecoder::FLOAT_DECODER,
      random.random_bool(0.5),
    );
    test.q_test(&mut random, &CONTEXT.searcher, query, expected)?;
  }
  Ok(())
}

#[test]
fn test_simple_term() -> Result<()> {
  let query = SpanTermQuery::new(Term::from_text(FIELD, "w2"));
  test_all_functions(query.into(), &[0, 1, 2, 3])
}

#[test]
fn test_or_term() -> Result<()> {
  let query = SpanOrQuery::new([
    SpanTermQuery::new(Term::from_text(FIELD, "xx")).into(),
    SpanTermQuery::new(Term::from_text(FIELD, "yy")).into(),
  ])?;
  test_all_functions(query.into(), &[2, 3])
}

#[test]
fn test_ordered_near_query() -> Result<()> {
  let query = SpanNearQuery::new(
    [
      SpanTermQuery::new(Term::from_text(FIELD, "w3")).into(),
      SpanTermQuery::new(Term::from_text(FIELD, "w2")).into(),
    ],
    1,
    true,
  )?;
  test_all_functions(query.into(), &[1, 3])
}

#[test]
fn test_unordered_near_query() -> Result<()> {
  let query = SpanNearQuery::new(
    [
      SpanTermQuery::new(Term::from_text(FIELD, "w2")).into(),
      SpanTermQuery::new(Term::from_text(FIELD, "w3")).into(),
    ],
    1,
    false,
  )?;
  test_all_functions(query.into(), &[0, 1, 2, 3])
}
