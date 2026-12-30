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
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::knn::knn_collector_manager::KnnCollectorManager;
use crate::core::search::knn::multi_leaf_knn_collector::MultiLeafKnnCollector;
use crate::core::search::knn_collector::KnnCollectorEnum;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::top_knn_collector::TopKnnCollector;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::hnsw::blocking_float_heap::BlockingFloatHeap;
/// Creates [`TopKnnCollector`] instances. If the searcher has more than one leaf,
/// share a [`BlockingFloatHeap`] of competitive scores even when the leaves are
/// searched sequentially.
pub struct TopKnnCollectorManager {
  // Number of nearest neighbors requested across leaves.
  k: usize,
  // Store the best scores across leaves in a shared heap only when there are multiple leaves.
  global_score_queue: Option<BlockingFloatHeap>,
}
impl TopKnnCollectorManager {
  pub fn new<IRC, SIM>(
    k: usize,
    index_searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<TopKnnCollectorManager>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let is_multi_segments = index_searcher.get_leaf_contexts()?.len() > 1;
    let global_score_queue = if is_multi_segments {
      Some(BlockingFloatHeap::new(k))
    } else {
      None
    };
    Ok(Self {
      k,
      global_score_queue,
    })
  }
}
impl KnnCollectorManager for TopKnnCollectorManager {
  type KnnCollector<'a>
    = KnnCollectorEnum<MultiLeafKnnCollector<'a, TopKnnCollector>, TopKnnCollector>
  where
    Self: 'a;
  /// Creates a [`TopKnnCollector`] with a budget of `visited_limit` node
  /// visits for this leaf. When the manager has a shared score queue,
  /// wrap the collector in a [`MultiLeafKnnCollector`] to share competitive
  /// similarities across leaves. The choice is independent of the leaf context.
  fn new_collector<LR>(
    &self,
    visited_limit: usize,
    _context: &LeafReaderContext<LR>,
  ) -> Result<Self::KnnCollector<'_>>
  where
    LR: LeafReader,
  {
    let top_knn_collector = TopKnnCollector::new(self.k, visited_limit)?;
    match self.global_score_queue {
      Some(ref global_score_queue) => Ok(KnnCollectorEnum::A(MultiLeafKnnCollector::new(
        self.k,
        global_score_queue,
        top_knn_collector,
      )?)),
      None => Ok(KnnCollectorEnum::B(top_knn_collector)),
    }
  }
}
