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
use crate::core::search::boolean_clause::Occur;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::queries::span::span_query::{SpanQuery, SpanQueryEnum};
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Lets a span query participate in a single-field composite query such as
/// [`SpanNearQuery`](super::span_near_query::SpanNearQuery) or
/// [`SpanOrQuery`](super::span_or_query::SpanOrQuery) under a supplied field name.
/// [`SpanQuery::get_field`] reports the supplied field. The wrapped query
/// continues to read spans from its original field, allowing clauses on
/// different fields to participate in the same query.
///
/// For example, a denormalized index can store several students in one
/// teacher document. Repeated first names and surnames occupy corresponding
/// positions in their respective fields.
///
/// ```text
/// teacherid   position   studentfirstname   studentsurname
/// 1           0          james              jones
/// 2           0          james              smith
/// 2           1          sally              jones
/// ```
///
/// An unordered near query with slop `-1` requires these two single-term
/// spans to overlap. It finds James Jones under teacher 1 and excludes
/// teacher 2, where `james` is at position 0 and `jones` is at position 1.
///
/// ```
/// # use rlucene::core::index::term::Term;
/// # use rlucene::queries::span::field_masking_span_query::FieldMaskingSpanQuery;
/// # use rlucene::queries::span::span_near_query::SpanNearQuery;
/// # use rlucene::queries::span::span_term_query::SpanTermQuery;
/// let first = SpanTermQuery::new(Term::from_text("studentfirstname", "james"));
/// let last = SpanTermQuery::new(Term::from_text("studentsurname", "jones"));
/// let masked_last = FieldMaskingSpanQuery::new(last.into(), "studentfirstname");
/// let query = SpanNearQuery::new([first.into(), masked_last.into()], -1, false)?;
/// # Ok::<(), rlucene::core::util::error::lucene_error::LuceneError>(())
/// ```
///
/// A composite query may use the similarity and collection statistics of the
/// masked field with term statistics from the original field. Incompatible
/// statistics can cause errors, poor performance, or unexpected scores.
#[derive(Clone)]
pub struct FieldMaskingSpanQuery {
  id: Identity,
  masked_query: Arc<SpanQueryEnum>,
  field: Arc<str>,
}

impl FieldMaskingSpanQuery {
  pub fn new(masked_query: SpanQueryEnum, masked_field: &str) -> Self {
    Self {
      id: Identity::new(),
      masked_query: Arc::new(masked_query),
      field: Arc::from(masked_field),
    }
  }
}

impl SpanQuery for FieldMaskingSpanQuery {
  fn get_field(&self) -> Option<&str> {
    Some(&self.field)
  }
}

impl FieldMaskingSpanQuery {
  /// Returns the query that reads spans from the original field.
  pub fn get_masked_query(&self) -> &SpanQueryEnum {
    &self.masked_query
  }

  // Both weight dispatchers consume their query and can reuse an unshared clause.
  pub(super) fn into_masked_query(self) -> SpanQueryEnum {
    Arc::unwrap_or_clone(self.masked_query)
  }
}

impl QueryBase for FieldMaskingSpanQuery {
  type Weight<IRC, SIM>
    = QueryWeight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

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
    // As with SpanFirstQuery, the wrapper exposes no boost accessors on the
    // masked query. The child creates its weight with the original field and
    // the boost supplied by the caller.
    Query::from(self.into_masked_query()).create_weight(searcher, score_mode, boost)
  }

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(
      self
        .masked_query
        .rewrite(searcher)?
        .map(|rewritten| Self::new(rewritten, &self.field).into()),
    )
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    if visitor.accept_field(&self.field) {
      self
        .masked_query
        .visit(&mut visitor.get_sub_visitor(Occur::Must, self.into()))?;
    }
    Ok(())
  }

  fn to_string(&self, field: &str) -> Result<String> {
    Ok(format!(
      "mask({}) as {}",
      self.masked_query.to_string(field)?,
      self.field,
    ))
  }
}

impl PartialEq for FieldMaskingSpanQuery {
  fn eq(&self, other: &Self) -> bool {
    self.field == other.field && self.masked_query == other.masked_query
  }
}

impl Eq for FieldMaskingSpanQuery {}

impl Hash for FieldMaskingSpanQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.masked_query.hash(state);
    self.field.hash(state);
  }
}

impl Debug for FieldMaskingSpanQuery {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for FieldMaskingSpanQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for FieldMaskingSpanQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
