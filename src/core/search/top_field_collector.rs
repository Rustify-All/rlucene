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
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::reader_util::ReaderUtil;
use crate::core::search::collector::Collector;
use crate::core::search::comparators::long_comparator::{LongComparator, LongLeafComparator};
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_stream::DocIdStream;
use crate::core::search::dummy::dummy_leaf_collector::DummyLeafCollector;
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::field_comparator::{
  FieldComparator, FieldComparatorEnum, FieldComparatorValue,
};
use crate::core::search::field_doc::FieldDoc;
use crate::core::search::field_value_hit_queue::{
  Entry, FieldValueHitQueueComparator, TopFieldScoreDoc,
};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::{LeafCollector, LeafCollectorEnum2, collect_doc_stream};
use crate::core::search::leaf_field_comparator::{
  LeafFieldComparator, LeafFieldComparatorDocIdSetIteratorRef, LeafFieldComparatorEnum,
};
use crate::core::search::max_score_accumulator::MaxScoreAccumulator;
use crate::core::search::multi_leaf_field_comparator::MultiLeafFieldComparator;
use crate::core::search::query::IntoQuery;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_caching_wrapping_scorer::ScoreCachingWrappingLeafCollector;
use crate::core::search::score_doc::{ScoreDoc, ScoreDocLike};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::SortField;
use crate::core::search::sort_field_enum::SortFieldEnum;
use crate::core::search::top_docs_collector::{TopDocsCollector, TopDocsCollectorBase};
use crate::core::search::top_field_docs::TopFieldDocs;
use crate::core::search::total_hits::{Relation, TotalHits};
use crate::core::search::weight::Weight;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::priority_queue::{CompareEnum2, PriorityQueue, add_by, down_heap_by};
use crate::core::util::{CoreHelper, TryIntoInt};
use crate::join::to_parent_block_join_sort_field::BlockJoinComparator;
use smallvec::SmallVec;
use std::fmt::{Display, Formatter};
use std::sync::Arc;
use std::vec;

/// Shared queue and counting state for hits ordered by field comparators.
/// Use [`TopFieldCollectorManager`](crate::core::search::top_field_collector_manager::TopFieldCollectorManager)
/// to create simple or paging collectors for an [`IndexSearcher`]. Those
/// collectors handle leaf changes and attach sort fields to the results.
pub struct TopFieldCollector {
  base: TopDocsCollectorBase<Entry, FieldValueHitQueueComparator>,
  num_hits: usize,
  total_hits_threshold: usize,
  can_set_min_score: bool,
  // Cached early-termination decision. A leading ascending document ID or
  // a search sort matching a prefix of the index sort allows early termination.
  search_sort_part_of_index_sort: Option<bool>,
  // Share the highest minimum competitive score reported by collectors across leaves.
  min_score_acc: Option<Arc<MaxScoreAccumulator>>,
  // Last local threshold sent to the current scorer.
  min_competitive_score: f32,
  #[allow(dead_code)]
  num_comparators: usize,
  // TODO: Prefilling with entries worse than any real hit could avoid testing this on each
  // insert.
  queue_full: bool,
  doc_base: i32,
  needs_scores: bool,
  score_mode: ScoreMode,
}
impl TopFieldCollector {
  pub fn new(
    pq: PriorityQueue<Entry, FieldValueHitQueueComparator>,
    num_hits: usize,
    total_hits_threshold: usize,
    needs_scores: bool,
    min_score_acc: Option<Arc<MaxScoreAccumulator>>,
  ) -> Result<Self> {
    let total_hits_threshold = std::cmp::max(total_hits_threshold, num_hits);
    let num_comparators = pq.get_comparators().len();

    let first_comparator = &pq.get_comparators()[0];
    let reverse_mul = pq.get_reverse_mul()[0];

    let (score_mode, can_set_min_score) = if matches!(first_comparator, FieldComparatorEnum::Relevance(_))
                && reverse_mul == 1// if the natural sort is preserved (sort by descending relevance)
                && total_hits_threshold != i32::MAX as usize
    {
      (ScoreMode::TopScores, true)
    } else {
      let can_set_min_score = false;
      let score_mode = if total_hits_threshold != i32::MAX as usize {
        if needs_scores {
          ScoreMode::TopDocsWithScores
        } else {
          ScoreMode::TopDocs
        }
      } else if needs_scores {
        ScoreMode::Complete
      } else {
        ScoreMode::CompleteNoScores
      };
      (score_mode, can_set_min_score)
    };

    let base = TopDocsCollectorBase::new(pq);
    Ok(Self {
      base,
      num_hits,
      total_hits_threshold,
      can_set_min_score,
      search_sort_part_of_index_sort: None,
      min_score_acc,
      min_competitive_score: 0.0,
      num_comparators,
      queue_full: false,
      doc_base: 0,
      needs_scores,
      score_mode,
    })
  }

  fn increment_total_hits(&mut self) -> usize {
    self.base.total_hits += 1;
    debug_assert!(self.base.total_hits <= i32::MAX as usize);
    self.base.total_hits
  }

  fn comparators_mut(&mut self) -> &mut [FieldComparatorEnum] {
    self.pq_mut().get_comparators_mut()
  }

  fn total_hits_relation(&self) -> Relation {
    self.base.total_hits_relation
  }

  fn set_total_hits_relation(&mut self, relation: Relation) {
    self.base.total_hits_relation = relation;
  }

