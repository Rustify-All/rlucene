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
use crate::core::index::leaf_reader::{LRPosting, LeafReader};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase, QueryRef};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::queries::span::contain_spans::ContainSpans;
use crate::queries::span::span_contain_query::{SpanContainQuery, SpanContainWeight};
use crate::queries::span::span_query::{SpanQuery, SpanQueryEnum, SpanQuerySpans};
use crate::queries::span::span_weight::{Postings, SpanWeight, SpanWeightBase};
use std::collections::BTreeMap;
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Keeps spans that contain another span.
#[derive(Clone)]
pub struct SpanContainingQuery {
  id: Identity,
  containment: SpanContainQuery,
}

impl SpanContainingQuery {
  /// Matches spans from `big` that contain at least one span from `little`.
  /// Both clauses must match the same field. This query uses the same
  /// boost as `big`. Weight creation passes that boost to both clauses.
  pub fn new(big: SpanQueryEnum, little: SpanQueryEnum) -> Result<Self> {
    let containment = SpanContainQuery::new(big, little)?;
    Ok(Self {
      id: Identity::new(),
      containment,
    })
  }

  /// Returns the container query.
  pub fn get_big(&self) -> &SpanQueryEnum {
    self.containment.get_big()
  }

  /// Returns the contained query.
  pub fn get_little(&self) -> &SpanQueryEnum {
    self.containment.get_little()
  }
}

impl SpanQuery for SpanContainingQuery {
  fn get_field(&self) -> Option<&str> {
    self.containment.get_field()
  }
}

impl QueryBase for SpanContainingQuery {
  type Weight<IRC, SIM>
    = SpanWeight<SpanContainingWeight<SIM>, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    self.containment.to_string(field, "SpanContaining")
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
    let big_weight = self
      .get_big()
      .clone()
      .create_weight(searcher, score_mode, boost)?;
    let little_weight = self
      .get_little()
      .clone()
      .create_weight(searcher, score_mode, boost)?;
    let containment = SpanContainWeight::new(big_weight, little_weight);
    let terms = score_mode
      .needs_scores()
      .then(|| containment.get_term_states());
    let weight = SpanContainingWeight {
      query: self,
      containment,
    };
    SpanWeight::new(weight, searcher, terms.as_ref(), boost)
  }

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(self.containment.rewrite(searcher)?.map(|containment| {
      Self {
        id: Identity::new(),
        containment,
      }
      .into()
    }))
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    self.containment.visit(visitor, self.into())
  }
}

impl PartialEq for SpanContainingQuery {
  fn eq(&self, other: &Self) -> bool {
    self.containment == other.containment
  }
}

impl Eq for SpanContainingQuery {}

impl Hash for SpanContainingQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.containment.hash(state);
  }
}

impl Debug for SpanContainingQuery {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for SpanContainingQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for SpanContainingQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

/// Creates scorer instances for a [`SpanContainingQuery`].
///
/// [`SpanWeight`] constructs the scorer for this query. It requests
/// position postings, reads the field norms, and wraps the scorer in a supplier.
///
/// This API is for internal use.
pub struct SpanContainingWeight<SIM: Similarity> {
  query: SpanContainingQuery,
  containment: SpanContainWeight<SIM>,
}

impl<SIM: Similarity> SpanWeightBase for SpanContainingWeight<SIM> {
  type Spans<LR: LeafReader> = SpanQuerySpans<LRPosting<LR>>;

  fn get_field(&self) -> Option<&str> {
    self.query.get_field()
  }

  fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {
    self.containment.extract_term_states(contexts);
  }

  /// Returns the positions and widths of the containing `big` spans.
  /// Their payloads are available during collection. `ContainSpans` also
  /// forwards the other clause's postings to the collector.
  fn get_spans<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    required_postings: Postings,
  ) -> Result<Option<Self::Spans<LR>>> {
    let Some([big, little]) = self
      .containment
      .prepare_conjunction(context, required_postings)?
    else {
      return Ok(None);
    };
    Ok(Some(SpanQuerySpans::from_containing(ContainSpans::new(
      big, little,
    )?)))
  }

  fn is_cacheable<LR: LeafReader>(&self, context: &LeafReaderContext<LR>) -> Result<bool> {
    Ok(
      self.containment.big_weight().is_cacheable(context)?
        && self.containment.little_weight().is_cacheable(context)?,
    )
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }
}
