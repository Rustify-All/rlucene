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
use crate::core::search::collector_manager::CollectorManager;
use crate::core::search::index_searcher::LeafSlice;
use crate::core::search::total_hit_count_collector::{EarlyTerminatedMap, TotalHitCountCollector};
use parking_lot::Mutex;
use std::sync::Arc;

/// Runs [`TotalHitCountCollector`]s in parallel, for example alongside other
/// collectors in a [`MultiCollectorManager`](crate::core::search::multi_collector_manager::MultiCollectorManager).
/// When only the count is needed, [`IndexSearcher::count`](crate::core::search::index_searcher::IndexSearcher::count)
/// can also exploit shortcuts based on index statistics.
pub struct TotalHitCountCollectorManager {
  /// Present when the slices split at least one leaf. Collectors share one
  /// decision per leaf. The first partition either accounts for the whole leaf
  /// and signals early termination, or selects per-document counting for every
  /// partition. Rechecking the query cache for a later partition could return
  /// the count of the entire leaf and double-count earlier matches.
  early_terminated_map: Option<Arc<Mutex<EarlyTerminatedMap>>>,
}
impl TotalHitCountCollectorManager {
  /// Examines the slices from [`IndexSearcher::get_slices`](crate::core::search::index_searcher::IndexSearcher::get_slices).
  /// Allocate shared state only if a partition covers less than a full leaf.
  pub fn new(leaf_slices: &[LeafSlice]) -> Self {
    let early_terminated_map = Self::has_segment_partitions(leaf_slices)
      .then(|| Arc::new(Mutex::new(EarlyTerminatedMap::new())));
    Self {
      early_terminated_map,
    }
  }
  fn has_segment_partitions(leaf_slices: &[LeafSlice]) -> bool {
    for slice in leaf_slices {
      for partition in &slice.partitions {
        if partition.min_doc_id > 0 || partition.max_doc_id < partition.ctx_max_doc {
          return true;
        }
      }
    }
    false
  }
}
impl CollectorManager for TotalHitCountCollectorManager {
  type C = TotalHitCountCollector;
  type T = i32;

  fn new_collector(&self) -> crate::core::util::error::lucene_error::Result<Self::C> {
    if let Some(early_terminated_map) = &self.early_terminated_map {
      return Ok(TotalHitCountCollector::new_leaf_partition_aware(
        early_terminated_map.clone(),
      ));
    }
    Ok(TotalHitCountCollector::new())
  }

  fn reduce(
    &self,
    collectors: Vec<Self::C>,
  ) -> crate::core::util::error::lucene_error::Result<Self::T> {
    // Clear the per-leaf decisions so a later search can reuse this manager.

    if let Some(early_terminated_map) = &self.early_terminated_map {
      early_terminated_map.lock().clear();
    }
    let mut total_hits = 0;
    for collector in collectors {
      total_hits += collector.get_total_hits();
    }
    Ok(total_hits)
  }
}
