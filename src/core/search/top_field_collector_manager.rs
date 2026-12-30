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
use crate::core::search::field_comparator::FieldComparator;
use crate::core::search::field_doc::FieldDoc;
use crate::core::search::field_value_hit_queue::create;
use crate::core::search::max_score_accumulator::MaxScoreAccumulator;
use crate::core::search::sort::Sort;
use crate::core::search::top_docs;
use crate::core::search::top_docs_collector::TopDocsCollector;
use crate::core::search::top_field_collector::{PagingFieldCollector, SimpleFieldCollector};
use crate::core::search::top_field_docs::TopFieldDocs;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;

/// Creates field collectors for one search. Each collector counts its own hits.
/// When descending relevance is the primary key and pruning is enabled, a
/// shared `MaxScoreAccumulator` propagates competitive scores. Reduction merges
/// the ordered hits and their counts. Use a new manager for each search.
///
/// [`Self::new`] creates a first-page manager. For subsequent pages,
/// [`TopFieldCollectorManager::with_after`] stores the cursor and creates
/// [`PagingFieldCollector`]s.
pub struct TopFieldCollectorManager<A = ()> {
  sort: Arc<Sort>,
  num_hits: usize,
  after: A,
  total_hits_threshold: usize,
  min_score_acc: Option<Arc<MaxScoreAccumulator>>,
}

impl TopFieldCollectorManager {
  /// Creates a first-page manager for `sort`. Each collector reserves space for
  /// `num_hits` hits. The sort must have at least one criterion, `num_hits` must
  /// be positive and both size arguments must fit in `i32`.
  ///
  /// Each collector raises `total_hits_threshold` to at least `num_hits`. Once
  /// it exceeds this threshold, the count may be a lower bound. Check the
  /// returned relation. Use `i32::MAX as usize` for exhaustive counting, which
  /// can make the search slower.
  pub fn new<S>(sort: S, num_hits: usize, total_hits_threshold: usize) -> Result<Self>
  where
    S: Into<Arc<Sort>>,
  {
    if total_hits_threshold > i32::MAX as usize {
      return Err(LuceneError::illegal_argument(format!(
        "totalHitsThreshold must be <= i32::MAX, got {}",
        total_hits_threshold
      )));
    }

    if num_hits == 0 {
      return Err(LuceneError::illegal_argument(
        "numHits must be > 0; please use TotalHitCountCollector if you just need the total hit count",
      ));
    }

    if num_hits > i32::MAX as usize {
      return Err(LuceneError::illegal_argument(
        "numHits must be <= i32::MAX; please use TotalHitCountCollector if you just need the total hit count",
      ));
    }
    let sort = sort.into();
    if sort.get_sort().is_empty() {
      return Err(LuceneError::illegal_argument(
        "Sort must contain at least one field",
      ));
    }

    let min_score_acc = if total_hits_threshold != i32::MAX as usize {
      Some(Arc::new(MaxScoreAccumulator::new()))
    } else {
      None
    };

    Ok(Self {
      sort,
      num_hits,
      after: (),
      total_hits_threshold,
      min_score_acc,
    })
  }
}

