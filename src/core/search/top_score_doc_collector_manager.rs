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
use crate::core::search::max_score_accumulator::MaxScoreAccumulator;
use crate::core::search::score_doc::ScoreDoc;
use crate::core::search::top_docs::{self, TopDocs};
use crate::core::search::top_docs_collector::TopDocsCollector;
use crate::core::search::top_score_doc_collector::TopScoreDocCollector;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;

/// Creates top-score collectors for one search. Each collector has its own
/// queue and hit count. A shared `MaxScoreAccumulator` propagates competitive
/// scores when pruning is enabled. Reduction combines the counts and ranked
/// hits. Create a new manager for each search.
///
/// [`Self::new`] omits per-document cursor checks for the first page.
/// [`Self::with_after`] supports an optional cursor.
pub struct TopScoreDocCollectorManager<const CHECK_AFTER: bool = true> {
  num_hits: usize,
  after: Option<ScoreDoc>,
  total_hits_threshold: usize,
  min_score_acc: Option<Arc<MaxScoreAccumulator>>,
}
impl TopScoreDocCollectorManager {
  /// Collects up to `num_hits` hits following the optional `after` cursor. Each
  /// collector starts with `num_hits` sentinel hits. Matching documents before
  /// or at the cursor count toward the total but cannot enter the page.
  ///
  /// Both sizes must fit in `i32`. The manager raises `total_hits_threshold` to at
  /// least `num_hits`. Each collector can start pruning after exceeding this count
  /// or receiving a competitive threshold from another collector. Check the
  /// returned hit-count relation to distinguish an exact count from a lower bound.
  /// Use `i32::MAX as usize` to count exhaustively at a potential performance cost.
  pub fn with_after(
    num_hits: usize,
    after: Option<ScoreDoc>,
    total_hits_threshold: usize,
  ) -> Result<Self> {
    if total_hits_threshold > i32::MAX as usize {
      return Err(LuceneError::illegal_argument(format!(
        "totalHitsThreshold must be < i32::MAX, got {}",
        total_hits_threshold
      )));
    }

    if num_hits > i32::MAX as usize {
      return Err(LuceneError::illegal_argument(
        "numHits must be > i32::MAX; please use TotalHitCountCollectorManager \
                 if you just need the total hit count",
      ));
    }

    let total_hits_threshold = std::cmp::max(total_hits_threshold, num_hits);

    let min_score_acc = if total_hits_threshold != i32::MAX as usize {
      Some(Arc::new(MaxScoreAccumulator::new()))
    } else {
      None
    };

    Ok(Self {
      num_hits,
      after,
      total_hits_threshold,
      min_score_acc,
    })
  }
  /// Creates a first-page manager without a pagination cursor. Each collector
  /// prefills a queue of `num_hits` entries. The size limits and hit-count rules
  /// of [`Self::with_after`] apply, including the option to request exhaustive
  /// counting with `i32::MAX as usize`.
  pub fn new(
    num_hits: usize,
    total_hits_threshold: usize,
  ) -> Result<TopScoreDocCollectorManager<false>> {
    let manager = Self::with_after(num_hits, None, total_hits_threshold)?;
    Ok(TopScoreDocCollectorManager {
      num_hits: manager.num_hits,
      after: manager.after,
      total_hits_threshold: manager.total_hits_threshold,
      min_score_acc: manager.min_score_acc,
    })
  }
}
impl<const CHECK_AFTER: bool> CollectorManager for TopScoreDocCollectorManager<CHECK_AFTER> {
  type C = TopScoreDocCollector<CHECK_AFTER>;
  type T = TopDocs<ScoreDoc>;

  fn new_collector(&self) -> Result<Self::C> {
    TopScoreDocCollector::<CHECK_AFTER>::new(
      self.num_hits,
      self.after.clone(),
      self.total_hits_threshold,
      self.min_score_acc.clone(),
    )
  }

  fn reduce(&self, mut collectors: Vec<Self::C>) -> Result<Self::T> {
    if collectors.len() == 1
      && let Some(mut collector) = collectors.pop()
    {
      return collector.top_docs();
    }
    let len = collectors.len();
    let mut top_docs = Vec::with_capacity(len);

    for mut collector in collectors {
      top_docs.push(collector.top_docs()?);
    }
    top_docs::merge_top_docs_with_start(0, self.num_hits, top_docs)
  }
}