  pub(crate) fn update_global_min_competitive_score<S>(&mut self, scorer: &mut S) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    match &self.min_score_acc {
      Some(acc) if self.can_set_min_score => {
        // Another collector can publish a threshold after filling its queue and
        // exceeding its exact-count threshold. Use it even if this collector has
        // yet to meet those conditions locally.
        let max_min_score = acc.get_raw();

        if max_min_score != i64::MIN {
          let score = MaxScoreAccumulator::to_score(max_min_score);
          if score > self.min_competitive_score {
            scorer.set_min_competitive_score(score)?;
            self.min_competitive_score = score;
            self.base.total_hits_relation = Relation::GreaterThanOrEqualTo;
          }
        }
        Ok(())
      },
      _ => Ok(()),
    }
  }

  #[inline(always)]
  pub(crate) fn update_min_competitive_score<S>(&mut self, scorer: &mut S) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    if self.can_set_min_score && self.queue_full && self.base.total_hits > self.total_hits_threshold
    {
      let bottom = self.bottom()?;

      let first_comparator = &self.base.pq.get_comparators()[0];
      let min_score = first_comparator
        .value(bottom.slot)
        .and_then(FieldComparatorValue::into_f32)
        .ok_or_else(|| LuceneError::illegal_state("first comparator is not a float"))?;

      if min_score > self.min_competitive_score {
        scorer.set_min_competitive_score(min_score)?;
        self.min_competitive_score = min_score;
        self.base.total_hits_relation = Relation::GreaterThanOrEqualTo;

        if let Some(acc) = &self.min_score_acc {
          acc.accumulate(self.doc_base, min_score);
        }
      }
    }
    Ok(())
  }
  pub(crate) fn add(&mut self, slot: usize, doc: i32) -> Result<()> {
    let global_doc = doc + self.doc_base;
    self.pq_mut().add(Entry::new(slot, global_doc))?;

    // The final slot fills the queue. Slots count all hits for a simple
    // collector and only hits after the cursor for a paging collector.
    debug_assert!(slot < self.num_hits);

    self.queue_full = slot == self.num_hits - 1;
    Ok(())
  }
  #[inline(always)]
  pub(crate) fn update_bottom(&mut self) -> Result<usize> {
    let pq = self.pq_mut();
    let size = pq.size();
    if let CompareEnum2::A(one) = &pq.compare
      && let [comparator] = one.one_comparator.as_ref()
      && let [reverse] = one.one_reverse_mul.as_ref()
      && let Some(active) = pq.heap.get_mut(..=size)
    {
      macro_rules! sift {
        ($comparator:expr, |$cmp:ident| $directed:expr) => {
          down_heap_by(active, size, 1, |a: &Entry, b: &Entry| {
            debug_assert_ne!(a.slot, b.slot);
            let $cmp = $comparator.compare(a.slot, b.slot);
            let comparison = $directed;
            Ok(if comparison != 0 {
              comparison > 0
            } else {
              a.base.doc > b.base.doc
            })
          })?
        };
      }
      macro_rules! update {
        ($comparator:expr) => {
          match *reverse {
            1 => sift!($comparator, |cmp| cmp),
            -1 => sift!($comparator, |cmp| -cmp),
            direction => sift!($comparator, |cmp| direction * cmp),
          }
        };
      }
      match comparator {
        FieldComparatorEnum::Relevance(cmp) => update!(cmp),
        FieldComparatorEnum::Doc(cmp) => update!(cmp),
        FieldComparatorEnum::Double(cmp) => update!(cmp),
        FieldComparatorEnum::Feature(cmp) => update!(cmp),
        FieldComparatorEnum::ValueSource(cmp) => update!(cmp),
        #[cfg(test)]
        FieldComparatorEnum::Elevation(cmp) => update!(cmp),
        FieldComparatorEnum::Float(cmp) => update!(cmp),
        FieldComparatorEnum::Int(cmp) => update!(cmp),
        FieldComparatorEnum::LatLonPointDistance(cmp) => update!(cmp),
        FieldComparatorEnum::Geo3DPointDistance(cmp) => update!(cmp),
        FieldComparatorEnum::Geo3DPointOutsideDistance(cmp) => update!(cmp),
        FieldComparatorEnum::Long(cmp) => update!(cmp),
        FieldComparatorEnum::TermVal(cmp) => update!(cmp),
        FieldComparatorEnum::TermOrdValue(cmp) => update!(cmp),
        FieldComparatorEnum::BlockJoin(BlockJoinComparator::String(c)) => update!(c.base),
        FieldComparatorEnum::BlockJoin(BlockJoinComparator::Int(c)) => update!(c.base),
        FieldComparatorEnum::BlockJoin(BlockJoinComparator::Long(c)) => update!(c.base),
        FieldComparatorEnum::BlockJoin(BlockJoinComparator::Float(c)) => update!(c.base),
        FieldComparatorEnum::BlockJoin(BlockJoinComparator::Double(c)) => update!(c.base),
        FieldComparatorEnum::SortedNumericInt(cmp) => update!(cmp),
        FieldComparatorEnum::SortedNumericLong(cmp) => update!(cmp),
        FieldComparatorEnum::SortedNumericFloat(cmp) => update!(cmp),
        FieldComparatorEnum::SortedNumericDouble(cmp) => update!(cmp),
        FieldComparatorEnum::SortedDocValuesTermOrdVal(cmp) => update!(cmp),
        FieldComparatorEnum::XYPointDistance(cmp) => update!(cmp),
        FieldComparatorEnum::Dummy(cmp) => update!(cmp),
      }
    } else {
      return Ok(pq.update_top()?.slot);
    }
    Ok(self.bottom()?.slot)
  }
  #[inline(always)]
  fn bottom(&self) -> Result<&Entry> {
    self
      .base
      .pq
      .top()
      .ok_or_else(|| LuceneError::illegal_state("priority queue bottom missing"))
  }
}
/// Populates the scores of `top_docs` in place using the original `searcher`
/// and `query`. Visit documents in increasing ID order, reusing the scorer
/// within each leaf. The caller’s result order is preserved.
///
/// Returns an error if a document ID is out of range, a leaf has no scorer
/// for the query, or the scorer cannot advance to the requested document.
pub fn populate_scores<IRC, T, S, SIM>(
  top_docs: &mut [S],
  searcher: &IndexSearcher<IRC, SIM>,
  query: T,
) -> Result<()>
where
  SIM: Similarity,
  IRC: IndexReaderContext,
  IndexSearcher<IRC, SIM>: Sync,
  T: IntoQuery,
  S: ScoreDocLike,
{
  // Visit hits in doc ID order without changing the order of the caller's results.
  let mut top_docs_idxs: SmallVec<usize, 16> = SmallVec::with_capacity(top_docs.len());
  top_docs_idxs.extend(0..top_docs.len());
  top_docs_idxs.sort_unstable_by_key(|idx| top_docs[*idx].doc());

  let rewritten = searcher.rewrite(query)?;
  let weight = searcher.create_weight(rewritten, ScoreMode::Complete, 1.0)?;

  let contexts = searcher.get_leaf_contexts()?;
  let mut current_context_idx: Option<usize> = None;
  let mut current_scorer = None;

  for idx in top_docs_idxs {
    let score_doc = &mut top_docs[idx];
    let doc = score_doc.doc();

    let need_new_context = match current_context_idx {
      Some(context_idx) => {
        let ctx = &contexts[context_idx];
        doc as usize >= ctx.doc_base + ctx.reader().max_doc()? as usize
      },
      None => true,
    };

    if need_new_context {
      let max_doc = searcher.get_index_reader().max_doc()?;
      CoreHelper::check_index(doc, max_doc)?;

      let new_context_index = ReaderUtil::sub_index_with_leaves(doc, contexts);
      current_context_idx = Some(new_context_index);

      let ctx = &contexts[new_context_index];
      let scorer_supplier = weight.scorer_supplier(ctx, searcher)?;
      let mut scorer_supplier = scorer_supplier.ok_or_else(|| {
        LuceneError::illegal_argument(format!("Doc id {} doesn't match the query", doc))
      })?;

      // Use a lead cost of one for sparse lookups. Reuse the scorer for
      // subsequent hits in this leaf.
      current_scorer = Some(scorer_supplier.get(1, ctx, searcher)?);
    }

    let context_idx = current_context_idx
      .ok_or_else(|| LuceneError::illegal_argument("current_context_idx is not initialized"))?;
    let ctx = &contexts[context_idx];

    let scorer = current_scorer
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_argument("scorer not initialized"))?;

    let leaf_doc = (doc as usize).checked_sub(ctx.doc_base);
    let leaf_doc: i32 = leaf_doc
      .ok_or_else(|| LuceneError::illegal_argument("leaf_doc < 0"))?
      .try_convert()?;

    let advanced = scorer.advance(leaf_doc)?;
    if leaf_doc != advanced {
      return Err(LuceneError::illegal_argument(format!(
        "Doc id {} doesn't match the query",
        doc
      )));
    }

    score_doc.set_score(scorer.score()?);
  }
  Ok(())
}

