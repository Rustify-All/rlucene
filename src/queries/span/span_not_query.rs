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
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::search::approximation_disi::ApproximationDISI;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase, QueryRef};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::queries::span::filter_spans::{AcceptStatus, FilterSpans, SpanAcceptor};
use crate::queries::span::span_query::{
  SpanQuery, SpanQueryEnum, SpanQuerySpans, SpanQueryWeight, get_term_states,
};
use crate::queries::span::span_weight::{Postings, SpanWeight, SpanWeightBase};
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use std::collections::BTreeMap;
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Removes spans which overlap with another query or fall within the specified
/// number of positions before or after an exclusion.
#[derive(Clone)]
pub struct SpanNotQuery {
  id: Identity,
  include: Arc<SpanQueryEnum>,
  exclude: Arc<SpanQueryEnum>,
  pre: i32,
  post: i32,
}

impl SpanNotQuery {
  /// Keeps spans from `include` that do not overlap any span from `exclude`.
  pub fn new(include: SpanQueryEnum, exclude: SpanQueryEnum) -> Result<Self> {
    Self::with_pre_post(include, exclude, 0, 0)
  }

  /// Rejects a span from `include` if a span from `exclude` overlaps it
  /// or falls within `distance` tokens before or after it. A negative
  /// distance permits that many positions of overlap.
  pub fn with_distance(
    include: SpanQueryEnum,
    exclude: SpanQueryEnum,
    distance: i32,
  ) -> Result<Self> {
    Self::with_pre_post(include, exclude, distance, distance)
  }

  /// Rejects a span from `include` when a span from `exclude` overlaps its
  /// exclusion window. The window extends `pre` tokens before the included
  /// span and `post` tokens after it. A negative value for either distance
  /// permits overlap at that end.
  pub fn with_pre_post(
    include: SpanQueryEnum,
    exclude: SpanQueryEnum,
    pre: i32,
    post: i32,
  ) -> Result<Self> {
    if let (Some(include_field), Some(exclude_field)) = (include.get_field(), exclude.get_field())
      && include_field != exclude_field
    {
      return Err(LuceneError::illegal_argument(
        "Clauses must have same field.",
      ));
    }
    Ok(Self {
      id: Identity::new(),
      include: Arc::new(include),
      exclude: Arc::new(exclude),
      pre,
      post,
    })
  }

  /// Returns the query whose matches are filtered.
  pub fn get_include(&self) -> &SpanQueryEnum {
    &self.include
  }

  /// Returns the query whose spans exclude nearby matches.
  pub fn get_exclude(&self) -> &SpanQueryEnum {
    &self.exclude
  }
}

impl SpanQuery for SpanNotQuery {
  fn get_field(&self) -> Option<&str> {
    self.include.get_field()
  }
}

impl QueryBase for SpanNotQuery {
  type Weight<IRC, SIM>
    = SpanWeight<SpanNotWeight<SIM>, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    Ok(format!(
      "spanNot({}, {}, {}, {})",
      self.include.to_string(field)?,
      self.exclude.to_string(field)?,
      self.pre,
      self.post,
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
    let include_weight = self
      .get_include()
      .clone()
      .create_weight(searcher, score_mode, boost)?;
    let exclude_weight =
      self
        .get_exclude()
        .clone()
        .create_weight(searcher, &ScoreMode::CompleteNoScores, boost)?;
    let terms = score_mode
      .needs_scores()
      .then(|| get_term_states(std::slice::from_ref(&include_weight)));
    let weight = SpanNotWeight {
      query: self,
      include_weight: Box::new(include_weight),
      exclude_weight: Box::new(exclude_weight),
    };
    SpanWeight::new(weight, searcher, terms.as_ref(), boost)
  }

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let rewritten_include = self.include.rewrite(searcher)?;
    let rewritten_exclude = self.exclude.rewrite(searcher)?;
    if rewritten_include.is_none() && rewritten_exclude.is_none() {
      return Ok(None);
    }
    let rewritten = Self::with_pre_post(
      rewritten_include.unwrap_or_else(|| self.get_include().clone()),
      rewritten_exclude.unwrap_or_else(|| self.get_exclude().clone()),
      self.pre,
      self.post,
    )?;
    Ok(Some(rewritten.into()))
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    if visitor.accept_optional_field(self.get_field()) {
      self
        .include
        .visit(&mut visitor.get_sub_visitor(Occur::Must, self.into()))?;
      self
        .exclude
        .visit(&mut visitor.get_sub_visitor(Occur::MustNot, self.into()))?;
    }
    Ok(())
  }
}

