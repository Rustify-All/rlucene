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
use crate::core::search::abstract_knn_collector::AbstractKnnCollector;
use crate::core::search::knn_collector::KnnCollector;
use crate::core::search::score_doc::ScoreDoc;
use crate::core::search::top_docs::TopDocs;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::hnsw::blocking_float_heap::BlockingFloatHeap;
use crate::core::util::hnsw::float_heap::FloatHeap;

/// Collects hits locally and shares competitive similarities across leaves.
/// The global heap contains scores. The local collector retains the document IDs.
pub struct MultiLeafKnnCollector<'a, A> {
  /// Bit mask applied to the visited count to decide when to share scores.
  pub(crate) interval: usize,
  /// Highest similarities reported by all leaves so far.
  pub(crate) global_similarity_queue: &'a BlockingFloatHeap,
  /// Local scores that cap how aggressively the shared threshold can prune this leaf.
  /// The heap holds at least one score, even with maximum greediness.
  pub(crate) non_competitive_queue: FloatHeap,
  /// Up to k best scores offered since the last update of the global heap.
  pub(crate) updates_queue: FloatHeap,
  pub(crate) updates_scratch: Box<[f32]>,
  pub(crate) k_results_collected: bool,
  pub(crate) cached_global_min_sim: f32,
  pub(crate) sub_collector: A,
}

impl<'a, A> MultiLeafKnnCollector<'a, A>
where
  A: AbstractKnnCollector,
{
  /// Fraction controlling local pruning, between zero and one inclusive.
  const DEFAULT_GREEDINESS: f32 = 0.9f32;
  const DEFAULT_INTERVAL: usize = 0xff;

  /// Wraps `sub_collector` for `k` neighbors using the shared similarity heap.
  /// Defaults to greediness 0.9 and a visited-count mask of `0xff`.
  pub fn new(
    k: usize,
    global_similarity_queue: &'a BlockingFloatHeap,
    sub_collector: A,
  ) -> Result<Self> {
    Self::with_params(
      k,
      Self::DEFAULT_GREEDINESS,
      Self::DEFAULT_INTERVAL,
      global_similarity_queue,
      sub_collector,
    )
  }

  /// Shares scores with `global_similarity_queue` while retaining hits in `sub_collector`.
  ///
  /// `greediness` ranges from zero to one. The local heap that limits pruning holds
  /// `max(1, round((1 - greediness) * k))` scores. `interval` must be nonzero. It is
  /// a bit mask, so `0xff` tests for multiples of 256 visited vectors.
  pub fn with_params(
    k: usize,
    greediness: f32,
    interval: usize,
    global_similarity_queue: &'a BlockingFloatHeap,
    sub_collector: A,
  ) -> Result<Self> {
    if greediness < 0.0 || greediness > 1.0 {
      return Err(LuceneError::illegal_argument("greediness must be in [0,1]"));
    }
    if interval == 0 {
      return Err(LuceneError::illegal_argument("interval must be positive"));
    }

    Ok(Self {
      interval,
      sub_collector,
      global_similarity_queue,
      non_competitive_queue: FloatHeap::new(std::cmp::max(
        1,
        ((1.0 - greediness) * k as f32).round() as usize,
      ))?,
      updates_queue: FloatHeap::new(k)?,
      updates_scratch: vec![0.0; k].into_boxed_slice(),
      k_results_collected: false,
      cached_global_min_sim: f32::NEG_INFINITY,
    })
  }
}

impl<A> KnnCollector for MultiLeafKnnCollector<'_, A>
where
  A: AbstractKnnCollector,
{
  fn early_terminated(&self) -> bool {
    AbstractKnnCollector::early_terminated(&self.sub_collector)
  }

  fn inc_visited_count(&mut self, count: usize) {
    AbstractKnnCollector::inc_visited_count(&mut self.sub_collector, count);
  }

  fn visited_count(&self) -> usize {
    AbstractKnnCollector::visited_count(&self.sub_collector)
  }

  fn visit_limit(&self) -> usize {
    AbstractKnnCollector::visit_limit(&self.sub_collector)
  }

  fn k(&self) -> usize {
    AbstractKnnCollector::k(&self.sub_collector)
  }

  fn collect(&mut self, doc_id: usize, similarity: f32) -> Result<bool> {
    let local_sim_updated = self.sub_collector.collect(doc_id, similarity)?;

    let first_k_results_collected =
      !self.k_results_collected && self.sub_collector.num_collected() == self.k();

    if first_k_results_collected {
      self.k_results_collected = true;
    }

    self.updates_queue.offer(similarity);
    let mut global_sim_updated = self.non_competitive_queue.offer(similarity);

    if self.k_results_collected {
      // Share scores as soon as the local collector fills, then when all visited
      // count bits selected by the mask are zero.
      if first_k_results_collected
        || (AbstractKnnCollector::visited_count(&self.sub_collector) & self.interval) == 0
      {
        // `BlockingFloatHeap::offer_array` requires ascending input. Poll `updates_queue`
        // into a buffer to obtain sorted scores (see GH#13462).
        let len = self.updates_queue.size();
        if len > 0 {
          for i in 0..len {
            self.updates_scratch[i] = self.updates_queue.poll()?;
          }
          debug_assert!(self.updates_queue.size() == 0);

          self.cached_global_min_sim = self
            .global_similarity_queue
            .offer_array(&self.updates_scratch, len);
          global_sim_updated = true;
        }
      }
    }

    Ok(local_sim_updated || global_sim_updated)
  }

  fn min_competitive_similarity(&self) -> Result<f32> {
    if !self.k_results_collected {
      return Ok(f32::NEG_INFINITY);
    }

    Ok(CoreHelper::max_f32(
      self.sub_collector.min_competitive_similarity()?,
      CoreHelper::min_f32(
        self.non_competitive_queue.peek(),
        self.cached_global_min_sim,
      ),
    ))
  }

  fn top_docs(&mut self) -> Result<TopDocs<ScoreDoc>> {
    self.sub_collector.top_docs()
  }
}
impl<A> std::fmt::Display for MultiLeafKnnCollector<'_, A>
where
  A: AbstractKnnCollector + std::fmt::Display,
{
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "MultiLeafKnnCollector[subCollector={}]",
      self.sub_collector
    )
  }
}