impl Collector for TopFieldCollector {
  type LeafCollector<'a, IRC>
    = DummyLeafCollector
  where
    Self: 'a,
    IRC: IndexReaderContext + 'a;

  fn get_leaf_collector<'a, W, IRC, SIM>(
    &'a mut self,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _weight: Option<&W>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::LeafCollector<'a, IRC>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Err(LuceneError::unreachable(
      "should call Simple/PagingFieldCollector instead",
    ))
  }

  fn score_mode(&self) -> ScoreMode {
    self.score_mode
  }
}

impl TopDocsCollector for TopFieldCollector {
  type Item = Entry;
  type Cmp = FieldValueHitQueueComparator;
  type TopDocsLike = TopFieldDocs;

  fn pq(&self) -> &PriorityQueue<Self::Item, Self::Cmp> {
    &self.base.pq
  }

  fn pq_mut(&mut self) -> &mut PriorityQueue<Self::Item, Self::Cmp> {
    &mut self.base.pq
  }

  fn total_hits(&self) -> usize {
    self.base.total_hits
  }

  fn get_total_hits_relation(&self) -> Relation {
    self.base.total_hits_relation
  }

  fn populate_results(&mut self, results: &mut [TopFieldScoreDoc], how_many: usize) -> Result<()> {
    let pq = &mut self.base.pq;
    for i in (0..how_many).rev() {
      let entry = pq.pop_unchecked()?;
      results[i] = pq.fill_fields(entry).into();
    }
    Ok(())
  }

  fn new_top_docs(&self, results: Option<Vec<TopFieldScoreDoc>>, _start: i32) -> Self::TopDocsLike
  where
    Self: Sized,
  {
    let result = results.unwrap_or_default();
    // The concrete Simple/Paging collector attaches its sort fields in its result callback.
    TopFieldDocs::new(
      TotalHits::new(self.total_hits(), self.get_total_hits_relation()),
      result,
      vec![],
    )
  }
}

