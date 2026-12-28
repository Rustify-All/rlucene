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
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::filter_spans::{AcceptStatus, FilterSpans};
use crate::queries::span::span_position_check_query::{
  SpanPositionCheckQuery, SpanPositionCheckQueryBase, SpanPositionCheckWeight,
};
use crate::queries::span::span_position_range_query::SpanPositionRangeQuery;
use crate::queries::span::span_query::{SpanQuery, SpanQueryEnum, SpanQuerySpans};
use crate::queries::span::span_weight::SpanWeight;
use crate::queries::span::spans::Spans;
use std::fmt::{Debug, Formatter};

/// Matches spans near the beginning of a field.
///
/// This is a specialization of [SpanPositionRangeQuery] that uses zero for
/// the start and only checks the end boundary.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SpanFirstQuery {
  base: SpanPositionRangeQuery,
}

impl SpanFirstQuery {
  /// Creates a query that matches spans ending at or before the given position.
  pub fn new(match_query: SpanQueryEnum, end: i32) -> Self {
    Self {
      base: SpanPositionRangeQuery::new(match_query, 0, end),
    }
  }

  /// Returns the span query whose matches are filtered.
  pub fn get_match(&self) -> &SpanQueryEnum {
    self.base.get_match()
  }

  /// Returns the minimum start position permitted in a match.
  pub fn get_start(&self) -> i32 {
    self.base.get_start()
  }

  /// Returns the maximum end position permitted in a match.
  pub fn get_end(&self) -> i32 {
    self.base.get_end()
  }
}

impl SpanPositionCheckQueryBase for SpanFirstQuery {
  fn position_check(&self) -> &SpanPositionCheckQuery {
    self.base.position_check()
  }

  fn position_check_mut(&mut self) -> &mut SpanPositionCheckQuery {
    self.base.position_check_mut()
  }

  fn accept_position<S: Spans>(&self, spans: &S) -> AcceptStatus {
    debug_assert_ne!(
      spans.start_position(),
      spans.end_position(),
      "start equals end: {}",
      spans.start_position()
    );
    if spans.start_position() >= self.get_end() {
      AcceptStatus::NoMoreInCurrentDoc
    } else if spans.end_position() <= self.get_end() {
      AcceptStatus::Yes
    } else {
      AcceptStatus::No
    }
  }

  fn wrap_filtered_spans<P: PostingsEnum>(
    spans: FilterSpans<SpanQuerySpans<P>, Self>,
  ) -> SpanQuerySpans<P> {
    SpanQuerySpans::from_first(spans)
  }
}

impl SpanQuery for SpanFirstQuery {
  fn get_field(&self) -> Option<&str> {
    self.base.get_field()
  }
}

impl QueryBase for SpanFirstQuery {
  type Weight<IRC, SIM>
    = SpanWeight<SpanPositionCheckWeight<Self, SIM>, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    Ok(format!(
      "spanFirst({}, {})",
      self.get_match().to_string(field)?,
      self.get_end()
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
    SpanPositionCheckQuery::create_weight(self, searcher, score_mode, boost)
  }

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    SpanPositionCheckQuery::rewrite(self, searcher)
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    self.position_check().visit(self.into(), visitor)
  }
}

impl Debug for SpanFirstQuery {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for SpanFirstQuery {
  fn identity(&self) -> &Identity {
    self.base.identity()
  }
}

impl Accountable for SpanFirstQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    self.base.ram_bytes_used()
  }
}
