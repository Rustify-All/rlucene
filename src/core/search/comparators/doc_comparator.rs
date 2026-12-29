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
use crate::core::search::comparators::min_doc_iterator::MinDocIterator;
use crate::core::search::doc_id_set_iterator::{
  AllDISI, DocIdSetIterator, DocIdSetIteratorEnum3, EmptyDISI,
};
use crate::core::search::field_comparator::FieldComparator;
use crate::core::search::leaf_field_comparator::LeafFieldComparator;
use crate::core::search::pruning::Pruning;
use crate::core::search::scorable::Scorable;
use crate::core::util::ToInt;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Comparator that sorts by asc _doc
pub struct DocComparator {
  doc_ids: smallvec::SmallVec<i32, 2>,
  // if skipping functionality should be enabled
  enable_skipping: bool,
  bottom: i32,
  top_value: i32,
  top_value_set: bool,
  bottom_value_set: bool,
  hits_threshold_reached: bool,
}

impl DocComparator {
  /// Creates a new comparator based on document ids for `num_hits`.
  pub fn new(num_hits: usize, reverse: bool, pruning: Pruning) -> Self {
    // skipping functionality is enabled if we are sorting by _doc in asc order as a primary sort
    let enable_skipping = !reverse && pruning != Pruning::None;
    Self {
      doc_ids: smallvec::SmallVec::from_iter(std::iter::repeat_n(0, num_hits)),
      enable_skipping,
      bottom: 0,
      top_value: 0,
      top_value_set: false,
      bottom_value_set: false,
      hits_threshold_reached: false,
    }
  }
}
impl FieldComparator for DocComparator {
  type V = i32;

  fn compare(&self, slot1: usize, slot2: usize) -> i32 {
    // Nonnegative document IDs make this subtraction safe.
    self.doc_ids[slot1] - self.doc_ids[slot2]
  }

  fn set_top_value(&mut self, value: Self::V) -> Result<()> {
    self.top_value = value;
    self.top_value_set = true;
    Ok(())
  }

  fn value(&self, slot: usize) -> Option<Self::V> {
    Some(self.doc_ids[slot])
  }

  type LeafFieldComparator<LR>
    = DocLeafComparator
  where
    LR: LeafReader;

  fn get_leaf_comparator<LR>(
    &mut self,
    context: &LeafReaderContext<LR>,
  ) -> Result<Self::LeafFieldComparator<LR>>
  where
    LR: LeafReader,
  {
    // TODO: Consider translating the comparison bounds to leaf-local IDs once per segment.
    DocLeafComparator::new(context, self)
  }
}
/// DocLeafComparator with skipping functionality.
///
/// When sorting by `_doc` ascending:
///
/// - After collecting top **N** matches and enough hits, the comparator can skip all the following documents.
/// - When sorting by `_doc` ascending and a "top" document is set (after which search should start),
///   the comparator provides an iterator that can quickly skip to the desired "top" document.
pub struct DocLeafComparator {
  doc_base: i32,
  min_doc: i32,
  max_doc: i32,
  competitive_iterator: Option<DocComparatorIterator>,
}