/// Collects sorted hits for one leaf. Comparators use leaf-local document IDs
/// while the shared queue records IDs relative to the entire searcher.
pub struct TopFieldLeafCollector<'a, LR>
where
  LR: LeafReader,
{
  base: &'a mut TopFieldCollector,
  collected_all_competitive_hits: bool,
  comparator: MultiLeafFieldComparator<LR>,
}
impl<'a, LR> TopFieldLeafCollector<'a, LR>
where
  LR: LeafReader,
{
  #[inline(always)]
  pub fn new<IRC, SIM>(
    base: &'a mut TopFieldCollector,
    sort: &Sort,
    context: &LeafReaderContext<LR>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self>
  where
    IRC: IndexReaderContext<LeafReader = LR>,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    // Cache the first leaf’s early-termination decision, assuming all leaves
    // use the same index sort. If the order suffices, disable comparator
    // skipping on the primary field.
    if base.search_sort_part_of_index_sort.is_none() {
      let metadata = context.reader().get_metadata()?;
      let can_early_terminate = can_early_terminate(sort, metadata.get_sort().as_deref())?;
      base.search_sort_part_of_index_sort = Some(can_early_terminate);

      if can_early_terminate {
        let first_comparator = &mut base.comparators_mut()[0];
        first_comparator.disable_skipping();
      }
    }

    let (comparators, reverse_mul) = base.pq_mut().compare.get_comparators_and_reverse_mul();
    let comparator = MultiLeafFieldComparator::new(comparators, reverse_mul, context, searcher)?;

    Ok(Self {
      base,
      collected_all_competitive_hits: false,
      comparator,
    })
  }

  fn is_queue_full(&self) -> bool {
    self.base.queue_full
  }

  fn total_hits(&self) -> usize {
    self.base.total_hits()
  }

  fn total_hits_relation(&self) -> Relation {
    self.base.total_hits_relation()
  }

  fn update_min_competitive_score<S>(&mut self, scorer: &mut S) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    self.base.update_min_competitive_score(scorer)
  }

  fn compare_top<S>(&mut self, doc: i32, scorer: &mut S) -> Result<i32>
  where
    S: Scorable + ?Sized,
  {
    let comparators = self.base.comparators_mut();
    self.comparator.compare_top(doc, scorer, comparators)
  }

  pub(crate) fn count_hit<S>(&mut self, scorer: &mut S, _doc: i32) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    let hit_count_so_far = self.base.increment_total_hits();

    if self.base.can_set_min_score
      && let Some(acc) = &self.base.min_score_acc
      && (hit_count_so_far & acc.mod_interval) == 0
    {
      self.base.update_global_min_competitive_score(scorer)?;
    }

    if hit_count_so_far > self.base.total_hits_threshold
      && !self.base.score_mode.is_exhaustive()
      && self.base.total_hits_relation() == Relation::EqualTo
    {
      // Notify the comparators when the local count exceeds the limit while
      // the count is still exact and the search permits skipping.
      let comparators = self.base.comparators_mut();
      self.comparator.set_hits_threshold_reached(comparators)?;
      self
        .base
        .set_total_hits_relation(Relation::GreaterThanOrEqualTo);
    }

    Ok(())
  }
  #[inline(always)]
  pub(crate) fn threshold_check<const COMPARE_ONLY: bool, S>(
    &mut self,
    doc: i32,
    scorer: &mut S,
  ) -> Result<bool>
  where
    S: Scorable + ?Sized,
  {
    let cmp_check = if !COMPARE_ONLY && self.collected_all_competitive_hits {
      true
    } else {
      let comparators = self.base.comparators_mut();
      let cmp = self.comparator.compare_bottom(doc, scorer, comparators)?;
      cmp <= 0
    };
    if !COMPARE_ONLY && cmp_check {
      // A tie with the bottom hit cannot improve the queue because document IDs
      // are visited in increasing order.
      if self.base.search_sort_part_of_index_sort.unwrap_or(false) {
        if self.base.total_hits() > self.base.total_hits_threshold {
          self
            .base
            .set_total_hits_relation(Relation::GreaterThanOrEqualTo);
          return Err(LuceneError::collection_terminated(
            "collection terminated due to early termination threshold",
          ));
        } else {
          self.collected_all_competitive_hits = true;
        }
      } else if self.base.can_set_min_score && self.base.total_hits_relation() == Relation::EqualTo
      {
        // This noncompetitive hit may have pushed the count over the threshold.
        self.base.update_min_competitive_score(scorer)?;
      }
    }

    Ok(cmp_check)
  }
  pub(crate) fn collect_competitive_hit<S>(&mut self, doc: i32, scorer: &mut S) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    let singleton = {
      let doc_base = self.base.doc_base;
      let pq = self.base.pq_mut();
      let singleton = pq.size() == 1;
      let bottom = pq.heap[1]
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("priority queue bottom missing"))?;
      let comparators = match &mut pq.compare {
        CompareEnum2::A(one) => one.one_comparator.as_mut(),
        CompareEnum2::B(multi) => multi.comparators.as_mut(),
      };
      // Reuse the least competitive hit's slot for this document and restore heap order.
      let bottom_slot = bottom.slot;
      self
        .comparator
        .copy(bottom_slot, doc, scorer, comparators)?;
      // Only the doc ID changes here. The score was initialized to NaN when the slot was added.
      bottom.base.doc = doc + doc_base;
      if singleton {
        // Without children to compare, the same slot and comparators are still valid.
        self.comparator.set_bottom(bottom_slot, comparators)?;
      }
      singleton
    };
    if !singleton {
      let bottom_slot = self.base.update_bottom()?;
      self
        .comparator
        .set_bottom(bottom_slot, self.base.comparators_mut())?;
    }
    self.base.update_min_competitive_score(scorer)?;

    Ok(())
  }
  pub(crate) fn collect_any_hit<S>(
    &mut self,
    doc: i32,
    hits_collected: usize,
    scorer: &mut S,
  ) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    // The queue has collected fewer than `num_hits` hits so far.
    let slot = hits_collected - 1;
    // Copy sort keys into the next slot before adding its document ID.
    self
      .comparator
      .copy(slot, doc, scorer, self.base.comparators_mut())?;
    self.base.add(slot, doc)?;
    if self.base.queue_full {
      let bottom = self.bottom()?;
      self
        .comparator
        .set_bottom(bottom.slot, self.base.comparators_mut())?;
      self.base.update_min_competitive_score(scorer)?;
    }
    Ok(())
  }
  #[inline]
  fn bottom(&self) -> Result<&Entry> {
    self.base.bottom()
  }
}

impl<LR> Display for TopFieldLeafCollector<'_, LR>
where
  LR: LeafReader,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<LR>())
  }
}

impl<'a, LR> LeafCollector for TopFieldLeafCollector<'a, LR>
where
  LR: LeafReader,
{
  type CompetitiveIterator<'view>
    = LeafFieldComparatorDocIdSetIteratorRef<'view, LR>
  where
    Self: 'view;

  fn set_scorer<SC: Scorable + ?Sized>(&mut self, scorer: &mut SC) -> Result<()> {
    let comparators = self.base.comparators_mut();
    self.comparator.set_scorer(scorer, comparators)?;

    if self.base.min_score_acc.is_none() {
      self.base.update_min_competitive_score(scorer)?;
    } else {
      self.base.update_global_min_competitive_score(scorer)?;
    }

    Ok(())
  }

  fn collect<SC: Scorable + ?Sized>(&mut self, _doc: i32, _scorer: &mut SC) -> Result<()> {
    Err(LuceneError::unsupported_operation("should not here"))
  }

  fn collect_stream<DS: DocIdStream + ?Sized, SC: Scorable + ?Sized>(
    &mut self,
    _stream: &mut DS,
    _scorer: &mut SC,
  ) -> Result<()> {
    Err(LuceneError::unsupported_operation("should not here"))
  }

  #[inline(always)]
  fn competitive_iterator(&mut self) -> Result<Option<Self::CompetitiveIterator<'_>>> {
    if self.base.score_mode.is_exhaustive() {
      return Ok(None);
    }
    let comparators = self.base.comparators_mut();
    self.comparator.competitive_iterator(comparators)
  }
}

