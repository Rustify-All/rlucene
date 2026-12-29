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
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::search::match_no_docs_query::MatchNoDocsQuery;
use crate::core::search::query::Query;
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
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use crate::test::queries::span::asserting_span_query::AssertingSpanQuery;
use crate::test_framework::core::search::query_utils::QueryUtils;

/// Helpers for testing span queries.
#[allow(dead_code)] // for quick search
struct SpanTestUtil;

/// Adds query and spans assertions. Use this wrapper to make failures easier
/// to debug by checking a query and its iterators at the point of use.
pub(super) fn span_query(query: SpanQueryEnum) -> SpanQueryEnum {
  let checked = Query::from(query.clone());
  QueryUtils::check_from_query(&checked);
  QueryUtils::check_unequal(&checked, &MatchNoDocsQuery::new().into());
  SpanQueryEnum::Asserting(AssertingSpanQuery::new(query))
}

/// Makes a span term query with additional assertions.
pub(super) fn span_term_query(field: &str, term: &str) -> SpanQueryEnum {
  span_query(SpanTermQuery::new(Term::from_text(field, term)).into())
}

/// Makes a span or query with additional assertions from terms in the same field.
pub(super) fn span_or_query(field: &str, terms: &[&str]) -> Result<SpanQueryEnum> {
  span_or_query_with_clauses(terms.iter().map(|term| span_term_query(field, term)))
}

/// Makes a span or query with additional assertions from the given clauses.
pub(super) fn span_or_query_with_clauses<I: IntoIterator<Item = SpanQueryEnum>>(
  clauses: I,
) -> Result<SpanQueryEnum> {
  Ok(span_query(SpanOrQuery::new(clauses)?.into()))
}

/// Makes a span not query with additional assertions.
pub(super) fn span_not_query(
  include: SpanQueryEnum,
  exclude: SpanQueryEnum,
) -> Result<SpanQueryEnum> {
  Ok(span_query(SpanNotQuery::new(include, exclude)?.into()))
}

/// Makes a span not query with an exclusion window and additional assertions.
pub(super) fn span_not_query_with_pre_post(
  include: SpanQueryEnum,
  exclude: SpanQueryEnum,
  pre: i32,
  post: i32,
) -> Result<SpanQueryEnum> {
  Ok(span_query(
    SpanNotQuery::with_pre_post(include, exclude, pre, post)?.into(),
  ))
}

/// Makes a span first query with additional assertions.
pub(super) fn span_first_query(query: SpanQueryEnum, end: i32) -> SpanQueryEnum {
  span_query(SpanFirstQuery::new(query, end).into())
}

/// Makes a span position range query with additional assertions.
pub(super) fn span_position_range_query(
  query: SpanQueryEnum,
  start: i32,
  end: i32,
) -> SpanQueryEnum {
  span_query(SpanPositionRangeQuery::new(query, start, end).into())
}

/// Makes a span containing query with additional assertions.
pub(super) fn span_containing_query(
  big: SpanQueryEnum,
  little: SpanQueryEnum,
) -> Result<SpanQueryEnum> {
  Ok(span_query(SpanContainingQuery::new(big, little)?.into()))
}

/// Makes a span within query with additional assertions.
pub(super) fn span_within_query(
  big: SpanQueryEnum,
  little: SpanQueryEnum,
) -> Result<SpanQueryEnum> {
  Ok(span_query(SpanWithinQuery::new(big, little)?.into()))
}

/// Makes an ordered span near query with additional assertions from terms in the same field.
pub(super) fn span_near_ordered_query(
  field: &str,
  slop: i32,
  terms: &[&str],
) -> Result<SpanQueryEnum> {
  span_near_ordered_query_with_clauses(slop, terms.iter().map(|term| span_term_query(field, term)))
}

/// Makes an ordered span near query with additional assertions from the given clauses.
pub(super) fn span_near_ordered_query_with_clauses<I: IntoIterator<Item = SpanQueryEnum>>(
  slop: i32,
  clauses: I,
) -> Result<SpanQueryEnum> {
  Ok(span_query(SpanNearQuery::new(clauses, slop, true)?.into()))
}

/// Makes an unordered span near query with additional assertions from terms in the same field.
pub(super) fn span_near_unordered_query(
  field: &str,
  slop: i32,
  terms: &[&str],
) -> Result<SpanQueryEnum> {
  let mut builder = SpanNearQuery::new_unordered_near_query(field);
  builder.set_slop(slop);
  for term in terms {
    builder.add_clause(SpanTermQuery::new(Term::from_text(field, *term)).into())?;
  }
  Ok(span_query(builder.build()?.into()))
}

/// Makes an unordered span near query with additional assertions from the given clauses.
pub(super) fn span_near_unordered_query_with_clauses<I: IntoIterator<Item = SpanQueryEnum>>(
  slop: i32,
  clauses: I,
) -> Result<SpanQueryEnum> {
  Ok(span_query(SpanNearQuery::new(clauses, slop, false)?.into()))
}

/// Asserts that the next match from `spans` runs from `start` to `end` in
/// document `doc`, advancing to the next document when necessary.
pub(super) fn assert_next<S: Spans>(spans: &mut S, doc: i32, start: i32, end: i32) -> Result<()> {
  if spans.doc_id() >= doc {
    assert_eq!(doc, spans.doc_id(), "docId");
  } else {
    // next_doc is needed before testing the start and end positions.
    if spans.doc_id() >= 0 {
      assert_eq!(
        NO_MORE_POSITIONS,
        spans.next_start_position()?,
        "nextStartPosition of previous doc"
      );
      assert_eq!(
        NO_MORE_POSITIONS,
        spans.end_position(),
        "endPosition of previous doc"
      );
    }
    assert_eq!(doc, spans.next_doc()?, "nextDoc");
    if doc != NO_MORE_DOCS {
      assert_eq!(-1, spans.start_position(), "first startPosition");
      assert_eq!(-1, spans.end_position(), "first endPosition");
    }
  }
  if doc != NO_MORE_DOCS {
    assert_eq!(start, spans.next_start_position()?, "nextStartPosition");
    assert_eq!(start, spans.start_position(), "startPosition");
    assert_eq!(end, spans.end_position(), "endPosition");
  }
  Ok(())
}

/// Asserts that the spans are exhausted.
pub(super) fn assert_finished<S: Spans>(spans: Option<&mut S>) -> Result<()> {
  // Absent spans are empty.
  if let Some(spans) = spans {
    // Start and end positions are ignored for the end-of-documents sentinel.
    assert_next(spans, NO_MORE_DOCS, -2, -2)?;
  }
  Ok(())
}
