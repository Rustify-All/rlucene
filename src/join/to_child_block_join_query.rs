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
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, NO_MORE_DOCS,
};
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{
  IntoBoxQuery, Query, QueryBase, QueryRef, QueryWeight, QueryWeightMatches, QueryWeightSsScorer,
};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::{ChildScorable, FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::join::{BitSetProducer, QueryBitSetProducer};
use std::hash::{Hash, Hasher};

/// Joins a query matching parent documents down to their child documents.
#[derive(Clone, Debug)]
pub struct ToChildBlockJoinQuery {
  parents_filter: Box<QueryBitSetProducer>,
  parent_query: Box<Query>,
  id: Identity,
}

impl ToChildBlockJoinQuery {
  /// Reported by validate_parent_doc when the parent query returns a child document.
  pub(crate) const INVALID_QUERY_MESSAGE: &'static str = concat!(
    "Parent query must not match any docs besides parent filter. ",
    "Combine them as must (+) and must-not (-) clauses to find a problem doc. docID="
  );

  #[allow(dead_code)]
  pub(crate) const ILLEGAL_ADVANCE_ON_PARENT: &'static str =
    "Expect to be advanced on child docs only. got docID=";

  /// Creates a query that joins parents matching `parent_query` to their children.
  /// `parents_filter` identifies all parent documents.
  pub fn new<Q: IntoBoxQuery>(parent_query: Q, parents_filter: QueryBitSetProducer) -> Self {
    Self {
      parent_query: parent_query.into_box_query(),
      parents_filter: Box::new(parents_filter),
      id: Identity::new(),
    }
  }

  /// Returns the parent query.
  pub fn get_parent_query(&self) -> &Query {
    &self.parent_query
  }
}

impl QueryBase for ToChildBlockJoinQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> =
    ToChildBlockJoinWeight<IRC, SIM>;

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    visitor.visit_leaf(self.into())
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let parent_weight = self
      .parent_query
      .as_ref()
      .clone()
      .create_weight(searcher, score_mode, boost)?;
    Ok(ToChildBlockJoinWeight::new(
      self,
      parent_weight,
      score_mode.needs_scores(),
    ))
  }

  fn rewrite<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    index_searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Query>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    if let Some(parent_rewrite) = self.parent_query.rewrite(index_searcher)?
      && parent_rewrite.identity() != self.parent_query.identity()
    {
      Ok(Some(
        Self::new(parent_rewrite, self.parents_filter.as_ref().clone()).into(),
      ))
    } else {
      Ok(None)
    }
  }

  fn to_string(&self, _field: &str) -> Result<String> {
    Ok(format!(
      "ToChildBlockJoinQuery ({})",
      self.parent_query.to_string("")?
    ))
  }
}

pub struct ToChildBlockJoinWeight<IRC: IndexReaderContext + 'static, SIM: Similarity> {
  query: ToChildBlockJoinQuery,
  parent_weight: QueryWeight<IRC, SIM>,
  do_scores: bool,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> ToChildBlockJoinWeight<IRC, SIM> {
  fn new(
    query: ToChildBlockJoinQuery,
    parent_weight: QueryWeight<IRC, SIM>,
    do_scores: bool,
  ) -> Self {
    Self {
      query,
      parent_weight,
      do_scores,
    }
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for ToChildBlockJoinWeight<IRC, SIM>
{
  type ScorerSupplier =
    DefaultScorerSupplier<ToChildBlockJoinScorer<QueryWeightSsScorer<IRC, SIM>>>;

  // NOTE: acceptDocs applies (and is checked) only in the child document space.
  fn scorer_supplier(
    &self,
    reader_context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let Some(parent_scorer) = self.parent_weight.scorer(reader_context, searcher)? else {
      // No matches
      return Ok(None);
    };

    // NOTE: this doesn't take acceptDocs into account. The responsibility
    // to not match deleted docs is on the scorer.
    let Some(parents) = self
      .query
      .parents_filter
      .get_bit_set(reader_context, searcher)?
    else {
      // No parents
      return Ok(None);
    };

    let scorer = ToChildBlockJoinScorer::new(parent_scorer, parents, self.do_scores);
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }

  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    if let Some(mut scorer) = self.scorer(context, searcher)?
      && scorer.advance(doc)? == doc
    {
      let parent_doc = scorer.get_parent_doc();
      return Ok(Explanation::match_(
        scorer.score()?,
        format!(
          "Score based on parent document {}",
          parent_doc + context.doc_base as i32
        ),
        vec![self.parent_weight.explain(context, parent_doc, searcher)?],
      ));
    }
    Ok(Explanation::no_match_no_details("Not a match".to_owned()))
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }

  fn matches<'a>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &'a IndexSearcher<IRC, SIM>,
  ) -> Result<Option<QueryWeightMatches<'a, IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.parent_weight.matches(context, doc, searcher)
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> SegmentCacheable<IRC>
  for ToChildBlockJoinWeight<IRC, SIM>
{
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    self.parent_weight.is_cacheable(ctx)
  }
}