pub(crate) fn can_early_terminate(search_sort: &Sort, index_sort: Option<&Sort>) -> Result<bool> {
  Ok(
    can_early_terminate_on_doc_id(search_sort)?
      || can_early_terminate_on_prefix(search_sort, index_sort)?,
  )
}

fn can_early_terminate_on_doc_id(search_sort: &Sort) -> Result<bool> {
  let fields = search_sort.get_sort();
  if let Some(SortFieldEnum::Sorter(field)) = fields.first() {
    let field_doc = SortField::get_field_doc()?;
    Ok(*field == field_doc)
  } else {
    Ok(false)
  }
}
fn can_early_terminate_on_prefix(search_sort: &Sort, index_sort: Option<&Sort>) -> Result<bool> {
  if let Some(index_sort) = index_sort {
    let fields1 = search_sort.get_sort();
    let fields2 = index_sort.get_sort();

    // The search sort must be a prefix of the index sort for early termination to be safe.
    if fields1.len() > fields2.len() {
      return Ok(false);
    }

    Ok(fields1.iter().zip(fields2.iter()).all(|(a, b)| a == b))
  } else {
    Ok(false)
  }
}
/// Collects top field-sorted hits without a pagination cursor.
pub struct SimpleFieldCollector {
  base: TopFieldCollector,
  sort: Arc<Sort>,
}
impl SimpleFieldCollector {
  pub fn min_score_acc(&self) -> Option<Arc<MaxScoreAccumulator>> {
    self.base.min_score_acc.clone()
  }

  pub fn new(
    sort: Arc<Sort>,
    queue: PriorityQueue<Entry, FieldValueHitQueueComparator>,
    num_hits: usize,
    total_hits_threshold: usize,
    min_score_acc: Option<Arc<MaxScoreAccumulator>>,
  ) -> Result<Self> {
    let base = TopFieldCollector::new(
      queue,
      num_hits,
      total_hits_threshold,
      sort.needs_scores(),
      min_score_acc,
    )?;
    Ok(Self { base, sort })
  }
}

impl Collector for SimpleFieldCollector {
  type LeafCollector<'a, IRC>
    = SimpleLeafCollector<'a, IRCLeafReader<IRC>>
  where
    Self: 'a,
    IRC: IndexReaderContext + 'a;

  fn get_leaf_collector<'a, W, IRC, SIM>(
    &'a mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _weight: Option<&W>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::LeafCollector<'a, IRC>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    // A new leaf starts with no minimum score propagated to its scorer.
    self.base.min_competitive_score = 0.0;
    self.base.doc_base = context.doc_base as i32;
    let needs_scores = self.base.needs_scores;
    let collector = SimpleFieldLeafCollector::new(&mut self.base, &self.sort, context, searcher)?;
    // A comparator may request the score both to compare a hit and to copy it into the queue.
    if needs_scores {
      Ok(SimpleLeafCollector::B(
        ScoreCachingWrappingLeafCollector::new(collector),
      ))
    } else {
      Ok(SimpleLeafCollector::A(collector))
    }
  }

  fn score_mode(&self) -> ScoreMode {
    self.base.score_mode
  }
}

impl TopDocsCollector for SimpleFieldCollector {
  type Item = <TopFieldCollector as TopDocsCollector>::Item;
  type Cmp = <TopFieldCollector as TopDocsCollector>::Cmp;
  type TopDocsLike = <TopFieldCollector as TopDocsCollector>::TopDocsLike;

  fn pq(&self) -> &PriorityQueue<Self::Item, Self::Cmp> {
    self.base.pq()
  }

  fn pq_mut(&mut self) -> &mut PriorityQueue<Self::Item, Self::Cmp> {
    self.base.pq_mut()
  }

  fn total_hits(&self) -> usize {
    self.base.total_hits()
  }

  fn get_total_hits_relation(&self) -> Relation {
    self.base.get_total_hits_relation()
  }

  fn populate_results(&mut self, results: &mut [TopFieldScoreDoc], how_many: usize) -> Result<()> {
    self.base.populate_results(results, how_many)
  }

  fn new_top_docs(&self, results: Option<Vec<TopFieldScoreDoc>>, start: i32) -> Self::TopDocsLike
  where
    Self: Sized,
  {
    let mut docs = self.base.new_top_docs(results, start);
    docs.fields = self.sort.get_sort().to_vec();
    docs
  }

  fn top_docs_size(&self) -> usize {
    self.base.top_docs_size()
  }
}
pub struct SimpleFieldLeafCollector<'a, LR>
where
  LR: LeafReader,
{
  base: TopFieldLeafCollector<'a, LR>,
  compare_only: bool,
}
impl<'a, LR> SimpleFieldLeafCollector<'a, LR>
where
  LR: LeafReader,
{
  pub fn new<IRC, SIM>(
    base: &'a mut TopFieldCollector,
    sort: &Sort,
    context: &LeafReaderContext<LR>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self>
  where
    IRC: IndexReaderContext<LeafReader = LR>,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let base = TopFieldLeafCollector::new(base, sort, context, searcher)?;
    let compare_only = base.base.score_mode == ScoreMode::CompleteNoScores
      && base.base.search_sort_part_of_index_sort == Some(false);
    Ok(Self { base, compare_only })
  }

  #[inline(always)]
  fn collect_hit<const COMPARE_ONLY: bool, const QUEUE_FULL: bool, S: Scorable + ?Sized>(
    &mut self,
    doc: i32,
    scorer: &mut S,
    total_hits: usize,
  ) -> Result<()> {
    if QUEUE_FULL || self.base.is_queue_full() {
      if !self.base.threshold_check::<COMPARE_ONLY, _>(doc, scorer)? {
        self.base.collect_competitive_hit(doc, scorer)?;
      }
    } else {
      self.base.collect_any_hit(doc, total_hits, scorer)?;
    }
    Ok(())
  }
}

