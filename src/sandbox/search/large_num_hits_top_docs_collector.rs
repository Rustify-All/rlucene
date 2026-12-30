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
use crate::core::search::collector::Collector;
use crate::core::search::hit_queue::{self, HitQueueComparator};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_doc::ScoreDoc;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::top_docs::TopDocs;
use crate::core::search::top_docs_collector::EMPTY_TOP_DOCS;
use crate::core::search::total_hits::{Relation, TotalHits};
use crate::core::search::weight::Weight;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::priority_queue::PriorityQueue;
use std::fmt::{Display, Formatter};

/// Collector optimized for a large number of hits.
///
/// The collector maintains a vector of hits until it accumulates the requested
/// number of hits. After that, it builds a priority queue and starts filtering
/// further hits based on the minimum competitive score.
pub struct LargeNumHitsTopDocsCollector {
  requested_hit_count: usize,
  hits: Option<Vec<ScoreDoc>>,
  // Expose the queue within the crate for tests.
  pub(crate) pq: Option<PriorityQueue<ScoreDoc, HitQueueComparator>>,
  pub(crate) total_hits: usize,
}

impl LargeNumHitsTopDocsCollector {
  pub fn new(requested_hit_count: usize) -> Self {
    Self {
      requested_hit_count,
      hits: Some(Vec::new()),
      pq: None,
      total_hits: 0,
    }
  }

  /// Retrieves `how_many` hits in best-first order. The count must be
  /// positive and no greater than the total number of hits seen. When the
  /// queue is in use, request at most the number of entries still in it.
  /// Retrieval removes those entries.
  pub fn top_docs_with_how_many(&mut self, how_many: usize) -> Result<TopDocs<ScoreDoc>> {
    if how_many == 0 || how_many > self.total_hits {
      return Err(LuceneError::illegal_argument(
        "Incorrect number of hits requested",
      ));
    }

    // Retrieve the requested hits from either the vector or the priority queue.
    let results = self.populate_results(how_many)?;

    Ok(self.new_top_docs(Some(results)))
  }
  /// Sorts the vector by descending score, breaking ties by increasing
  /// document ID, and copies its leading hits. Once the vector has been
  /// converted to a queue, pop the least competitive hits and fill the
  /// result backwards. A partial request on this path consumes the
  /// lowest-ranked entries still in the queue.
  fn populate_results(&mut self, how_many: usize) -> Result<Vec<ScoreDoc>> {
    if let Some(pq) = &mut self.pq {
      debug_assert!(self.total_hits > self.requested_hit_count);
      let mut results = vec![ScoreDoc::default(); how_many];
      for i in (0..how_many).rev() {
        results[i] = pq.pop_unchecked()?;
      }
      return Ok(results);
    }

    // The number of collected hits is at most `requested_hit_count`.
    debug_assert!(self.total_hits <= self.requested_hit_count);
    let hits = self
      .hits
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("hits list has already been converted to a PQ"))?;
    hits.sort_by(|a, b| CoreHelper::compare_f32(b.score, a.score).then_with(|| a.doc.cmp(&b.doc)));

    Ok(hits[..how_many].to_vec())
  }

  /// Wraps the supplied hits in [`TopDocs`] with the exact total hit count.
  /// For `None`, returns an empty result with zero hits. The public paging
  /// method passes `Some` after validating the requested count.
  fn new_top_docs(&self, results: Option<Vec<ScoreDoc>>) -> TopDocs<ScoreDoc> {
    match results {
      None => EMPTY_TOP_DOCS.clone(),
      Some(results) => TopDocs::new(TotalHits::new(self.total_hits, Relation::EqualTo), results),
    }
  }

  /// Requests as many hits as were collected, capped at the configured
  /// limit. Returns an error if this count is zero.
  pub fn top_docs(&mut self) -> Result<TopDocs<ScoreDoc>> {
    self.top_docs_with_how_many(std::cmp::min(self.total_hits, self.requested_hit_count))
  }
}

impl Collector for LargeNumHitsTopDocsCollector {
  type LeafCollector<'a, IRC>
    = LargeNumHitsTopDocsLeafCollector<'a>
  where
    Self: 'a,
    IRC: IndexReaderContext + 'a;

  fn get_leaf_collector<'a, W, IRC, SIM>(
    &'a mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _weight: Option<&W>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::LeafCollector<'a, IRC>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(LargeNumHitsTopDocsLeafCollector::new(
      self,
      context.doc_base,
    ))
  }

  // Always use ScoreMode::Complete because this collector targets large hit counts.
  fn score_mode(&self) -> ScoreMode {
    ScoreMode::Complete
  }
}

pub struct LargeNumHitsTopDocsLeafCollector<'a> {
  base: &'a mut LargeNumHitsTopDocsCollector,
  doc_base: i32,
}

impl<'a> LargeNumHitsTopDocsLeafCollector<'a> {
  fn new(base: &'a mut LargeNumHitsTopDocsCollector, doc_base: usize) -> Self {
    Self {
      base,
      doc_base: doc_base as i32,
    }
  }
}

impl Display for LargeNumHitsTopDocsLeafCollector<'_> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

impl LeafCollector for LargeNumHitsTopDocsLeafCollector<'_> {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    let score = scorer.score()?;

    // This collector relies on scorers producing non-negative values.
    debug_assert!(score >= 0.0); // NOTE: false for NaN

    if self.base.total_hits < self.base.requested_hit_count {
      self
        .base
        .hits
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("hits list has already been converted to a PQ"))?
        .push(ScoreDoc::new(doc + self.doc_base, score));
      self.base.total_hits += 1;
      return Ok(());
    } else if self.base.total_hits == self.base.requested_hit_count {
      // Convert the list to a priority queue.

      // We should get here only when priority queue has not been built.
      debug_assert!(self.base.pq.is_none());
      let mut pq = hit_queue::new(self.base.requested_hit_count, false)?;
      if let Some(hits) = self.base.hits.take() {
        for score_doc in hits {
          pq.add(score_doc)?;
        }
      }
      self.base.pq = Some(pq);
    }

    let pq = self
      .base
      .pq
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("priority queue has not been built"))?;
    let pq_top_score = pq
      .top()
      .ok_or_else(|| LuceneError::illegal_state("priority queue is empty"))?
      .score;

    if score > pq_top_score {
      let pq_top = pq
        .top_mut()
        .ok_or_else(|| LuceneError::illegal_state("priority queue is empty"))?;
      pq_top.doc = doc + self.doc_base;
      pq_top.score = score;
      pq.update_top()?;
    }
    self.base.total_hits += 1;
    Ok(())
  }
}