pub struct ToChildBlockJoinScorer<S> {
  parent_scorer: S,
  parent_bits: <QueryBitSetProducer as BitSetProducer>::BitSet,
  do_scores: bool,
  parent_score: f32,
  child_doc: i32,
  parent_doc: i32,
}

impl<S> ToChildBlockJoinScorer<S> {
  fn new(
    parent_scorer: S,
    parent_bits: <QueryBitSetProducer as BitSetProducer>::BitSet,
    do_scores: bool,
  ) -> Self {
    Self {
      do_scores,
      parent_bits,
      parent_scorer,
      parent_score: 0.0,
      child_doc: -1,
      parent_doc: 0,
    }
  }
}

impl<S: Scorer> Scorable for ToChildBlockJoinScorer<S> {
  type Child<'a>
    = &'a mut S
  where
    Self: 'a;

  fn get_children(&mut self) -> Result<Vec<ChildScorable<Self::Child<'_>>>> {
    Ok(vec![ChildScorable::new(
      &mut self.parent_scorer,
      "BLOCK_JOIN",
    )])
  }

  fn score(&mut self) -> Result<f32> {
    Ok(self.parent_score)
  }

  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}

// The parent scorer also provides its exact DocIdSetIterator.
impl<S: Scorer> DocIdSetIterator for ToChildBlockJoinScorer<S> {
  fn doc_id(&self) -> i32 {
    self.child_doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    if self.child_doc + 1 == self.parent_doc {
      // We are done iterating through all children matching this parent.
      // Use a loop because we may have to skip parents with no children.
      loop {
        self.parent_doc = self.parent_scorer.next_doc()?;
        self.validate_parent_doc()?;

        if self.parent_doc == 0 {
          // Degenerate but allowed: first parent doc has no children.
          // TODO: pulling the initial parent into the constructor would let us
          // skip this check, but the scorer must return -1 on initialization.
          self.parent_doc = self.parent_scorer.next_doc()?;
          self.validate_parent_doc()?;
        }

        if self.parent_doc == NO_MORE_DOCS {
          self.child_doc = NO_MORE_DOCS;
          return Ok(self.child_doc);
        }

        // Go to the first child for this next parent.
        self.child_doc = self
          .parent_bits
          .prev_set_bit((self.parent_doc - 1) as usize)
          .map_or(0, |previous| previous as i32 + 1);

        if self.child_doc == self.parent_doc {
          // This parent has no children. Move to the next parent.
          continue;
        }

        if self.child_doc < self.parent_doc {
          if self.do_scores {
            self.parent_score = self.parent_scorer.score()?;
          }
          return Ok(self.child_doc);
        }
      }
    } else {
      debug_assert!(
        self.child_doc < self.parent_doc,
        "childDoc={} parentDoc={}",
        self.child_doc,
        self.parent_doc
      );
      self.child_doc += 1;
      Ok(self.child_doc)
    }
  }

