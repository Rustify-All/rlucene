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

use super::span_test_util::{
  span_first_query, span_near_ordered_query_with_clauses, span_near_unordered_query_with_clauses,
  span_not_query, span_or_query, span_or_query_with_clauses, span_term_query,
};
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_query::SpanQueryEnum;
use crate::test_framework::core::search::base_explanation_test_case::{
  BaseExplanationTestCase, FIELD,
};

pub(super) trait BaseSpanExplanationTestCase: BaseExplanationTestCase {
  /// Creates a `SpanTermQuery` for the explanation test field.
  fn st(&self, term: &str) -> SpanQueryEnum {
    span_term_query(FIELD, term)
  }

  /// Creates a `SpanNotQuery` from the included and excluded spans.
  fn snot(&self, include: SpanQueryEnum, exclude: SpanQueryEnum) -> Result<SpanQueryEnum> {
    span_not_query(include, exclude)
  }

  /// Creates a `SpanOrQuery` from terms in the explanation test field.
  /// The slice covers Lucene's two- and three-term helpers.
  fn sor(&self, terms: &[&str]) -> Result<SpanQueryEnum> {
    span_or_query(FIELD, terms)
  }

  /// Creates a `SpanOrQuery` from the given span queries, including the
  /// two- and three-clause cases.
  #[allow(dead_code)]
  fn sor_with_clauses<const N: usize>(&self, clauses: [SpanQueryEnum; N]) -> Result<SpanQueryEnum> {
    span_or_query_with_clauses(clauses)
  }

  /// Creates a `SpanNearQuery` from terms in the explanation test field.
  /// The array covers Lucene's two- and three-term helpers.
  fn snear<const N: usize>(
    &self,
    terms: [&str; N],
    slop: i32,
    in_order: bool,
  ) -> Result<SpanQueryEnum> {
    self.snear_with_clauses(terms.map(|term| self.st(term)), slop, in_order)
  }

  /// Creates a `SpanNearQuery` from the given span queries, including the
  /// two- and three-clause cases.
  fn snear_with_clauses<const N: usize>(
    &self,
    clauses: [SpanQueryEnum; N],
    slop: i32,
    in_order: bool,
  ) -> Result<SpanQueryEnum> {
    if in_order {
      span_near_ordered_query_with_clauses(slop, clauses)
    } else {
      span_near_unordered_query_with_clauses(slop, clauses)
    }
  }

  /// Wraps a `SpanTermQuery` for the explanation test field in a `SpanFirstQuery`.
  fn sf(&self, term: &str, end: i32) -> SpanQueryEnum {
    span_first_query(self.st(term), end)
  }
}
