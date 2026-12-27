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

use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::Result;
use crate::queries::intervals::{IntervalQuery, Intervals, IntervalsSourceEnum};
use crate::test_framework::core::search::matches_test_base::{
  FIELD_WITH_OFFSETS, MatchesTestBase, MatchesTestContext, TermMatch,
};
use crate::test_framework::core::util::lucene_test_case::random;

struct TestComplexMatches {
  context: MatchesTestContext,
}
impl MatchesTestBase for TestComplexMatches {
  fn context(&self) -> &MatchesTestContext {
    &self.context
  }
}
impl TestComplexMatches {
  fn get_documents() -> [&'static str; 2] {
    ["compare computer science", "a b a b a"]
  }
}

#[test]
fn test_wildcards() -> Result<()> {
  let test = TestComplexMatches {
    context: MatchesTestContext::new(&mut random(), &TestComplexMatches::get_documents())?,
  };
  let q: Query = IntervalQuery::new(
    FIELD_WITH_OFFSETS,
    Intervals::ordered([
      IntervalsSourceEnum::from(Intervals::wildcard("comp*")?),
      Intervals::term("science").into(),
    ])?,
  )?
  .into();
  test.check_matches(q, FIELD_WITH_OFFSETS, &[&[0, 1, 2, 8, 24]])?;
  test.context.close()
}

#[test]
fn test_repeated_iterators() -> Result<()> {
  let test = TestComplexMatches {
    context: MatchesTestContext::new(&mut random(), &TestComplexMatches::get_documents())?,
  };
  let q: Query = IntervalQuery::new(
    FIELD_WITH_OFFSETS,
    Intervals::ordered([
      Intervals::term("a"),
      Intervals::term("b"),
      Intervals::term("a"),
      Intervals::term("b"),
      Intervals::term("a"),
    ])?,
  )?
  .into();
  test.check_term_matches(
    q,
    FIELD_WITH_OFFSETS,
    &[
      &[],
      &[&[
        TermMatch::new(0, 0, 1),
        TermMatch::new(1, 2, 3),
        TermMatch::new(2, 4, 5),
        TermMatch::new(3, 6, 7),
        TermMatch::new(4, 8, 9),
      ]],
    ],
  )?;
  test.context.close()
}
