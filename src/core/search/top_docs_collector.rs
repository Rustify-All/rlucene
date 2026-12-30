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
use crate::core::search::collector::Collector;
use crate::core::search::score_doc::{ScoreDoc, ScoreDocLike};
use crate::core::search::top_docs::{TopDocs, TopDocsLike};
use crate::core::search::total_hits::Relation::EqualTo;
use crate::core::search::total_hits::{Relation, TotalHits};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::priority_queue::{Compare, PriorityQueue};
use std::sync::LazyLock;
/// Shared empty score-sorted result with an exact hit count of zero.
pub static EMPTY_TOP_DOCS: LazyLock<TopDocs<ScoreDoc>> =
  LazyLock::new(|| TopDocs::new(TotalHits::new(0, EqualTo), vec![]));
/// Collects top hits and builds pages of results.
///
/// Implementations supply a priority queue, the hit count and its relation
/// to the true number of matches. Both queue accessors return references.
/// The default paging methods use the queue to discard lower-ranked hits
/// and extract the requested page. Collectors can customize how entries
/// become hits and how the page is packaged in the result type.
pub trait TopDocsCollector: Collector {
  /// The concrete priority-queue entry. The result type is provided by `TopDocsLike`.
  type Item: ScoreDocLike + Default + Into<<Self::TopDocsLike as TopDocsLike>::ScoreDocLike>;
  type Cmp: Compare<Self::Item>;
  type TopDocsLike: TopDocsLike;
  fn pq(&self) -> &PriorityQueue<Self::Item, Self::Cmp>;
  fn pq_mut(&mut self) -> &mut PriorityQueue<Self::Item, Self::Cmp>;
  /// Number of hits counted so far. See [`Self::get_total_hits_relation`].
  fn total_hits(&self) -> usize;
  /// Whether [`Self::total_hits`] is exact or a lower bound.
  fn get_total_hits_relation(&self) -> Relation;

  /// Pops `how_many` entries into the first `how_many` slots of `results`
  /// in best-first order. By default each entry converts directly to a hit.
  /// Field collectors also fill in the sort values for each hit.
  fn populate_results(
    &mut self,
    results: &mut [<Self::TopDocsLike as TopDocsLike>::ScoreDocLike],
    how_many: usize,
  ) -> Result<()> {
    let pq = self.pq_mut();
    debug_assert!(how_many <= pq.size());
    // The least competitive hit comes out first, so fill the result backwards.
    for i in (0..how_many).rev() {
      results[i] = pq.pop_unchecked()?.into()
    }
    Ok(())
  }
  /// Builds the collector's result for a page starting at rank `_start`.
  /// The paging method passes `None` for a zero limit or a start at or
  /// beyond the available hits, including an empty queue. It rejects
  /// negative arguments before calling this method.
  fn new_top_docs(
    &self,
    results: Option<Vec<<Self::TopDocsLike as TopDocsLike>::ScoreDocLike>>,
    _start: i32,
  ) -> Self::TopDocsLike
  where
    Self: Sized;
  /// Wraps a page in [`TopDocs`] with the collector's hit count and
  /// relation. For `None`, returns [`Self::empty_top_docs`] with zero hits.
  fn default_new_top_docs(
    &self,
    results: Option<Vec<<Self::TopDocsLike as TopDocsLike>::ScoreDocLike>>,
    _start: i32,
  ) -> TopDocs<<Self::TopDocsLike as TopDocsLike>::ScoreDocLike>
  where
    Self: Sized,
  {
    match results {
      None => Self::empty_top_docs(),
      Some(res) => TopDocs::new(
        TotalHits::new(self.total_hits(), self.get_total_hits_relation()),
        res,
      ),
    }
  }

  /// Returns the number of actual hits in the queue, excluding sentinels.
  fn top_docs_size(&self) -> usize {
    // A prefilled queue may still hold sentinels. Cap its size at the number of hits seen.
    let total = self.total_hits();
    let pq_size = self.pq().size();
    if total < pq_size { total } else { pq_size }
  }