impl<LR: LeafReader> TopFieldLeafCollector<'_, LR> {
  fn collect_primary_stream<const QUEUE_FULL: bool, const PAGING: bool, DS, SC>(
    &mut self,
    stream: &mut DS,
    scorer: &mut SC,
    after_doc: i32,
  ) -> Option<Result<()>>
  where
    DS: DocIdStream + ?Sized,
    SC: Scorable + ?Sized,
  {
    let base = &mut self.base;
    let (heap, size, max_size, comparator) = base.base.pq.split_mut();
    let single = matches!(comparator, CompareEnum2::A(_));
    let (fields, directions) = comparator.get_comparators_and_reverse_mul();
    let (field, remaining_fields) = fields.split_first_mut()?;
    let (&heap_direction, remaining_directions) = directions.split_first()?;
    let (leaf, direction, remaining_leaves) = self.comparator.split_first_mut();
    if remaining_fields.len() != remaining_leaves.len()
      || remaining_fields.len() != remaining_directions.len()
      || single != remaining_fields.is_empty()
      || *size >= heap.len()
      || (QUEUE_FULL && *size == 0)
    {
      return None;
    }

    let mut total_hits = base.base.total_hits;
    let state = ExactSortStream {
      heap,
      size,
      max_size,
      num_hits: base.num_hits,
      queue_full: &mut base.queue_full,
      doc_base: base.doc_base,
      total_hits: &mut total_hits,
      direction,
      heap_direction,
      remaining_leaves,
      remaining_fields,
      remaining_directions,
    };
    // Specialize numeric Long streams without compiling the heap and paging
    // loop for every other leaf comparator.
    macro_rules! collect_long {
      ($leaf:expr, $field:expr) => {
        Some(
          collect_typed_exact_stream::<QUEUE_FULL, PAGING, _, _, _, _>(
            $leaf, $field, state, stream, scorer, after_doc,
          ),
        )
      };
    }
    use FieldComparatorEnum::{Long, SortedNumericLong};
    use LeafFieldComparatorEnum as Leaf;
    let result = match (leaf, field) {
      (Leaf::Long(leaf), Long(field)) => collect_long!(leaf, field),
      (Leaf::Long(leaf), SortedNumericLong(field)) => collect_long!(leaf, &mut field.base),
      (Leaf::LongSelectedNumeric(leaf), Long(field)) => collect_long!(leaf, field),
      (Leaf::LongSelectedEmpty(leaf), Long(field)) => collect_long!(leaf, field),
      (Leaf::LongSelectedSingleton(leaf), SortedNumericLong(field)) => {
        collect_long!(leaf, &mut field.base)
      },
      (Leaf::LongSelectedNumeric(leaf), SortedNumericLong(field)) => {
        collect_long!(leaf, &mut field.base)
      },
      (Leaf::LongSelectedEmpty(leaf), SortedNumericLong(field)) => {
        collect_long!(leaf, &mut field.base)
      },
      (Leaf::LongSelectedMin(leaf), SortedNumericLong(field)) => {
        collect_long!(leaf, &mut field.base)
      },
      (Leaf::LongSelectedMax(leaf), SortedNumericLong(field)) => {
        collect_long!(leaf, &mut field.base)
      },
      _ => None,
    };
    base.base.total_hits = total_hits;
    result
  }
}

impl<LR: LeafReader> SimpleFieldLeafCollector<'_, LR> {
  fn collect_exact_stream<const QUEUE_FULL: bool, DS, SC>(
    &mut self,
    stream: &mut DS,
    scorer: &mut SC,
  ) -> Result<()>
  where
    DS: DocIdStream + ?Sized,
    SC: Scorable + ?Sized,
  {
    let mut total_hits = self.base.total_hits();
    let result = collect_doc_stream(stream, scorer, |doc, scorer| {
      total_hits += 1;
      debug_assert!(total_hits <= i32::MAX as usize);
      self.collect_hit::<true, QUEUE_FULL, _>(doc, scorer, total_hits)
    });
    // The caller can still use the hits collected before early termination or a timeout.
    self.base.base.base.total_hits = total_hits;
    result
  }
}

struct ExactSortStream<'a, LR: LeafReader> {
  heap: &'a mut [Option<Entry>],
  size: &'a mut usize,
  max_size: usize,
  num_hits: usize,
  queue_full: &'a mut bool,
  doc_base: i32,
  total_hits: &'a mut usize,
  direction: i32,
  heap_direction: i32,
  remaining_leaves: &'a mut [(LeafFieldComparatorEnum<LR>, i32)],
  remaining_fields: &'a mut [FieldComparatorEnum],
  remaining_directions: &'a [i32],
}

