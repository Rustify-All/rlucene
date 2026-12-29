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

use super::span_test_util::span_query;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder as BooleanQueryBuilder;
use crate::core::search::phrase_query::PhraseQuery;
use crate::core::search::term_query::TermQuery;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_containing_query::SpanContainingQuery;
use crate::queries::span::span_first_query::SpanFirstQuery;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_not_query::SpanNotQuery;
use crate::queries::span::span_or_query::SpanOrQuery;
use crate::queries::span::span_position_range_query::SpanPositionRangeQuery;
use crate::queries::span::span_query::SpanQueryEnum;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::queries::span::span_within_query::SpanWithinQuery;
use crate::test_framework::core::search::search_equivalence_test_base::{
  SearchEquivalenceTestBase, SearchEquivalenceTestBaseMeta,
};
use crate::test_framework::core::util::lucene_test_case::random;
use rand::RngExt;
use std::sync::LazyLock;

/// Basic equivalence tests for span queries.
struct TestSpanSearchEquivalence {
  meta: SearchEquivalenceTestBaseMeta,
}

// TODO: Keep these cases small enough to catch basic regressions and put
// more intensive combinations in separate tests.
static CONTEXT: LazyLock<TestSpanSearchEquivalence> = LazyLock::new(|| {
  let mut random = random();
  TestSpanSearchEquivalence {
    meta: SearchEquivalenceTestBaseMeta::new(&mut random)
      .expect("failed to initialize TestSpanSearchEquivalence"),
  }
});

impl SearchEquivalenceTestBase for TestSpanSearchEquivalence {
  fn get_meta(&self) -> &SearchEquivalenceTestBaseMeta {
    &self.meta
  }
}

// Keep these span equivalence cases simple so failures isolate the basic query semantics.
/// `SpanTermQuery(A) = TermQuery(A)`.
#[test]
fn test_span_term_versus_term() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  case.assert_same_scores(
    &mut random,
    &TermQuery::new(t1.clone()).into(),
    &span_query(SpanTermQuery::new(t1).into()).into(),
  )
}

/// `SpanOrQuery(A) = SpanTermQuery(A)`.
#[test]
fn test_span_or_versus_term() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let term = span_query(SpanTermQuery::new(t1).into());
  let query = span_query(SpanOrQuery::new([term.clone()])?.into());
  case.assert_same_set(&mut random, &query.into(), &term.into())
}

/// `SpanOrQuery(A, A) = SpanTermQuery(A)`.
#[test]
fn test_span_or_double_versus_term() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let term = span_query(SpanTermQuery::new(t1).into());
  let query = span_query(SpanOrQuery::new([term.clone(), term.clone()])?.into());
  case.assert_same_set(&mut random, &query.into(), &term.into())
}

/// `SpanOrQuery(A, B) = (A B)`.
#[test]
fn test_span_or_versus_boolean_term() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let mut q1 = BooleanQueryBuilder::new();
  q1.add(TermQuery::new(t1.clone()), Occur::Should)?;
  q1.add(TermQuery::new(t2.clone()), Occur::Should)?;
  let q2 = span_query(
    SpanOrQuery::new([
      span_query(SpanTermQuery::new(t1).into()),
      span_query(SpanTermQuery::new(t2).into()),
    ])?
    .into(),
  );
  case.assert_same_set(&mut random, &q1.build().into(), &q2.into())
}

/// `SpanOrQuery(SpanNearQuery[A B], SpanNearQuery[C D]) = (SpanNearQuery[A B], SpanNearQuery[C D])`.
#[test]
fn test_span_or_versus_boolean_near() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let t3 = case.random_term(&mut random);
  let t4 = case.random_term(&mut random);
  let near1 = span_query(
    SpanNearQuery::new(
      [
        span_query(SpanTermQuery::new(t1).into()),
        span_query(SpanTermQuery::new(t2).into()),
      ],
      10,
      random.random(),
    )?
    .into(),
  );
  let near2 = span_query(
    SpanNearQuery::new(
      [
        span_query(SpanTermQuery::new(t3).into()),
        span_query(SpanTermQuery::new(t4).into()),
      ],
      10,
      random.random(),
    )?
    .into(),
  );
  let mut q1 = BooleanQueryBuilder::new();
  q1.add(near1.clone(), Occur::Should)?;
  q1.add(near2.clone(), Occur::Should)?;
  let q2 = span_query(SpanOrQuery::new([near1, near2])?.into());
  case.assert_same_set(&mut random, &q1.build().into(), &q2.into())
}

