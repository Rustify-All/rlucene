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

use super::base_span_explanation_test_case::BaseSpanExplanationTestCase;
use super::test_span_explanations::{SpanExplanations, span_explanation_tests};
use crate::core::search::query::IntoQuery;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::search::base_explanation_test_case::{
  BaseExplanationTestCase, BaseExplanationTestContext, FIELD, before_class_test_explanations,
};
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::DefaultIndexSearchCRShared;
use crate::test_framework::core::util::lucene_test_case::random;
use rand::Rng;
use std::sync::LazyLock;

/// Reuses the span explanation tests to verify explanations for non-matches.
struct TestSpanExplanationsOfNonMatches;

static CONTEXT: LazyLock<BaseExplanationTestContext> = LazyLock::new(|| {
  before_class_test_explanations(&mut random())
    .expect("failed to initialize TestSpanExplanationsOfNonMatches")
});

impl BaseExplanationTestCase for TestSpanExplanationsOfNonMatches {
  /// Overrides the shared check to skip matching documents and verify only
  /// explanations for documents outside `exp_doc_nrs`.
  ///
  /// See [`CheckHits::check_no_match_explanations`].
  fn q_test<R, Q>(
    &self,
    _random: &mut R,
    searcher: &DefaultIndexSearchCRShared,
    q: Q,
    exp_doc_nrs: &[i32],
  ) -> Result<()>
  where
    R: Rng + ?Sized,
    Q: IntoQuery,
  {
    CheckHits::check_no_match_explanations(q.into_query(), FIELD, searcher, exp_doc_nrs)
  }
}

impl BaseSpanExplanationTestCase for TestSpanExplanationsOfNonMatches {}

impl SpanExplanations for TestSpanExplanationsOfNonMatches {
  fn context(&self) -> &BaseExplanationTestContext {
    &CONTEXT
  }
}

span_explanation_tests!(TestSpanExplanationsOfNonMatches);