impl TopFieldCollectorManager<Arc<FieldDoc>> {
  /// Creates a manager for up to `num_hits` hits following `after` in `sort`
  /// order. The cursor must contain one value for each sort criterion. Each
  /// paging collector reserves space for `num_hits` and uses the document ID
  /// to resolve ties at the cursor.
  ///
  /// The same size limits and counting rules as [`TopFieldCollectorManager::new`]
  /// apply. Hits at or before the cursor still contribute to the total.
  pub fn with_after<S>(
    sort: S,
    num_hits: usize,
    after: FieldDoc,
    total_hits_threshold: usize,
  ) -> Result<Self>
  where
    S: Into<Arc<Sort>>,
  {
    if total_hits_threshold > i32::MAX as usize {
      return Err(LuceneError::illegal_argument(format!(
        "totalHitsThreshold must be <= i32::MAX, got {}",
        total_hits_threshold
      )));
    }

    if num_hits == 0 {
      return Err(LuceneError::illegal_argument(
        "numHits must be > 0; please use TotalHitCountCollector if you just need the total hit count",
      ));
    }

    if num_hits > i32::MAX as usize {
      return Err(LuceneError::illegal_argument(
        "numHits must be <= i32::MAX; please use TotalHitCountCollector if you just need the total hit count",
      ));
    }
    let sort = sort.into();
    let sort_fields = sort.get_sort();
    if sort_fields.is_empty() {
      return Err(LuceneError::illegal_argument(
        "Sort must contain at least one field",
      ));
    }

    if after.fields.is_empty() {
      return Err(LuceneError::illegal_argument(
        "after.fields wasn't set; you must pass fillFields=true for the previous search",
      ));
    }

    if after.fields.len() != sort_fields.len() {
      return Err(LuceneError::illegal_argument(format!(
        "after.fields has {} values but sort has {}",
        after.fields.len(),
        sort_fields.len()
      )));
    }

    let min_score_acc = if total_hits_threshold != i32::MAX as usize {
      Some(Arc::new(MaxScoreAccumulator::new()))
    } else {
      None
    };

    Ok(Self {
      sort,
      num_hits,
      after: Arc::new(after),
      total_hits_threshold,
      min_score_acc,
    })
  }
}
impl CollectorManager for TopFieldCollectorManager {
  type C = SimpleFieldCollector;
  type T = TopFieldDocs;

  fn new_collector(&self) -> Result<Self::C> {
    let mut queue = create(self.sort.get_sort(), self.num_hits)?;

    // Inform a comparator that sort is based on a single field,
    // to enable optimizations for skipping over non-competitive documents.
    // Paging collectors don't use this since `after` adds an implicit doc-id sort.
    if queue.get_comparators().len() == 1 {
      let comparators = queue.get_comparators_mut();
      comparators[0].set_single_sort();
    }

    SimpleFieldCollector::new(
      Arc::clone(&self.sort),
      queue,
      self.num_hits,
      self.total_hits_threshold,
      self.min_score_acc.clone(),
    )
  }

  fn reduce(&self, mut collectors: Vec<Self::C>) -> Result<Self::T> {
    if collectors.len() == 1
      && let Some(mut collector) = collectors.pop()
    {
      // A single collector already has the final order and populated sort fields.
      return collector.top_docs();
    }
    let mut top_docs_list = Vec::with_capacity(collectors.len());
    for mut collector in collectors {
      let mut v = collector.top_docs()?;
      top_docs_list.push(std::mem::take(&mut v.base));
    }
    top_docs::merge_top_field_docs_with_start(&self.sort, 0, self.num_hits, top_docs_list)
  }
}

impl CollectorManager for TopFieldCollectorManager<Arc<FieldDoc>> {
  type C = PagingFieldCollector;
  type T = TopFieldDocs;

  fn new_collector(&self) -> Result<Self::C> {
    let queue = create(self.sort.get_sort(), self.num_hits)?;
    let after = Arc::clone(&self.after);

    if after.fields.is_empty() {
      return Err(LuceneError::illegal_argument(
        "`after.fields` wasn't set; you must pass fill_fields=true for the previous search",
      ));
    }

    if after.fields.len() != self.sort.get_sort().len() {
      return Err(LuceneError::illegal_argument(format!(
        "`after.fields` has {} values but sort has {}",
        after.fields.len(),
        self.sort.get_sort().len()
      )));
    }

    PagingFieldCollector::new(
      Arc::clone(&self.sort),
      queue,
      after,
      self.num_hits,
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
    let mut top_docs_list = Vec::with_capacity(collectors.len());
    for mut collector in collectors {
      let mut v = collector.top_docs()?;
      top_docs_list.push(std::mem::take(&mut v.base));
    }
    top_docs::merge_top_field_docs_with_start(&self.sort, 0, self.num_hits, top_docs_list)
  }
}