  /// Returns the top docs that were collected by this collector.
  fn top_docs(&mut self) -> Result<Self::TopDocsLike>
  where
    Self: Sized,
  {
    // Request only real hits, even when the queue was prefilled with sentinels.
    let size = self.top_docs_size() as i32;
    self.top_docs_with_start_limit(0, size)
  }
  /// Returns the collected hits from zero-based rank `start` through the last
  /// real hit. A start beyond the hits yields an empty result. A negative start
  /// returns an error.
  ///
  /// A nonempty page removes its hits from the queue, leaving earlier ranks.
  /// For several pages, call [`Self::top_docs`] once and select the desired
  /// ranges from the returned hits.
  fn top_docs_with_start(&mut self, start: i32) -> Result<Self::TopDocsLike>
  where
    Self: Sized,
  {
    // Use the real hit count as the limit so the page cannot include sentinels.
    let size = self.top_docs_size() as i32;
    self.top_docs_with_start_limit(start, size)
  }
  /// Returns at most `how_many` hits starting at zero-based rank `start`.
  /// Clip the page to the available real hits. A start beyond the hits or a
  /// zero limit yields an empty page without popping entries. Negative
  /// arguments return an error.
  ///
  /// Reading a nonempty page discards worse entries and removes the page,
  /// leaving the first `start` hits. To read multiple pages, call [`Self::top_docs`]
  /// once and select ranges from the complete results.
  fn top_docs_with_start_limit(
    &mut self,
    start: i32,
    mut how_many: i32,
  ) -> Result<Self::TopDocsLike>
  where
    Self: Sized,
  {
    // Bound the requested range by the real hits in the queue, excluding sentinels.
    let size = self.top_docs_size() as i32;

    if how_many < 0 {
      return Err(LuceneError::illegal_argument(format!(
        "Number of hits requested must be greater than 0 but value was {}",
        how_many
      )));
    }

    if start < 0 {
      return Err(LuceneError::illegal_argument(format!(
        "Expected value of starting position is between 0 and {}, got {}",
        size, start
      )));
    }

    if start >= size || how_many == 0 {
      return Ok(self.new_top_docs(None, start));
    }

    // The start is valid. Clip the requested page to the remaining hits.
    how_many = std::cmp::min(size - start, how_many);

    let result_len = how_many as usize;
    let mut results = vec![Default::default(); result_len];

    let discard_count = self.pq().size() as i32 - start - how_many;
    let pq = self.pq_mut();
    for _ in 0..discard_count {
      pq.pop_unchecked()?;
    }

    // After discarding lower-ranked hits, pop just the requested page.
    self.populate_results(&mut results, result_len)?;

    Ok(self.new_top_docs(Some(results), start))
  }
  /// Builds an empty result with zero total hits.
  fn empty_top_docs() -> TopDocs<<Self::TopDocsLike as TopDocsLike>::ScoreDocLike>
  where
    Self: Sized,
  {
    TopDocs::new(TotalHits::new(0, Relation::EqualTo), vec![])
  }
}

/// Queue and hit-count state shared by top document collectors.
pub struct TopDocsCollectorBase<T, C> {
  /// The total number of documents that the collector encountered.
  pub(crate) total_hits: usize,
  /// Holds the top hits under the supplied comparator, with the least
  /// competitive retained hit at the root. A score queue keeps the highest
  /// scores, while field queues order hits by their sort keys.
  pub(crate) pq: PriorityQueue<T, C>,
  /// Whether `total_hits` is exact or a lower bound.
  pub(crate) total_hits_relation: Relation,
}
impl<T, C> TopDocsCollectorBase<T, C> {
  /// Starts with the supplied queue and an exact count of zero hits.
  pub fn new(pq: PriorityQueue<T, C>) -> Self {
    Self {
      total_hits: 0,
      pq,
      total_hits_relation: Relation::EqualTo,
    }
  }
}
