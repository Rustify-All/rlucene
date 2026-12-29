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
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::ordinal_map::{OrdinalMap, SegmentToGlobalOrds};
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::search::collector::Collector;
use crate::core::search::doc_id_set_iterator::EmptyDISI;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::weight::Weight;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::long_bit_set::LongBitSet;
use crate::core::util::long_values::{Identity, LongValues};
use std::fmt::{self, Display};

/// A collector that collects all ordinals from a specified field matching the query.
pub(super) struct GlobalOrdinalsCollector<'a, L> {
  field: &'a str,
  collected_ords: LongBitSet,
  ordinal_map: L,
}

impl<'a, L> GlobalOrdinalsCollector<'a, L> {
  pub(super) fn new(field: &'a str, ordinal_map: L, value_count: i64) -> Result<Self> {
    Ok(Self {
      field,
      ordinal_map,
      collected_ords: LongBitSet::new(value_count as usize)?,
    })
  }

  pub(super) fn get_collector_ordinals(self) -> LongBitSet {
    self.collected_ords
  }
}

impl<L: OrdinalLookup> Collector for GlobalOrdinalsCollector<'_, L> {
  type LeafCollector<'a, IRC>
    = OrdinalMapCollector<'a, Sorted<IRCLeafReader<IRC>>, L::Values>
  where
    Self: 'a,
    IRC: IndexReaderContext + 'a;

  fn score_mode(&self) -> ScoreMode {
    ScoreMode::CompleteNoScores
  }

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
    let doc_term_ords = DocValues::get_sorted(context.reader(), self.field)?;
    let segment_ord_to_global_ord_lookup = self.ordinal_map.get_global_ords(context.ord);
    Ok(OrdinalMapCollector {
      doc_term_ords,
      segment_ord_to_global_ord_lookup,
      collected_ords: &mut self.collected_ords,
    })
  }
}

// The SegmentOrdinalCollector specialization uses Identity for the segment ord.
pub(super) struct OrdinalMapCollector<'a, D, L> {
  doc_term_ords: D,
  segment_ord_to_global_ord_lookup: &'a L,
  collected_ords: &'a mut LongBitSet,
}

impl<D, L> Display for OrdinalMapCollector<'_, D, L> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(std::any::type_name::<Self>())
  }
}

impl<D: SortedDocValues, L: LongValues> LeafCollector for OrdinalMapCollector<'_, D, L> {
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, _scorer: &mut SC) -> Result<()> {
    if self.doc_term_ords.advance_exact(doc)? {
      let segment_ord = self.doc_term_ords.ord_value()?;
      let global_ord = self
        .segment_ord_to_global_ord_lookup
        .get(segment_ord as usize)?;
      self.collected_ords.set(global_ord as usize);
    }
    Ok(())
  }
}

// Both global ordinal collectors select the mapping once before the search.
// The leaf borrows its segment's lookup only after obtaining the DocValues.
pub(super) trait OrdinalLookup {
  type Values: LongValues;
  fn get_global_ords(&self, segment_index: usize) -> &Self::Values;
}

impl OrdinalLookup for &OrdinalMap {
  type Values = SegmentToGlobalOrds;

  fn get_global_ords(&self, segment_index: usize) -> &Self::Values {
    OrdinalMap::get_global_ords(self, segment_index)
  }
}

impl OrdinalLookup for Identity {
  type Values = Identity;

  fn get_global_ords(&self, _segment_index: usize) -> &Self::Values {
    self
  }
}
