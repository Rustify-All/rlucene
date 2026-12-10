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

use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::queries::span::span_query::{SpanQuery, SpanQueryEnum};
use crate::test::queries::span::asserting_span_weight::AssertingSpanWeight;
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// A span query wrapper that adds assertions to the spans supplied by its weight.
#[derive(Clone)]
pub struct AssertingSpanQuery {
  id: Identity,
  inner: Arc<SpanQueryEnum>,
}

impl AssertingSpanQuery {
  pub fn new(inner: SpanQueryEnum) -> Self {
    Self {
      id: Identity::new(),
      inner: Arc::new(inner),
    }
  }
}

impl SpanQuery for AssertingSpanQuery {
  fn get_field(&self) -> Option<&str> {
    self.inner.get_field()
  }
}

impl QueryBase for AssertingSpanQuery {
  type Weight<IRC, SIM>
    = AssertingSpanWeight<SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    Ok(format!(
      "AssertingSpanQuery({})",
      self.inner.to_string(field)?
    ))
  }

  fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let inner = Arc::unwrap_or_clone(self.inner).create_weight(searcher, score_mode, boost)?;
    AssertingSpanWeight::new(searcher, inner)
  }

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let rewritten = match self.inner.as_ref() {
      SpanQueryEnum::Term(query) => query.rewrite(searcher)?,
      SpanQueryEnum::Or(query) => query.rewrite(searcher)?,
      SpanQueryEnum::Near(query) => query.rewrite(searcher)?,
      SpanQueryEnum::Not(query) => query.rewrite(searcher)?,
      SpanQueryEnum::MultiTerm(query) => query.rewrite(searcher)?,
      SpanQueryEnum::PositionRange(query) => query.rewrite(searcher)?,
      SpanQueryEnum::First(query) => query.rewrite(searcher)?,
      SpanQueryEnum::Within(query) => query.rewrite(searcher)?,
      SpanQueryEnum::Containing(query) => query.rewrite(searcher)?,
      SpanQueryEnum::FieldMasking(query) => query.rewrite(searcher)?,
      SpanQueryEnum::Gap(query) => query.rewrite(searcher)?,
      SpanQueryEnum::Asserting(query) => query.rewrite(searcher)?,
    };
    Ok(rewritten.map(|query| match query {
      Query::SpanTerm(query) => Self::new(query.into()).into(),
      Query::SpanOr(query) => Self::new(query.into()).into(),
      Query::SpanNear(query) => Self::new(query.into()).into(),
      Query::SpanNot(query) => Self::new(query.into()).into(),
      Query::SpanMultiTerm(query) => Self::new(query.into()).into(),
      Query::SpanPositionRange(query) => Self::new(query.into()).into(),
      Query::SpanFirst(query) => Self::new(query.into()).into(),
      Query::SpanWithin(query) => Self::new(query.into()).into(),
      Query::SpanContaining(query) => Self::new(query.into()).into(),
      Query::FieldMaskingSpan(query) => Self::new(query.into()).into(),
      Query::SpanGap(query) => Self::new(SpanQueryEnum::Gap(query)).into(),
      Query::AssertingSpan(query) => Self::new(SpanQueryEnum::Asserting(query)).into(),
      other => other,
    }))
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    self.inner.visit(visitor)
  }
}

impl PartialEq for AssertingSpanQuery {
  fn eq(&self, other: &Self) -> bool {
    self.inner == other.inner
  }
}

impl Eq for AssertingSpanQuery {}

impl Hash for AssertingSpanQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.inner.hash(state);
  }
}

impl Debug for AssertingSpanQuery {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for AssertingSpanQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for AssertingSpanQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
