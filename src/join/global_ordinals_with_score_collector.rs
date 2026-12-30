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
use crate::core::index::doc_values::{DocValues, Sorted};
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::search::collector::Collector;
use crate::core::search::doc_id_set_iterator::EmptyDISI;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode as CollectorScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::weight::Weight;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::long_bit_set::LongBitSet;
use crate::core::util::long_values::LongValues;
use crate::join::ScoreMode;
use crate::join::global_ordinals_collector::OrdinalLookup;
use std::fmt::{self, Display};
use std::marker::PhantomData;
use std::sync::Arc;

pub(super) struct GlobalOrdinalsWithScoreCollector<'a, L> {
  field: &'a str,
  do_min_max: bool,
  min: i32,
  max: i32,
  ordinal_map: L,
  collected_ords: LongBitSet,
  scores: Scores,
  occurrences: Occurrences,
}

impl<'a, L> GlobalOrdinalsWithScoreCollector<'a, L> {
  fn new<C: Scoring>(
    field: &'a str,
    ordinal_map: L,
    value_count: i64,
    score_mode: ScoreMode,
    min: i32,
    max: i32,
  ) -> Result<Self> {
    if value_count > i64::from(i32::MAX) {
      // We simply don't support more than i32::MAX ids.
      return Err(LuceneError::illegal_state(format!(
        "Can't collect more than [{}] ids",
        i32::MAX
      )));
    }
    let do_min_max = min > 1 || max < i32::MAX;
    let collected_ords = LongBitSet::new(value_count as usize)?;
    let scores = if score_mode != ScoreMode::None {
      Scores::new(value_count as usize, C::unset())
    } else {
      Scores::default()
    };
    let occurrences = if score_mode == ScoreMode::Avg || do_min_max {
      Occurrences::new(value_count as usize)
    } else {
      Occurrences::default()
    };
    Ok(Self {
      field,
      do_min_max,
      min,
      max,
      ordinal_map,
      collected_ords,
      scores,
      occurrences,
    })
  }

  pub(super) fn into_collected_ords(self) -> CollectedOrds {
    CollectedOrds {
      do_min_max: self.do_min_max,
      min: self.min,
      max: self.max,
      collected_ords: Arc::new(self.collected_ords),
      scores: self.scores,
      occurrences: self.occurrences,
    }
  }
}

// Only the collected state is retained by the query. Its no-score rewrite
// can share the bit set independently of the score and occurrence blocks.
#[derive(Debug)]
pub(crate) struct CollectedOrds {
  do_min_max: bool,
  min: i32,
  max: i32,
  pub(crate) collected_ords: Arc<LongBitSet>,
  scores: Scores,
  occurrences: Occurrences,
}

impl CollectedOrds {
  pub(crate) fn r#match(&self, global_ord: i32) -> bool {
    if self.collected_ords.get(global_ord as usize) {
      if self.do_min_max {
        let occurrence = self.occurrences.get_occurrence(global_ord);
        return occurrence >= self.min && occurrence <= self.max;
      }
      return true;
    }
    false
  }

  // The scorer selects these flags once. Unscored matches get a constant
  // score of 1. Averaging divides the accumulated score by the source count.
  pub(crate) fn score<const AVG: bool, const NO_SCORE: bool>(&self, global_ordinal: i32) -> f32 {
    if NO_SCORE {
      return 1.0;
    }
    let score = self.scores.get_score(global_ordinal);
    if AVG {
      score / self.occurrences.get_occurrence(global_ordinal) as f32
    } else {
      score
    }
  }
}

trait Scoring {
  const SCORE_MODE: ScoreMode;

  fn do_score(scores: &mut Scores, global_ord: i32, existing_score: f32, new_score: f32);
  fn unset() -> f32;
}

impl<L: OrdinalLookup> GlobalOrdinalsWithScoreCollector<'_, L> {
  fn get_leaf_collector<LR: LeafReader, C: Scoring>(
    &mut self,
    context: &LeafReaderContext<LR>,
  ) -> Result<OrdinalMapCollector<'_, Sorted<LR>, L::Values, C>> {
    let doc_term_ords = DocValues::get_sorted(context.reader(), self.field)?;
    let segment_ord_to_global_ord_lookup = self.ordinal_map.get_global_ords(context.ord);
    Ok(OrdinalMapCollector {
      doc_term_ords,
      segment_ord_to_global_ord_lookup,
      collected_ords: &mut self.collected_ords,
      scores: &mut self.scores,
      occurrences: (C::SCORE_MODE == ScoreMode::Avg || self.do_min_max)
        .then_some(&mut self.occurrences),
      collector: PhantomData,
    })
  }

  fn score_mode(&self) -> CollectorScoreMode {
    CollectorScoreMode::Complete
  }
}

