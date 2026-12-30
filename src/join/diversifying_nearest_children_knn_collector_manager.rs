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
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::knn::multi_leaf_knn_collector::MultiLeafKnnCollector;
use crate::core::search::knn_collector::KnnCollector;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::bit_set::{BitSet, BitSetEnum2};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::hnsw::blocking_float_heap::BlockingFloatHeap;
use crate::join::diversifying_nearest_children_knn_collector::DiversifyingNearestChildrenKnnCollector;
use crate::join::{BitSetProducer, QueryBitSetProducer};

/// Creates a [`DiversifyingNearestChildrenKnnCollector`] for each leaf.
pub struct DiversifyingNearestChildrenKnnCollectorManager<'a> {
  // The number of docs to collect.
  k: usize,
  // Filter identifying the parent documents.
  parents_filter: Option<&'a QueryBitSetProducer>,
  global_score_queue: Option<BlockingFloatHeap>,
}

impl<'a> DiversifyingNearestChildrenKnnCollectorManager<'a> {
  /// Creates a manager that collects the top `k` vectors across the searcher's leaves.
  pub fn new<IRC, SIM>(
    k: usize,
    parents_filter: Option<&'a QueryBitSetProducer>,
    index_searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self>
  where
    IRC: IndexReaderContext,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    // Share competitive scores across leaves only when the search spans multiple leaves.
    let global_score_queue = if index_searcher.get_leaf_contexts()?.len() > 1 {
      Some(BlockingFloatHeap::new(k))
    } else {
      None
    };
    Ok(Self {
      k,
      parents_filter,
      global_score_queue,
    })
  }

  /// Visits a new collector with a limit of `visited_limit` nodes for this leaf.
  /// A missing filter is an error. If the filter finds no parents in this leaf,
  /// returns `Ok(None)` without invoking the visitor.
  pub fn new_collector<IRC, SIM, V>(
    &self,
    visited_limit: usize,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
    visitor: V,
  ) -> Result<Option<V::Output>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
    V: KnnCollectorVisitor,
  {
    let parents_filter = self
      .parents_filter
      .ok_or_else(|| LuceneError::illegal_state("parentsFilter is null"))?;
    let Some(parent_bit_set) = parents_filter.get_bit_set(context, searcher)? else {
      return Ok(None);
    };
    // Keep the shared bit set alive while the visitor borrows its concrete type.
    let result = match parent_bit_set.as_ref() {
      BitSetEnum2::A(bits) => self.visit_collector(visited_limit, bits, visitor)?,
      BitSetEnum2::B(bits) => self.visit_collector(visited_limit, bits, visitor)?,
    };
    Ok(Some(result))
  }

  fn visit_collector<B: BitSet, V: KnnCollectorVisitor>(
    &self,
    visited_limit: usize,
    parent_bit_set: &B,
    visitor: V,
  ) -> Result<V::Output> {
    let collector = || {
      DiversifyingNearestChildrenKnnCollector::<B, &B>::with_parent_bit_set(
        self.k,
        visited_limit,
        parent_bit_set,
      )
    };
    let Some(global_score_queue) = &self.global_score_queue else {
      return visitor.visit(collector()?);
    };
    visitor.visit(MultiLeafKnnCollector::new(
      self.k,
      global_score_queue,
      collector()?,
    )?)
  }
}

/// Runs the leaf search with the concrete collector selected by the manager.
pub trait KnnCollectorVisitor {
  type Output;

  fn visit<C: KnnCollector>(self, collector: C) -> Result<Self::Output>;
}