/// `SpanNotQuery(A, B) ⊆ SpanTermQuery(A)`.
#[test]
fn test_span_not_versus_span_term() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);

  let not = span_query(
    SpanNotQuery::new(
      span_query(SpanTermQuery::new(t1.clone()).into()),
      span_query(SpanTermQuery::new(t2).into()),
    )?
    .into(),
  );
  let term = span_query(SpanTermQuery::new(t1).into());
  case.assert_subset_of(&mut random, &not.into(), &term.into())
}

/// `SpanNotQuery(A, [B C]) ⊆ SpanTermQuery(A)`.
#[test]
fn test_span_not_near_versus_span_term() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let t3 = case.random_term(&mut random);

  let near = span_query(
    SpanNearQuery::new(
      [
        span_query(SpanTermQuery::new(t2).into()),
        span_query(SpanTermQuery::new(t3).into()),
      ],
      10,
      random.random(),
    )?
    .into(),
  );
  let not =
    span_query(SpanNotQuery::new(span_query(SpanTermQuery::new(t1.clone()).into()), near)?.into());
  let term = span_query(SpanTermQuery::new(t1).into());
  case.assert_subset_of(&mut random, &not.into(), &term.into())
}

/// `SpanNotQuery([A B], C) ⊆ SpanNearQuery([A B])`.
#[test]
fn test_span_not_versus_span_near() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let t3 = case.random_term(&mut random);

  let near = span_query(
    SpanNearQuery::new(
      [
        span_query(SpanTermQuery::new(t1).into()),
        span_query(SpanTermQuery::new(t2).into()),
      ],
      10,
      random.random(),
    )?
    .into(),
  );
  let not =
    span_query(SpanNotQuery::new(near.clone(), span_query(SpanTermQuery::new(t3).into()))?.into());
  case.assert_subset_of(&mut random, &not.into(), &near.into())
}

/// `SpanNotQuery([A B], [C D]) ⊆ SpanNearQuery([A B])`.
#[test]
fn test_span_not_near_versus_span_near() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let t3 = case.random_term(&mut random);
  let t4 = case.random_term(&mut random);

  let near1 = span_query(
    SpanNearQuery::new(
      [
        span_query(SpanTermQuery::new(t1).into()),
        span_query(SpanTermQuery::new(t2).into()),
      ],
      10,
      random.random(),
    )?
    .into(),
  );
  let near2 = span_query(
    SpanNearQuery::new(
      [
        span_query(SpanTermQuery::new(t3).into()),
        span_query(SpanTermQuery::new(t4).into()),
      ],
      10,
      random.random(),
    )?
    .into(),
  );
  let not = span_query(SpanNotQuery::new(near1.clone(), near2)?.into());
  case.assert_subset_of(&mut random, &not.into(), &near1.into())
}

/// `SpanFirstQuery(A, 10) ⊆ SpanTermQuery(A)`.
#[test]
fn test_span_first_versus_span_term() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let first =
    span_query(SpanFirstQuery::new(span_query(SpanTermQuery::new(t1.clone()).into()), 10).into());
  let term = span_query(SpanTermQuery::new(t1).into());
  case.assert_subset_of(&mut random, &first.into(), &term.into())
}

/// `SpanNearQuery([A, B], 0, true)` matches the exact phrase `"A B"`.
#[test]
fn test_span_near_versus_phrase() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let subquery = [
    span_query(SpanTermQuery::new(t1.clone()).into()),
    span_query(SpanTermQuery::new(t2.clone()).into()),
  ];
  let q1 = span_query(SpanNearQuery::new(subquery, 0, true)?.into());
  let q2 =
    PhraseQuery::from_bytes_no_slop(t1.field(), [t1.bytes().clone(), t2.bytes().clone()])?.into();
  if t1 == t2 {
    case.assert_same_set(&mut random, &q1.into(), &q2)
  } else {
    case.assert_same_scores(&mut random, &q1.into(), &q2)
  }
}