// Identity gives SegmentOrdinalCollector its segment ordinal directly.
// LeafCollector supplies the current Scorable on each collect call.
pub(super) struct OrdinalMapCollector<'a, D, L, C> {
  doc_term_ords: D,
  segment_ord_to_global_ord_lookup: &'a L,
  collected_ords: &'a mut LongBitSet,
  scores: &'a mut Scores,
  occurrences: Option<&'a mut Occurrences>,
  collector: PhantomData<C>,
}

impl<D, L, C> Display for OrdinalMapCollector<'_, D, L, C> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(std::any::type_name::<Self>())
  }
}

impl<D: SortedDocValues, L: LongValues, C: Scoring> LeafCollector
  for OrdinalMapCollector<'_, D, L, C>
{
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    if self.doc_term_ords.advance_exact(doc)? {
      let global_ord = self
        .segment_ord_to_global_ord_lookup
        .get(self.doc_term_ords.ord_value()? as usize)? as i32;
      self.collected_ords.set(global_ord as usize);
      let existing_score = self.scores.get_score(global_ord);
      let new_score = scorer.score()?;
      C::do_score(self.scores, global_ord, existing_score, new_score);
      if let Some(occurrences) = &mut self.occurrences {
        occurrences.increment(global_ord);
      }
    }
    Ok(())
  }
}

macro_rules! scored_leaf_collector {
  () => {
    type LeafCollector<'a, IRC>
      = OrdinalMapCollector<'a, Sorted<IRCLeafReader<IRC>>, L::Values, Self>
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
      self.base.get_leaf_collector::<_, Self>(context)
    }

    fn score_mode(&self) -> CollectorScoreMode {
      self.base.score_mode()
    }
  };
}

macro_rules! ordinal_collector {
  ($name:ident) => {
    pub(super) struct $name<'a, L> {
      pub(super) base: GlobalOrdinalsWithScoreCollector<'a, L>,
    }

    impl<'a, L> $name<'a, L> {
      pub(super) fn new(
        field: &'a str,
        ordinal_map: L,
        value_count: i64,
        min: i32,
        max: i32,
      ) -> Result<Self> {
        Ok(Self {
          base: GlobalOrdinalsWithScoreCollector::new::<Self>(
            field,
            ordinal_map,
            value_count,
            Self::SCORE_MODE,
            min,
            max,
          )?,
        })
      }
    }
  };
}

ordinal_collector!(Min);

impl<L> Scoring for Min<'_, L> {
  const SCORE_MODE: ScoreMode = ScoreMode::Min;

  fn do_score(scores: &mut Scores, global_ord: i32, existing_score: f32, new_score: f32) {
    scores.set_score(global_ord, CoreHelper::min_f32(existing_score, new_score));
  }

  fn unset() -> f32 {
    f32::INFINITY
  }
}

impl<L: OrdinalLookup> Collector for Min<'_, L> {
  scored_leaf_collector!();
}

ordinal_collector!(Max);

impl<L> Scoring for Max<'_, L> {
  const SCORE_MODE: ScoreMode = ScoreMode::Max;

  fn do_score(scores: &mut Scores, global_ord: i32, existing_score: f32, new_score: f32) {
    scores.set_score(global_ord, CoreHelper::max_f32(existing_score, new_score));
  }

  fn unset() -> f32 {
    f32::NEG_INFINITY
  }
}

impl<L: OrdinalLookup> Collector for Max<'_, L> {
  scored_leaf_collector!();
}

ordinal_collector!(Sum);

impl<L> Scoring for Sum<'_, L> {
  const SCORE_MODE: ScoreMode = ScoreMode::Total;

  fn do_score(scores: &mut Scores, global_ord: i32, existing_score: f32, new_score: f32) {
    scores.set_score(global_ord, existing_score + new_score);
  }

  fn unset() -> f32 {
    0.0
  }
}

impl<L: OrdinalLookup> Collector for Sum<'_, L> {
  scored_leaf_collector!();
}

ordinal_collector!(Avg);

impl<L> Scoring for Avg<'_, L> {
  const SCORE_MODE: ScoreMode = ScoreMode::Avg;

  fn do_score(scores: &mut Scores, global_ord: i32, existing_score: f32, new_score: f32) {
    scores.set_score(global_ord, existing_score + new_score);
  }

  fn unset() -> f32 {
    0.0
  }
}