fn collect_typed_exact_stream<const QUEUE_FULL: bool, const PAGING: bool, LR, D, DS, SC>(
  leaf: &mut LongLeafComparator<LR, D>,
  field: &mut LongComparator,
  state: ExactSortStream<'_, LR>,
  stream: &mut DS,
  scorer: &mut SC,
  after_doc: i32,
) -> Result<()>
where
  LR: LeafReader,
  D: NumericDocValues,
  DS: DocIdStream + ?Sized,
  SC: Scorable + ?Sized,
{
  let ExactSortStream {
    heap,
    size,
    max_size,
    num_hits,
    queue_full,
    doc_base,
    total_hits,
    direction,
    heap_direction,
    remaining_leaves,
    remaining_fields,
    remaining_directions,
  } = state;
  let multi = !remaining_fields.is_empty();
  // A tie on the first key can only win if another key breaks it.
  let min_competitive_cmp = if multi { 0 } else { 1 };
  // Only the primary numeric key ignores scores. Ties and stream updates
  // must still use the real scorer.
  collect_doc_stream(stream, scorer, |doc, scorer| {
    *total_hits += 1;
    debug_assert!(*total_hits <= i32::MAX as usize);

    let bottom = if QUEUE_FULL || *queue_full {
      let cmp = direction * leaf.compare_bottom(doc, &mut DummyScorable, field)?;
      if cmp < min_competitive_cmp {
        return Ok(());
      }
      if cmp == 0 {
        let tie_break = MultiLeafFieldComparator::compare_remaining_bottom(
          remaining_leaves,
          doc,
          scorer,
          remaining_fields,
        )?;
        if tie_break <= 0 {
          return Ok(());
        }
      }
      // A full page still has to exclude hits on earlier pages.
      if PAGING {
        let mut top = direction * leaf.compare_top(doc, &mut DummyScorable, field)?;
        for ((other, reverse), arg) in remaining_leaves.iter_mut().zip(&mut *remaining_fields) {
          if top != 0 {
            break;
          }
          top = *reverse * other.compare_top(doc, scorer, arg)?;
        }
        if top > 0 || (top == 0 && doc <= after_doc) {
          return Ok(());
        }
      }
      Some(
        heap[1]
          .as_mut()
          .ok_or_else(|| LuceneError::illegal_state("priority queue bottom missing"))?,
      )
    } else {
      None
    };

    let slot = match &bottom {
      Some(bottom) => bottom.slot,
      None => *total_hits - 1,
    };
    leaf.copy(slot, doc, &mut DummyScorable, field)?;
    if multi {
      MultiLeafFieldComparator::copy_remaining(
        remaining_leaves,
        slot,
        doc,
        scorer,
        remaining_fields,
      )?;
    }

    let less_than = |a: &Entry, b: &Entry| {
      debug_assert_ne!(a.slot, b.slot);
      let cmp = heap_direction * field.compare(a.slot, b.slot);
      if cmp != 0 {
        return Ok(cmp > 0);
      }
      for (field, &direction) in remaining_fields.iter().zip(remaining_directions) {
        let cmp = direction * field.compare(a.slot, b.slot);
        if cmp != 0 {
          return Ok(cmp > 0);
        }
      }
      Ok(a.base.doc > b.base.doc)
    };

    let bottom_slot = if let Some(bottom) = bottom {
      bottom.base.doc = doc + doc_base;
      if *size == 1 {
        slot
      } else {
        down_heap_by(&mut heap[..=*size], *size, 1, less_than)?;
        heap[1]
          .as_ref()
          .ok_or_else(|| LuceneError::illegal_state("priority queue bottom missing"))?
          .slot
      }
    } else {
      let bottom = add_by(
        heap,
        size,
        max_size,
        Entry::new(slot, doc + doc_base),
        less_than,
      )?;
      debug_assert!(slot < num_hits);
      *queue_full = slot == num_hits - 1;
      if !*queue_full {
        return Ok(());
      }
      bottom.slot
    };
    leaf.set_bottom(bottom_slot, field)?;
    if multi {
      MultiLeafFieldComparator::set_remaining_bottom(
        remaining_leaves,
        bottom_slot,
        remaining_fields,
      )?;
    }
    Ok(())
  })
}

impl<LR> Display for SimpleFieldLeafCollector<'_, LR>
where
  LR: LeafReader,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{} {}", std::any::type_name::<LR>(), self.base)
  }
}

impl<'a, LR> LeafCollector for SimpleFieldLeafCollector<'a, LR>
where
  LR: LeafReader,
{
  type CompetitiveIterator<'view>
    = LeafFieldComparatorDocIdSetIteratorRef<'view, LR>
  where
    Self: 'view;

  fn set_scorer<SC: Scorable + ?Sized>(&mut self, scorer: &mut SC) -> Result<()> {
    self.base.set_scorer(scorer)
  }

  #[inline(always)]
  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    if self.compare_only {
      let total_hits = self.base.base.increment_total_hits();
      return self.collect_hit::<true, false, _>(doc, scorer, total_hits);
    }
    self.base.count_hit(scorer, doc)?;
    self.collect_hit::<false, false, _>(doc, scorer, self.base.total_hits())
  }

  fn accepts_unscored_batches(&self) -> bool {
    self.compare_only
  }

  fn collect_stream<DS: DocIdStream + ?Sized, SC: Scorable + ?Sized>(
    &mut self,
    stream: &mut DS,
    scorer: &mut SC,
  ) -> Result<()> {
    let base = &self.base.base;
    if !base.score_mode.is_exhaustive()
      || base.can_set_min_score
      || base.search_sort_part_of_index_sort != Some(false)
    {
      return self.default_collect_stream(stream, scorer);
    }

    // A full queue stays full throughout the stream.
    if self.base.is_queue_full() {
      self
        .base
        .collect_primary_stream::<true, false, _, _>(stream, scorer, -1)
        .unwrap_or_else(|| self.collect_exact_stream::<true, _, _>(stream, scorer))
    } else {
      self
        .base
        .collect_primary_stream::<false, false, _, _>(stream, scorer, -1)
        .unwrap_or_else(|| self.collect_exact_stream::<false, _, _>(stream, scorer))
    }
  }

  #[inline(always)]
  fn competitive_iterator(&mut self) -> Result<Option<Self::CompetitiveIterator<'_>>> {
    self.base.competitive_iterator()
  }

  fn finish(&mut self) -> Result<()> {
    self.base.finish()
  }
}
/// Collects the page following a field-sorted hit.
pub struct PagingFieldCollector {
  base: TopFieldCollector,
  sort: Arc<Sort>,
  collected_hits: usize,
  after: ScoreDoc,
}

impl PagingFieldCollector {
  pub fn min_score_acc(&self) -> Option<Arc<MaxScoreAccumulator>> {
    self.base.min_score_acc.clone()
  }

  pub fn new<A>(
    sort: Arc<Sort>,
    queue: PriorityQueue<Entry, FieldValueHitQueueComparator>,
    after: A,
    num_hits: usize,
    total_hits_threshold: usize,
    min_score_acc: Option<Arc<MaxScoreAccumulator>>,
  ) -> Result<Self>
  where
    A: Into<Arc<FieldDoc>>,
  {
    let after = after.into();
    let mut base = TopFieldCollector::new(
      queue,
      num_hits,
      total_hits_threshold,
      sort.needs_scores(),
      min_score_acc,
    )?;

    // Use each sort value of the previous page’s last hit as a boundary.
    let comparators = base.comparators_mut();
    for (comp, field_index) in comparators.iter_mut().zip(0..after.fields.len()) {
      comp.set_top_value_from_after(&after, field_index)?;
    }

    Ok(Self {
      base,
      sort,
      collected_hits: 0,
      after: after.base.clone(),
    })
  }
}

impl Collector for PagingFieldCollector {
  type LeafCollector<'a, IRC>
    = PagingLeafCollector<'a, IRCLeafReader<IRC>>
  where
    Self: 'a,
    IRC: IndexReaderContext + 'a;

