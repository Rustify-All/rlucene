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
use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_or_query::SpanOrQuery;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::test_framework::core::search::matches_test_base::{
  FIELD_WITH_OFFSETS, MatchesTestBase, MatchesTestContext, TermMatch,
};
use crate::test_framework::core::util::lucene_test_case::random;

struct TestSpanMatches {
  context: MatchesTestContext,
}

impl MatchesTestBase for TestSpanMatches {
  fn context(&self) -> &MatchesTestContext {
    &self.context
  }
}

impl TestSpanMatches {
  fn get_documents() -> [&'static str; 6] {
    [
      "w1 w2 w3 w4 w5",
      "w1 w3 w2 w3 zz",
      "w1 xx w2 yy w4",
      "w1 w2 w1 w4 w2 w3",
      "a phrase sentence with many phrase sentence iterations of a phrase sentence",
      "nothing matches this document",
    ]
  }

  fn test_span_query(&self) -> Result<()> {
    let subq = SpanNearQuery::new_ordered_near_query(FIELD_WITH_OFFSETS)
      .add_clause(SpanTermQuery::new(Term::from_text(FIELD_WITH_OFFSETS, "with")).into())?
      .add_clause(SpanTermQuery::new(Term::from_text(FIELD_WITH_OFFSETS, "many")).into())?
      .build()?;
    let q: Query = SpanNearQuery::new_ordered_near_query(FIELD_WITH_OFFSETS)
      .add_clause(SpanTermQuery::new(Term::from_text(FIELD_WITH_OFFSETS, "sentence")).into())?
      .add_clause(
        SpanOrQuery::new([
          subq.into(),
          SpanTermQuery::new(Term::from_text(FIELD_WITH_OFFSETS, "iterations")).into(),
        ])?
        .into(),
      )?
      .build()?
      .into();
    self.check_matches(
      q.clone(),
      FIELD_WITH_OFFSETS,
      &[&[0], &[1], &[2], &[3], &[4, 2, 4, 9, 27, 6, 7, 35, 54]],
    )?;
    self.check_label_count(q.clone(), FIELD_WITH_OFFSETS, &[0, 0, 0, 0, 1])?;
    self.check_term_matches(
      q,
      FIELD_WITH_OFFSETS,
      &[
        &[],
        &[],
        &[],
        &[],
        &[
          &[
            TermMatch::new(2, 9, 17),
            TermMatch::new(3, 18, 22),
            TermMatch::new(4, 23, 27),
          ],
          &[TermMatch::new(6, 35, 43), TermMatch::new(7, 44, 54)],
        ],
      ],
    )
  }
}

#[test]
fn test_span_query() -> Result<()> {
  let test = TestSpanMatches {
    context: MatchesTestContext::new(&mut random(), &TestSpanMatches::get_documents())?,
  };
  IOUtils::use_or_suppress_result(test.test_span_query(), test.context.close())
}