/// `SpanNearQuery([A, B], i32::MAX, false) = +A +B`.
#[test]
fn test_span_near_versus_boolean_and() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let subquery = [
    span_query(SpanTermQuery::new(t1.clone()).into()),
    span_query(SpanTermQuery::new(t2.clone()).into()),
  ];
  let q1 = span_query(SpanNearQuery::new(subquery, i32::MAX, false)?.into());
  let mut q2 = BooleanQueryBuilder::new();
  q2.add(TermQuery::new(t1), Occur::Must)?;
  q2.add(TermQuery::new(t2), Occur::Must)?;
  case.assert_same_set(&mut random, &q1.into(), &q2.build().into())
}

/// `SpanNearQuery([A B], 0, false) ⊆ SpanNearQuery([A B], 1, false)`.
#[test]
fn test_span_near_versus_sloppy_span_near() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let subquery: [SpanQueryEnum; 2] = [
    span_query(SpanTermQuery::new(t1).into()),
    span_query(SpanTermQuery::new(t2).into()),
  ];
  let q1 = span_query(SpanNearQuery::new(subquery.clone(), 0, false)?.into());
  let q2 = span_query(SpanNearQuery::new(subquery, 1, false)?.into());
  case.assert_subset_of(&mut random, &q1.into(), &q2.into())
}

/// `SpanNearQuery([A B], 3, true) ⊆ SpanNearQuery([A B], 3, false)`.
#[test]
fn test_span_near_in_order_versus_out_of_order() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let subquery: [SpanQueryEnum; 2] = [
    span_query(SpanTermQuery::new(t1).into()),
    span_query(SpanTermQuery::new(t2).into()),
  ];
  let q1 = span_query(SpanNearQuery::new(subquery.clone(), 3, true)?.into());
  let q2 = span_query(SpanNearQuery::new(subquery, 3, false)?.into());
  case.assert_subset_of(&mut random, &q1.into(), &q2.into())
}

/// `SpanNearQuery([A B], N, false) ⊆ SpanNearQuery([A B], N+1, false)`.
#[test]
fn test_span_near_increasing_sloppiness() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let subquery: [SpanQueryEnum; 2] = [
    span_query(SpanTermQuery::new(t1).into()),
    span_query(SpanTermQuery::new(t2).into()),
  ];
  for i in 0..10 {
    let q1 = span_query(SpanNearQuery::new(subquery.clone(), i, false)?.into());
    let q2 = span_query(SpanNearQuery::new(subquery.clone(), i + 1, false)?.into());
    case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
  }
  Ok(())
}

/// `SpanNearQuery([A B C], N, false) ⊆ SpanNearQuery([A B C], N+1, false)`.
#[test]
fn test_span_near_increasing_sloppiness_3() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let t3 = case.random_term(&mut random);
  let subquery: [SpanQueryEnum; 3] = [
    span_query(SpanTermQuery::new(t1).into()),
    span_query(SpanTermQuery::new(t2).into()),
    span_query(SpanTermQuery::new(t3).into()),
  ];
  for i in 0..10 {
    let q1 = span_query(SpanNearQuery::new(subquery.clone(), i, false)?.into());
    let q2 = span_query(SpanNearQuery::new(subquery.clone(), i + 1, false)?.into());
    case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
  }
  Ok(())
}

/// The intended ordered case is
/// `SpanNearQuery([A B], N, true) ⊆ SpanNearQuery([A B], N+1, true)`.
/// The fixture actually exercises the unordered variant for both queries.
#[test]
fn test_span_near_increasing_ordered_sloppiness() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let subquery: [SpanQueryEnum; 2] = [
    span_query(SpanTermQuery::new(t1).into()),
    span_query(SpanTermQuery::new(t2).into()),
  ];
  for i in 0..10 {
    // The two-clause fixture passes false for in_order on both queries.
    let q1 = span_query(SpanNearQuery::new(subquery.clone(), i, false)?.into());
    let q2 = span_query(SpanNearQuery::new(subquery.clone(), i + 1, false)?.into());
    case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
  }
  Ok(())
}