  fn advance(&mut self, mut child_target: i32) -> Result<i32> {
    if child_target >= self.parent_doc {
      if child_target == NO_MORE_DOCS {
        self.parent_doc = NO_MORE_DOCS;
        self.child_doc = NO_MORE_DOCS;
        return Ok(self.child_doc);
      }
      self.parent_doc = self.parent_scorer.advance(child_target + 1)?;
      self.validate_parent_doc()?;

      if self.parent_doc == NO_MORE_DOCS {
        self.child_doc = NO_MORE_DOCS;
        return Ok(self.child_doc);
      }

      // Scan to the first parent that has children.
      loop {
        let first_child = self
          .parent_bits
          .prev_set_bit((self.parent_doc - 1) as usize)
          .map_or(0, |previous| previous as i32 + 1);
        if first_child != self.parent_doc {
          // This parent has children.
          child_target = child_target.max(first_child);
          break;
        }
        // Parent with no children, move to the next one.
        self.parent_doc = self.parent_scorer.next_doc()?;
        self.validate_parent_doc()?;
        if self.parent_doc == NO_MORE_DOCS {
          self.child_doc = NO_MORE_DOCS;
          return Ok(self.child_doc);
        }
      }

      if self.do_scores {
        self.parent_score = self.parent_scorer.score()?;
      }
    }

    debug_assert!(child_target < self.parent_doc);
    debug_assert!(!self.parent_bits.get(child_target as usize)?);
    self.child_doc = child_target;
    Ok(self.child_doc)
  }

  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&self.parent_scorer)
  }
}

impl<S> ToChildBlockJoinScorer<S> {
  /// Detect misuse where the parent query returns child documents.
  fn validate_parent_doc(&self) -> Result<()> {
    if self.parent_doc != NO_MORE_DOCS && !self.parent_bits.get(self.parent_doc as usize)? {
      return Err(LuceneError::illegal_state(format!(
        "{}{}",
        ToChildBlockJoinQuery::INVALID_QUERY_MESSAGE,
        self.parent_doc
      )));
    }
    Ok(())
  }
}

impl<S: Scorer> Scorer for ToChildBlockJoinScorer<S> {
  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.child_doc)
  }

  fn get_max_score(&mut self, _up_to: i32) -> Result<f32> {
    Ok(f32::INFINITY)
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    TwoPhaseState::No
  }
}

impl<S> ToChildBlockJoinScorer<S> {
  fn get_parent_doc(&self) -> i32 {
    self.parent_doc
  }
}

impl PartialEq for ToChildBlockJoinQuery {
  fn eq(&self, other: &Self) -> bool {
    self.equals_to(other)
  }
}

impl ToChildBlockJoinQuery {
  fn equals_to(&self, other: &Self) -> bool {
    self.parent_query == other.parent_query && self.parents_filter == other.parents_filter
  }
}

impl Eq for ToChildBlockJoinQuery {}

impl Hash for ToChildBlockJoinQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    std::any::type_name::<Self>().hash(state);
    self.parent_query.hash(state);
    self.parents_filter.hash(state);
  }
}

impl HasIdentity for ToChildBlockJoinQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for ToChildBlockJoinQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

impl<S> FixedScore for ToChildBlockJoinScorer<S> {}
impl<S> DocIdSetIteratorExtensions for ToChildBlockJoinScorer<S> {}
impl<S> BitSetIteratorAccess for ToChildBlockJoinScorer<S> {}

impl<S: Scorer> ApproximationDISI for ToChildBlockJoinScorer<S> {
  fn approx_doc_id(&self) -> i32 {
    self.doc_id()
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    self.next_doc()
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.advance(target)
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.slow_advance(target)
  }
  fn approx_cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}

impl<S> ApproximationBitSetAccess for ToChildBlockJoinScorer<S> {
  fn approx_is_bit_iter(&self) -> bool {
    self.is_bit_iter()
  }
  fn approx_get(&self, index: usize) -> Result<bool> {
    self.get(index)
  }
  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.set_doc_id(doc)
  }
  fn approx_bit_set_length(&self) -> Result<usize> {
    self.bit_set_length()
  }
}

impl<S: Scorer> TwoPhaseIterator for ToChildBlockJoinScorer<S> {
  fn matches(&mut self) -> Result<bool> {
    Ok(true)
  }
  fn match_cost(&self) -> f32 {
    0.0
  }
}