impl<L: OrdinalLookup> Collector for Avg<'_, L> {
  scored_leaf_collector!();
}

ordinal_collector!(NoScore);

impl<L: OrdinalLookup> Collector for NoScore<'_, L> {
  type LeafCollector<'a, IRC>
    = NoScoreLeafCollector<'a, Sorted<IRCLeafReader<IRC>>, L::Values>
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
    let doc_term_ords = DocValues::get_sorted(context.reader(), self.base.field)?;
    let segment_ord_to_global_ord_lookup = self.base.ordinal_map.get_global_ords(context.ord);
    Ok(NoScoreLeafCollector {
      doc_term_ords,
      segment_ord_to_global_ord_lookup,
      collected_ords: &mut self.base.collected_ords,
      occurrences: &mut self.base.occurrences,
    })
  }

  fn score_mode(&self) -> CollectorScoreMode {
    CollectorScoreMode::CompleteNoScores
  }
}

pub(super) struct NoScoreLeafCollector<'a, D, L> {
  doc_term_ords: D,
  segment_ord_to_global_ord_lookup: &'a L,
  collected_ords: &'a mut LongBitSet,
  occurrences: &'a mut Occurrences,
}

impl<D, L> Display for NoScoreLeafCollector<'_, D, L> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(std::any::type_name::<Self>())
  }
}

impl<D: SortedDocValues, L: LongValues> LeafCollector for NoScoreLeafCollector<'_, D, L> {
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, _scorer: &mut SC) -> Result<()> {
    if self.doc_term_ords.advance_exact(doc)? {
      let global_ord = self
        .segment_ord_to_global_ord_lookup
        .get(self.doc_term_ords.ord_value()? as usize)? as i32;
      self.collected_ords.set(global_ord as usize);
      self.occurrences.increment(global_ord);
    }
    Ok(())
  }
}

impl<L> Scoring for NoScore<'_, L> {
  const SCORE_MODE: ScoreMode = ScoreMode::None;

  fn do_score(_scores: &mut Scores, _global_ord: i32, _existing_score: f32, _new_score: f32) {}

  fn unset() -> f32 {
    0.0
  }
}

// Because the global ordinal is directly used as a key to a score we should be
// somewhat smart about allocating the scores array. Most of the time not all
// docs match, so splitting the array into blocks can avoid creating huge arrays.
// A hash map would become more expensive than an array when more than half of
// the docs match.

// Maybe this should become a method parameter?
const ARRAY_SIZE: usize = 4096;

#[derive(Debug, Default)]
struct Scores {
  blocks: Vec<Option<Box<[f32; ARRAY_SIZE]>>>,
  unset: f32,
}

impl Scores {
  fn new(value_count: usize, unset: f32) -> Self {
    Self {
      blocks: vec![None; value_count.div_ceil(ARRAY_SIZE)],
      unset,
    }
  }

  fn set_score(&mut self, global_ordinal: i32, score: f32) {
    let block = global_ordinal as usize / ARRAY_SIZE;
    let offset = global_ordinal as usize % ARRAY_SIZE;
    let scores = self.blocks[block].get_or_insert_with(|| Box::new([self.unset; ARRAY_SIZE]));
    scores[offset] = score;
  }

  fn get_score(&self, global_ordinal: i32) -> f32 {
    let block = global_ordinal as usize / ARRAY_SIZE;
    let offset = global_ordinal as usize % ARRAY_SIZE;
    if let Some(scores) = &self.blocks[block] {
      scores[offset]
    } else {
      self.unset
    }
  }
}

#[derive(Debug, Default)]
struct Occurrences {
  blocks: Vec<Option<Box<[i32; ARRAY_SIZE]>>>,
}

impl Occurrences {
  fn new(value_count: usize) -> Self {
    Self {
      blocks: vec![None; value_count.div_ceil(ARRAY_SIZE)],
    }
  }

  fn increment(&mut self, global_ordinal: i32) {
    let block = global_ordinal as usize / ARRAY_SIZE;
    let offset = global_ordinal as usize % ARRAY_SIZE;
    let occurrences = self.blocks[block].get_or_insert_with(|| Box::new([0; ARRAY_SIZE]));
    occurrences[offset] = occurrences[offset].wrapping_add(1);
  }

  fn get_occurrence(&self, global_ordinal: i32) -> i32 {
    let block = global_ordinal as usize / ARRAY_SIZE;
    let offset = global_ordinal as usize % ARRAY_SIZE;
    // Only collected ordinals are read, so the block is present.
    let occurrences = &self.blocks[block].as_slice()[0];
    occurrences[offset]
  }
}