  fn get_leaf_collector<'a, W, IRC, SIM>(
    &'a mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _weight: Option<&W>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::LeafCollector<'a, IRC>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    // Reset the competitive score before switching to the next leaf's scorer.
    self.base.min_competitive_score = 0.0;
    self.base.doc_base = context.doc_base as i32;
    let after_doc = self.after.doc - self.base.doc_base;

    let needs_scores = self.base.needs_scores;
    let collector = PagingFieldLeafCollector::new(
      &mut self.base,
      &self.sort,
      context,
      searcher,
      after_doc,
      &mut self.collected_hits,
    )?;

    // Cache the score across comparisons with the page boundary and copies into the queue.
    if needs_scores {
      Ok(PagingLeafCollector::B(
        ScoreCachingWrappingLeafCollector::new(collector),
      ))
    } else {
      Ok(PagingLeafCollector::A(collector))
    }
  }

  fn score_mode(&self) -> ScoreMode {
    self.base.score_mode
  }
}

impl TopDocsCollector for PagingFieldCollector {
  type Item = <TopFieldCollector as TopDocsCollector>::Item;
  type Cmp = <TopFieldCollector as TopDocsCollector>::Cmp;
  type TopDocsLike = <TopFieldCollector as TopDocsCollector>::TopDocsLike;

  fn pq(&self) -> &PriorityQueue<Self::Item, Self::Cmp> {
    self.base.pq()
  }

  fn pq_mut(&mut self) -> &mut PriorityQueue<Self::Item, Self::Cmp> {
    self.base.pq_mut()
  }

  fn total_hits(&self) -> usize {
    self.base.total_hits()
  }

  fn get_total_hits_relation(&self) -> Relation {
    self.base.get_total_hits_relation()
  }

  fn populate_results(&mut self, results: &mut [TopFieldScoreDoc], how_many: usize) -> Result<()> {
    self.base.populate_results(results, how_many)
  }

  fn new_top_docs(&self, results: Option<Vec<TopFieldScoreDoc>>, start: i32) -> Self::TopDocsLike
  where
    Self: Sized,
  {
    let mut docs = self.base.new_top_docs(results, start);
    docs.fields = self.sort.get_sort().to_vec();
    docs
  }

  fn top_docs_size(&self) -> usize {
    self.base.top_docs_size()
  }
}

/// Leaf collector for paging-based top field collection.
pub struct PagingFieldLeafCollector<'a, LR>
where
  LR: LeafReader,
{
  base: TopFieldLeafCollector<'a, LR>,
  after_doc: i32,
  collected_hits: &'a mut usize,
}

impl<'a, LR> PagingFieldLeafCollector<'a, LR>
where
  LR: LeafReader,
{
  pub fn new<IRC, SIM>(
    base: &'a mut TopFieldCollector,
    sort: &Sort,
    context: &LeafReaderContext<LR>,
    searcher: &IndexSearcher<IRC, SIM>,
    after_doc: i32,
    collected_hits: &'a mut usize,
  ) -> Result<Self>
  where
    IRC: IndexReaderContext<LeafReader = LR>,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let base = TopFieldLeafCollector::new(base, sort, context, searcher)?;
    Ok(Self {
      base,
      after_doc,
      collected_hits,
    })
  }
}

impl<LR> Display for PagingFieldLeafCollector<'_, LR>
where
  LR: LeafReader,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{} {}", std::any::type_name::<LR>(), self.base)
  }
}

impl<'a, LR> LeafCollector for PagingFieldLeafCollector<'a, LR>
where
  LR: LeafReader,
{
  type CompetitiveIterator<'view>
    = LeafFieldComparatorDocIdSetIteratorRef<'view, LR>
  where
    Self: 'view;

  fn set_scorer<SC: Scorable + ?Sized>(&mut self, scorer: &mut SC) -> Result<()> {
    self.base.set_scorer(scorer)
  }

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    self.base.count_hit(scorer, doc)?;
    if self.base.is_queue_full() && self.base.threshold_check::<false, _>(doc, scorer)? {
      return Ok(());
    }

    let top_cmp = self.base.compare_top(doc, scorer)?;

    if top_cmp > 0 || (top_cmp == 0 && doc <= self.after_doc) {
      // Count hits at or before the cursor without adding them to this page.
      if self.base.total_hits_relation() == Relation::EqualTo {
        // Even a skipped hit can push the count past the threshold and
        // allow the collector to publish a stronger minimum score.
        self.base.update_min_competitive_score(scorer)?;
      }
      return Ok(());
    }

    if self.base.is_queue_full() {
      self.base.collect_competitive_hit(doc, scorer)?;
    } else {
      *self.collected_hits += 1;
      self
        .base
        .collect_any_hit(doc, *self.collected_hits, scorer)?;
    }

    Ok(())
  }

  fn collect_stream<DS: DocIdStream + ?Sized, SC: Scorable + ?Sized>(
    &mut self,
    stream: &mut DS,
    scorer: &mut SC,
  ) -> Result<()> {
    let base = &self.base.base;
    // Once full, the page never needs a new slot or a collected_hits increment.
    if base.queue_full
      && base.score_mode.is_exhaustive()
      && !base.can_set_min_score
      && base.search_sort_part_of_index_sort == Some(false)
      && let Some(result) =
        self
          .base
          .collect_primary_stream::<true, true, _, _>(stream, scorer, self.after_doc)
    {
      return result;
    }
    self.default_collect_stream(stream, scorer)
  }

  #[inline(always)]
  fn competitive_iterator(&mut self) -> Result<Option<Self::CompetitiveIterator<'_>>> {
    self.base.competitive_iterator()
  }

  fn finish(&mut self) -> Result<()> {
    self.base.finish()
  }
}

type SimpleLeafCollector<'a, LR> = LeafCollectorEnum2<
  SimpleFieldLeafCollector<'a, LR>,
  ScoreCachingWrappingLeafCollector<SimpleFieldLeafCollector<'a, LR>>,
>;

type PagingLeafCollector<'a, LR> = LeafCollectorEnum2<
  PagingFieldLeafCollector<'a, LR>,
  ScoreCachingWrappingLeafCollector<PagingFieldLeafCollector<'a, LR>>,
>;

use crate::core::search::scorer_supplier::ScorerSupplier;
