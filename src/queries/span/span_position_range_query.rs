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
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::queries::span::filter_spans::{AcceptStatus, FilterSpans};
use crate::queries::span::span_position_check_query::{
  SpanPositionCheckQuery, SpanPositionCheckQueryBase, SpanPositionCheckWeight,
};
use crate::queries::span::span_query::{SpanQuery, SpanQueryEnum, SpanQuerySpans};
use crate::queries::span::span_weight::SpanWeight;
use crate::queries::span::spans::Spans;
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};

/// Checks whether spans from [`Self::get_match`] lie between the specified
/// start and end positions.
///
/// [SpanFirstQuery](super::span_first_query::SpanFirstQuery) is optimized for
/// the case where the start position is zero.
#[derive(Clone)]
pub struct SpanPositionRangeQuery {
  position_check: SpanPositionCheckQuery,
  start: i32,
  end: i32,
}

impl SpanPositionRangeQuery {
  pub fn new(match_query: SpanQueryEnum, start: i32, end: i32) -> Self {
    Self {
      position_check: SpanPositionCheckQuery::new(match_query),
      start,
      end,
    }
  }

  /// Returns the span query whose matches are filtered.
  pub fn get_match(&self) -> &SpanQueryEnum {
    self.position_check.get_match()
  }

  /// Returns the minimum start position permitted in a match.
  pub fn get_start(&self) -> i32 {
    self.start
  }

  /// Returns the maximum end position permitted in a match.
  pub fn get_end(&self) -> i32 {
    self.end
  }
}

impl SpanPositionCheckQueryBase for SpanPositionRangeQuery {
  fn position_check(&self) -> &SpanPositionCheckQuery {
    &self.position_check
  }

  fn position_check_mut(&mut self) -> &mut SpanPositionCheckQuery {
    &mut self.position_check
  }

  fn accept_position<S: Spans>(&self, spans: &S) -> AcceptStatus {
    debug_assert_ne!(spans.start_position(), spans.end_position());
    if spans.start_position() >= self.end {
      AcceptStatus::NoMoreInCurrentDoc
    } else if spans.start_position() >= self.start && spans.end_position() <= self.end {
      AcceptStatus::Yes
    } else {
      AcceptStatus::No
    }
  }

  fn wrap_filtered_spans<P: PostingsEnum>(
    spans: FilterSpans<SpanQuerySpans<P>, Self>,
  ) -> SpanQuerySpans<P> {
    SpanQuerySpans::from_position_range(spans)
  }
}

impl SpanQuery for SpanPositionRangeQuery {
  fn get_field(&self) -> Option<&str> {
    self.position_check.get_field()
  }
}

impl QueryBase for SpanPositionRangeQuery {
  type Weight<IRC, SIM>
    = SpanWeight<SpanPositionCheckWeight<Self, SIM>, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    Ok(format!(
      "spanPosRange({}, {}, {})",
      self.get_match().to_string(field)?,
      self.start,
      self.end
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
    self.position_check.visit(self.into(), visitor)
  }
}

impl PartialEq for SpanPositionRangeQuery {
  fn eq(&self, other: &Self) -> bool {
    self.position_check == other.position_check
      && self.end == other.end
      && self.start == other.start
  }
}

impl Eq for SpanPositionRangeQuery {}

impl Hash for SpanPositionRangeQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.position_check.hash(state);
    self.end.hash(state);
    self.start.hash(state);
  }
}

impl Debug for SpanPositionRangeQuery {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for SpanPositionRangeQuery {
  fn identity(&self) -> &Identity {
    self.position_check.identity()
  }
}

impl Accountable for SpanPositionRangeQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