impl DocLeafComparator {
  pub fn new<LR>(context: &LeafReaderContext<LR>, comparator: &DocComparator) -> Result<Self>
  where
    LR: LeafReader,
  {
    let doc_base = context.doc_base as i32;

    let (min_doc, max_doc, competitive_iterator) = if comparator.enable_skipping {
      // Skip documents before `top_value` and include the document at `top_value`.
      // Including `top_value` is necessary when sorting on `[_doc, other fields]`
      // in a distributed search where there are docs from different indices
      // with the same document ID.
      let min_doc = comparator.top_value;
      let max_doc = context.reader().max_doc()?;
      let it = Some(DocComparatorIterator::new(
        DocComparatorCompetitiveIterator::A(AllDISI::new(max_doc)),
      ));
      (min_doc, max_doc, it)
    } else {
      (-1, -1, None)
    };

    Ok(Self {
      doc_base,
      min_doc,
      max_doc,
      competitive_iterator,
    })
  }
  fn update_iterator(&mut self, comparator: &mut DocComparator) -> Result<()> {
    if !comparator.enable_skipping || !comparator.hits_threshold_reached {
      return Ok(());
    }

    if comparator.bottom_value_set {
      // The queue is full. Later document IDs cannot improve the ascending sort,
      // so stop collecting this leaf. TopFieldCollector can also terminate early
      // until all bulk scorers use the collector's competitive iterator.
      self.competitive_iterator = Some(DocComparatorIterator::new(
        DocComparatorCompetitiveIterator::B(EmptyDISI::default()),
      ));
    } else if comparator.top_value_set {
      // Skip to the paging boundary. A leaf ending before min_doc has no candidates.
      if self.doc_base + self.max_doc <= self.min_doc {
        self.competitive_iterator = Some(DocComparatorIterator::new(
          DocComparatorCompetitiveIterator::B(EmptyDISI::default()),
        )); // skip this segment
      } else {
        let current_doc = self
          .competitive_iterator
          .as_ref()
          .ok_or_else(|| LuceneError::illegal_state("competitive_iterator is None"))?
          .doc_id();
        let segment_min_doc = current_doc.max(self.min_doc - self.doc_base);

        self.competitive_iterator = Some(DocComparatorIterator::new(
          DocComparatorCompetitiveIterator::C(MinDocIterator::new(segment_min_doc, self.max_doc)),
        ));
      }
    }
    Ok(())
  }
}
impl LeafFieldComparator for DocLeafComparator {
  type FieldComparator = DocComparator;
  fn set_bottom(&mut self, slot: usize, comparator: &mut Self::FieldComparator) -> Result<()> {
    comparator.bottom = comparator.doc_ids[slot];
    comparator.bottom_value_set = true;
    self.update_iterator(comparator)?;
    Ok(())
  }

  fn compare_bottom<S>(
    &mut self,
    doc: i32,
    _scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<i32>
  where
    S: Scorable + ?Sized,
  {
    // Document IDs are non-negative, so the subtraction cannot overflow.
    Ok(comparator.bottom - (self.doc_base + doc))
  }

  fn compare_top<S>(
    &mut self,
    doc: i32,
    _scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<i32>
  where
    S: Scorable + ?Sized,
  {
    let doc_value = self.doc_base + doc;
    Ok(comparator.top_value.cmp(&doc_value).to_int())
  }

  fn copy<S>(
    &mut self,
    slot: usize,
    doc: i32,
    _scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    comparator.doc_ids[slot] = self.doc_base + doc;
    Ok(())
  }

  fn set_scorer<S>(&mut self, _scorer: &mut S, comparator: &mut Self::FieldComparator) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    // Recompute the competitive range for this leaf.
    self.update_iterator(comparator)?;
    Ok(())
  }

  type DocIdSetIteratorRef<'a> = &'a mut DocComparatorIterator;

  fn competitive_iterator(
    &mut self,
    _comparator: &mut Self::FieldComparator,
  ) -> Result<Option<Self::DocIdSetIteratorRef<'_>>> {
    Ok(self.competitive_iterator.as_mut())
  }

  fn set_hits_threshold_reached(&mut self, comparator: &mut Self::FieldComparator) -> Result<()> {
    comparator.hits_threshold_reached = true;
    self.update_iterator(comparator)?;
    Ok(())
  }
}

pub type DocComparatorCompetitiveIterator =
  DocIdSetIteratorEnum3<AllDISI, EmptyDISI, MinDocIterator>;
pub struct DocComparatorIterator {
  competitive_iterator: DocComparatorCompetitiveIterator,
  doc_id: i32,
}
impl DocComparatorIterator {
  pub fn new(competitive_iterator: DocComparatorCompetitiveIterator) -> Self {
    let doc_id = competitive_iterator.doc_id();
    Self {
      competitive_iterator,
      doc_id,
    }
  }
}
impl crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for DocComparatorIterator
{
}
impl crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for DocComparatorIterator {}

impl DocIdSetIterator for DocComparatorIterator {
  fn doc_id(&self) -> i32 {
    self.doc_id
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.advance(self.doc_id + 1)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.doc_id = self.competitive_iterator.advance(target)?;
    Ok(self.doc_id)
  }

  fn cost(&self) -> Result<i64> {
    self.competitive_iterator.cost()
  }
}
