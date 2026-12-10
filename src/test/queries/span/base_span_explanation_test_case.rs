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
  /// Makes a span term query for the explanation test field.
  fn st(&self, term: &str) -> SpanQueryEnum {
    span_term_query(FIELD, term)
  }

  /// Makes a span not query.
  fn snot(&self, include: SpanQueryEnum, exclude: SpanQueryEnum) -> Result<SpanQueryEnum> {
    span_not_query(include, exclude)
  }

  /// Makes a span or query from terms in the explanation test field.
  fn sor(&self, terms: &[&str]) -> Result<SpanQueryEnum> {
    span_or_query(FIELD, terms)
  }

  /// Makes a span or query from the given span queries.
  #[allow(dead_code)]
  fn sor_with_clauses<const N: usize>(&self, clauses: [SpanQueryEnum; N]) -> Result<SpanQueryEnum> {
    span_or_query_with_clauses(clauses)
  }

  /// Makes a span near query from terms in the explanation test field.
  fn snear<const N: usize>(
    &self,
    terms: [&str; N],
    slop: i32,
    in_order: bool,
  ) -> Result<SpanQueryEnum> {
    self.snear_with_clauses(terms.map(|term| self.st(term)), slop, in_order)
  }

  /// Makes a span near query from the given span queries.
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

  /// Makes a span first query from a term in the explanation test field.
  fn sf(&self, term: &str, end: i32) -> SpanQueryEnum {
    span_first_query(self.st(term), end)
  }
}