/// `SpanNearQuery([A B C], N, true) ⊆ SpanNearQuery([A B C], N+1, true)`.
#[test]
fn test_span_near_increasing_ordered_sloppiness_3() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let t3 = case.random_term(&mut random);
  let subquery: [SpanQueryEnum; 3] = [
    span_query(SpanTermQuery::new(t1).into()),
    span_query(SpanTermQuery::new(t2).into()),
    span_query(SpanTermQuery::new(t3).into()),
  ];
  for i in 0..10 {
    let q1 = span_query(SpanNearQuery::new(subquery.clone(), i, true)?.into());
    let q2 = span_query(SpanNearQuery::new(subquery.clone(), i + 1, true)?.into());
    case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
  }
  Ok(())
}

/// `SpanPositionRangeQuery(A, M, N) ⊆ TermQuery(A)`.
#[test]
fn test_span_range_term() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  for i in 0..5 {
    for j in 0..5 {
      let q1 = span_query(
        SpanPositionRangeQuery::new(span_query(SpanTermQuery::new(t1.clone()).into()), i, i + j)
          .into(),
      );
      let q2 = TermQuery::new(t1.clone());
      case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
    }
  }
  Ok(())
}

/// `SpanPositionRangeQuery(A, M, N) ⊆ SpanPositionRangeQuery(A, M, N+1)`.
#[test]
fn test_span_range_term_increasing_end() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  for i in 0..5 {
    for j in 0..5 {
      let q1 = span_query(
        SpanPositionRangeQuery::new(span_query(SpanTermQuery::new(t1.clone()).into()), i, i + j)
          .into(),
      );
      let q2 = span_query(
        SpanPositionRangeQuery::new(
          span_query(SpanTermQuery::new(t1.clone()).into()),
          i,
          i + j + 1,
        )
        .into(),
      );
      case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
    }
  }
  Ok(())
}

/// `SpanPositionRangeQuery(A, 0, i32::MAX) = TermQuery(A)`.
#[test]
fn test_span_range_term_everything() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let q1 = span_query(
    SpanPositionRangeQuery::new(
      span_query(SpanTermQuery::new(t1.clone()).into()),
      0,
      i32::MAX,
    )
    .into(),
  );
  let q2 = TermQuery::new(t1);
  case.assert_same_set(&mut random, &q1.into(), &q2.into())
}

/// `SpanPositionRangeQuery([A B], M, N) ⊆ SpanNearQuery([A B])`.
#[test]
fn test_span_range_near() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let subquery = [
    span_query(SpanTermQuery::new(t1).into()),
    span_query(SpanTermQuery::new(t2).into()),
  ];
  let near_query = span_query(SpanNearQuery::new(subquery, 10, true)?.into());
  for i in 0..5 {
    for j in 0..5 {
      let q1 = span_query(SpanPositionRangeQuery::new(near_query.clone(), i, i + j).into());
      let q2 = near_query.clone();
      case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
    }
  }
  Ok(())
}

/// `SpanPositionRangeQuery([A B], M, N) ⊆ SpanPositionRangeQuery([A B], M, N+1)`.
#[test]
fn test_span_range_near_increasing_end() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let subquery = [
    span_query(SpanTermQuery::new(t1).into()),
    span_query(SpanTermQuery::new(t2).into()),
  ];
  let near_query = span_query(SpanNearQuery::new(subquery, 10, true)?.into());
  for i in 0..5 {
    for j in 0..5 {
      let q1 = span_query(SpanPositionRangeQuery::new(near_query.clone(), i, i + j).into());
      let q2 = span_query(SpanPositionRangeQuery::new(near_query.clone(), i, i + j + 1).into());
      case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
    }
  }
  Ok(())
}

/// `SpanPositionRangeQuery([A B], 0, i32::MAX) = SpanNearQuery([A B])`.
#[test]
fn test_span_range_near_everything() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let subquery = [
    span_query(SpanTermQuery::new(t1).into()),
    span_query(SpanTermQuery::new(t2).into()),
  ];
  let near_query = span_query(SpanNearQuery::new(subquery, 10, true)?.into());
  let q1 = span_query(SpanPositionRangeQuery::new(near_query.clone(), 0, i32::MAX).into());
  let q2 = near_query;
  case.assert_same_set(&mut random, &q1.into(), &q2.into())
}

/// `SpanFirstQuery(A, N) ⊆ TermQuery(A)`.
#[test]
fn test_span_first_term() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  for i in 0..10 {
    let q1 =
      span_query(SpanFirstQuery::new(span_query(SpanTermQuery::new(t1.clone()).into()), i).into());
    let q2 = TermQuery::new(t1.clone());
    case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
  }
  Ok(())
}

