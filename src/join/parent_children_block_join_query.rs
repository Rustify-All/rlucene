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
use crate::core::index::reader_util::ReaderUtil;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, NO_MORE_DOCS,
};
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{
  IntoBoxQuery, Query, QueryBase, QueryRef, QueryWeight, QueryWeightSsScorer,
};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::bit_set::BitSet;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::join::{BitSetProducer, QueryBitSetProducer};
use std::hash::{Hash, Hasher};

/// Returns all matching child documents for a specific parent document indexed
/// together in the same block. The child query determines which children match.
#[derive(Clone, Debug)]
pub struct ParentChildrenBlockJoinQuery {
  parent_filter: Box<QueryBitSetProducer>,
  child_query: Box<Query>,
  parent_doc_id: i32,
  id: Identity,
}

impl ParentChildrenBlockJoinQuery {
  /// Creates a query for the children of the parent with top-level ID `parent_doc_id`.
  /// `parent_filter` identifies parent documents, and `child_query` selects the children.
  pub fn new<Q: IntoBoxQuery>(
    parent_filter: QueryBitSetProducer,
    child_query: Q,
    parent_doc_id: i32,
  ) -> Self {
    Self {
      parent_filter: Box::new(parent_filter),
      child_query: child_query.into_box_query(),
      parent_doc_id,
      id: Identity::new(),
    }
  }
}

impl PartialEq for ParentChildrenBlockJoinQuery {
  fn eq(&self, other: &Self) -> bool {
    self.parent_filter == other.parent_filter
      && self.child_query == other.child_query
      && self.parent_doc_id == other.parent_doc_id
  }
}

impl Eq for ParentChildrenBlockJoinQuery {}

impl Hash for ParentChildrenBlockJoinQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    std::any::type_name::<Self>().hash(state);
    self.parent_filter.hash(state);
    self.child_query.hash(state);
    self.parent_doc_id.hash(state);
  }
}

impl QueryBase for ParentChildrenBlockJoinQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> =
    ParentChildrenBlockJoinWeight<IRC, SIM>;

  fn to_string(&self, _field: &str) -> Result<String> {
    Ok(format!(
      "ParentChildrenBlockJoinQuery ({})",
      self.child_query.to_string("")?
    ))
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    visitor.visit_leaf(self.into())
  }

  fn rewrite<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    index_searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Query>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    if let Some(child_rewrite) = self.child_query.rewrite(index_searcher)?
      && child_rewrite.identity() != self.child_query.identity()
    {
      Ok(Some(
        Self::new(
          self.parent_filter.as_ref().clone(),
          child_rewrite,
          self.parent_doc_id,
        )
        .into(),
      ))
    } else {
      Ok(None)
    }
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
    let child_weight = self
      .child_query
      .as_ref()
      .clone()
      .create_weight(searcher, score_mode, boost)?;
    let reader_index =
      ReaderUtil::sub_index_with_leaves(self.parent_doc_id, searcher.get_leaf_contexts()?);
    Ok(ParentChildrenBlockJoinWeight {
      query: self,
      child_weight,
      reader_index,
    })
  }
}

impl HasIdentity for ParentChildrenBlockJoinQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for ParentChildrenBlockJoinQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

pub struct ParentChildrenBlockJoinWeight<IRC: IndexReaderContext + 'static, SIM: Similarity> {
  query: ParentChildrenBlockJoinQuery,
  child_weight: QueryWeight<IRC, SIM>,
  reader_index: usize,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for ParentChildrenBlockJoinWeight<IRC, SIM>
{
  fn explain(
    &self,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _doc: i32,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation> {
    Ok(Explanation::no_match_no_details(
      "Not implemented, use ToParentBlockJoinQuery explain why a document matched".to_owned(),
    ))
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }

  type ScorerSupplier =
    DefaultScorerSupplier<ParentChildrenBlockJoinScorer<QueryWeightSsScorer<IRC, SIM>>>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    // Child docs only reside in a single segment, so no need to evaluate all segments.
    if context.ord != self.reader_index {
      return Ok(None);
    }

    let local_parent_doc_id = self.query.parent_doc_id - context.doc_base as i32;
    // Child docs are stored before the parent, so a parent with doc ID 0
    // cannot have any child docs.
    if local_parent_doc_id == 0 {
      return Ok(None);
    }

    let parents = self
      .query
      .parent_filter
      .get_bit_set(context, searcher)?
      .ok_or_else(|| LuceneError::illegal_state("Missing parent bit set"))?;
    let first_child_doc_id = parents
      .prev_set_bit((local_parent_doc_id - 1) as usize)
      .map_or(0, |previous| previous as i32 + 1);
    // A parent doc doesn't have child docs, so we can early exit here.
    if first_child_doc_id == local_parent_doc_id {
      return Ok(None);
    }

    let Some(children_scorer) = self.child_weight.scorer(context, searcher)? else {
      return Ok(None);
    };
    let scorer = ParentChildrenBlockJoinScorer {
      children_scorer,
      first_child_doc_id,
      local_parent_doc_id,
      doc: -1,
    };
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> SegmentCacheable<IRC>
  for ParentChildrenBlockJoinWeight<IRC, SIM>
{
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false) // TODO delegate to BitSetProducer?
  }
}

// The child scorer is also its exact iterator. Keep a separate doc ID for the
// bounded iterator since it may finish before the child scorer does.
pub struct ParentChildrenBlockJoinScorer<S> {
  children_scorer: S,
  first_child_doc_id: i32,
  local_parent_doc_id: i32,
  doc: i32,
}

impl<S: Scorer> DocIdSetIterator for ParentChildrenBlockJoinScorer<S> {
  fn doc_id(&self) -> i32 {
    self.doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.advance(self.doc + 1)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    let target = self.first_child_doc_id.max(target);
    if target >= self.local_parent_doc_id {
      // We're outside the child nested scope, so it is done.
      self.doc = NO_MORE_DOCS;
    } else {
      let advanced = self.children_scorer.advance(target)?;
      if advanced >= self.local_parent_doc_id {
        // We're outside the child nested scope, so it is done.
        self.doc = NO_MORE_DOCS;
      } else {
        self.doc = advanced;
      }
    }
    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok(
      DocIdSetIterator::cost(&self.children_scorer)?.min(i64::from(
        self.local_parent_doc_id - self.first_child_doc_id,
      )),
    )
  }
}

impl<S> DocIdSetIteratorExtensions for ParentChildrenBlockJoinScorer<S> {}
impl<S> BitSetIteratorAccess for ParentChildrenBlockJoinScorer<S> {}

impl<S: Scorer> Scorable for ParentChildrenBlockJoinScorer<S> {
  type Child<'a>
    = DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    self.children_scorer.score()
  }

  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}

impl<S> FixedScore for ParentChildrenBlockJoinScorer<S> {}

impl<S: Scorer> Scorer for ParentChildrenBlockJoinScorer<S> {
  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.doc_id())
  }

  fn get_max_score(&mut self, _up_to: i32) -> Result<f32> {
    Ok(f32::INFINITY)
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    TwoPhaseState::No
  }
}

impl<S: Scorer> ApproximationDISI for ParentChildrenBlockJoinScorer<S> {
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

impl<S> ApproximationBitSetAccess for ParentChildrenBlockJoinScorer<S> {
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

impl<S: Scorer> TwoPhaseIterator for ParentChildrenBlockJoinScorer<S> {
  fn matches(&mut self) -> Result<bool> {
    Ok(true)
  }
  fn match_cost(&self) -> f32 {
    0.0
  }
}