impl PartialEq for SpanNotQuery {
  /// Queries are equal if both clauses and both exclusion distances are equal.
  fn eq(&self, other: &Self) -> bool {
    self.include == other.include
      && self.exclude == other.exclude
      && self.pre == other.pre
      && self.post == other.post
  }
}

impl Eq for SpanNotQuery {}

impl Hash for SpanNotQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.include.hash(state);
    self.exclude.hash(state);
    self.pre.hash(state);
    self.post.hash(state);
  }
}

impl Debug for SpanNotQuery {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for SpanNotQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for SpanNotQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

/// Creates scorer instances for a [`SpanNotQuery`].
///
/// This API is for internal use.
pub struct SpanNotWeight<SIM: Similarity> {
  query: SpanNotQuery,
  include_weight: Box<SpanQueryWeight<SIM>>,
  exclude_weight: Box<SpanQueryWeight<SIM>>,
}

impl<SIM: Similarity> SpanWeightBase for SpanNotWeight<SIM> {
  type Spans<LR: LeafReader> = SpanQuerySpans<LRPosting<LR>>;

  fn get_field(&self) -> Option<&str> {
    self.query.get_field()
  }

  fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {
    self.include_weight.extract_term_states(contexts);
  }

  fn get_spans<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    required_postings: Postings,
  ) -> Result<Option<Self::Spans<LR>>> {
    let Some(include_spans) = self.include_weight.get_spans(context, required_postings)? else {
      return Ok(None);
    };
    let Some(exclude_spans) = self.exclude_weight.get_spans(context, required_postings)? else {
      return Ok(Some(include_spans));
    };

    let exclude_has_two_phase = exclude_spans.has_two_phase_iterator();
    let acceptor = SpanNotAcceptor {
      exclude_spans,
      exclude_has_two_phase,
      last_approx_doc: -1,
      last_approx_result: false,
      pre: self.query.pre,
      post: self.query.post,
    };
    Ok(Some(SpanQuerySpans::from_not(FilterSpans::new(
      include_spans,
      acceptor,
    ))))
  }

  fn is_cacheable<LR: LeafReader>(&self, context: &LeafReaderContext<LR>) -> Result<bool> {
    Ok(self.include_weight.is_cacheable(context)? && self.exclude_weight.is_cacheable(context)?)
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }
}

/// The state of the position predicate created by `SpanNotWeight::get_spans`.
pub(super) struct SpanNotAcceptor<P: PostingsEnum> {
  exclude_spans: SpanQuerySpans<P>,
  exclude_has_two_phase: bool,
  // Cache the last document checked by the exclusion's two-phase matches()
  // and its result. After a failed check, pass through all inclusions for
  // that document without checking the approximation again.
  // TODO: Simplify the coordination of the exclusion cursor and this cache.
  last_approx_doc: i32,
  last_approx_result: bool,
  pre: i32,
  post: i32,
}

impl<P: PostingsEnum> SpanAcceptor<SpanQuerySpans<P>> for SpanNotAcceptor<P> {
  fn accept(&mut self, candidate: &mut SpanQuerySpans<P>) -> Result<AcceptStatus> {
    let doc = candidate.doc_id();
    if doc > self.exclude_spans.doc_id() {
      // Catch up the exclusion to the current document.
      if self.exclude_has_two_phase {
        if self.exclude_spans.approx_advance(doc)? == doc {
          self.last_approx_doc = doc;
          self.last_approx_result = self.exclude_spans.matches()?;
        }
      } else {
        self.exclude_spans.advance(doc)?;
      }
    } else if self.exclude_has_two_phase
      && doc == self.exclude_spans.doc_id()
      && doc != self.last_approx_doc
    {
      // The exclusion is already on this candidate and still needs confirmation.
      self.last_approx_doc = doc;
      self.last_approx_result = self.exclude_spans.matches()?;
    }

    if doc != self.exclude_spans.doc_id()
      || (doc == self.last_approx_doc && !self.last_approx_result)
    {
      return Ok(AcceptStatus::Yes);
    }

    // Initialize the first exclusion position if needed.
    if self.exclude_spans.start_position() == -1 {
      self.exclude_spans.next_start_position()?;
    }

    while self.exclude_spans.end_position() <= candidate.start_position().wrapping_sub(self.pre) {
      // Skip exclusions that end before a possible overlap.
      // Once the exclusion is exhausted, keep the remaining inclusions.
      if self.exclude_spans.next_start_position()? == NO_MORE_POSITIONS {
        return Ok(AcceptStatus::Yes);
      }
    }

    // The exclusion end is far enough along. Check its start position.
    if self.exclude_spans.start_position().wrapping_sub(self.post) >= candidate.end_position() {
      Ok(AcceptStatus::Yes)
    } else {
      Ok(AcceptStatus::No)
    }
  }
}