/// `SpanFirstQuery(A, N) ⊆ SpanFirstQuery(A, N+1)`.
#[test]
fn test_span_first_term_increasing() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  for i in 0..10 {
    let q1 =
      span_query(SpanFirstQuery::new(span_query(SpanTermQuery::new(t1.clone()).into()), i).into());
    let q2 = span_query(
      SpanFirstQuery::new(span_query(SpanTermQuery::new(t1.clone()).into()), i + 1).into(),
    );
    case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
  }
  Ok(())
}

/// `SpanFirstQuery(A, i32::MAX) = TermQuery(A)`.
#[test]
fn test_span_first_term_everything() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let q1 = span_query(
    SpanFirstQuery::new(span_query(SpanTermQuery::new(t1.clone()).into()), i32::MAX).into(),
  );
  let q2 = TermQuery::new(t1);
  case.assert_same_set(&mut random, &q1.into(), &q2.into())
}

/// `SpanFirstQuery([A B], N) ⊆ SpanNearQuery([A B])`.
#[test]
fn test_span_first_near() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let subquery = [
    span_query(SpanTermQuery::new(t1).into()),
    span_query(SpanTermQuery::new(t2).into()),
  ];
  let near_query = span_query(SpanNearQuery::new(subquery, 10, true)?.into());
  for i in 0..10 {
    let q1 = span_query(SpanFirstQuery::new(near_query.clone(), i).into());
    let q2 = near_query.clone();
    case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
  }
  Ok(())
}

/// `SpanFirstQuery([A B], N) ⊆ SpanFirstQuery([A B], N+1)`.
#[test]
fn test_span_first_near_increasing() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let subquery = [
    span_query(SpanTermQuery::new(t1).into()),
    span_query(SpanTermQuery::new(t2).into()),
  ];
  let near_query = span_query(SpanNearQuery::new(subquery, 10, true)?.into());
  for i in 0..10 {
    let q1 = span_query(SpanFirstQuery::new(near_query.clone(), i).into());
    let q2 = span_query(SpanFirstQuery::new(near_query.clone(), i + 1).into());
    case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
  }
  Ok(())
}

/// `SpanFirstQuery([A B], i32::MAX) = SpanNearQuery([A B])`.
#[test]
fn test_span_first_near_everything() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let subquery = [
    span_query(SpanTermQuery::new(t1).into()),
    span_query(SpanTermQuery::new(t2).into()),
  ];
  let near_query = span_query(SpanNearQuery::new(subquery, 10, true)?.into());
  let q1 = span_query(SpanFirstQuery::new(near_query.clone(), i32::MAX).into());
  let q2 = near_query;
  case.assert_same_set(&mut random, &q1.into(), &q2.into())
}

/// SpanWithinQuery(A, B) is a subset of its clauses. This case checks the contained term B.
#[test]
fn test_span_within_vs_near() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let subquery = [
    span_query(SpanTermQuery::new(t1).into()),
    span_query(SpanTermQuery::new(t2).into()),
  ];
  let near_query = span_query(SpanNearQuery::new(subquery, 10, true)?.into());

  let t3 = case.random_term(&mut random);
  let term_query = span_query(SpanTermQuery::new(t3).into());
  let q1 = span_query(SpanWithinQuery::new(near_query, term_query.clone())?.into());
  case.assert_subset_of(&mut random, &q1.into(), &term_query.into())
}

/// `SpanWithinQuery(A, B) = SpanContainingQuery(A, B)` for matching documents.
#[test]
fn test_span_within_vs_containing() -> Result<()> {
  let mut random = random();
  let case = &*CONTEXT;
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let subquery = [
    span_query(SpanTermQuery::new(t1).into()),
    span_query(SpanTermQuery::new(t2).into()),
  ];
  let near_query = span_query(SpanNearQuery::new(subquery, 10, true)?.into());

  let t3 = case.random_term(&mut random);
  let term_query = span_query(SpanTermQuery::new(t3).into());
  let q1 = span_query(SpanWithinQuery::new(near_query.clone(), term_query.clone())?.into());
  let q2 = span_query(SpanContainingQuery::new(near_query, term_query)?.into());
  case.assert_same_set(&mut random, &q1.into(), &q2.into())
}
