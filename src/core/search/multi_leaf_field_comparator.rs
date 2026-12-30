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
use crate::core::search::field_comparator::FieldComparatorEnum;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_field_comparator::{
  LeafFieldComparator, LeafFieldComparatorDocIdSetIteratorRef, LeafFieldComparatorEnum,
};
use crate::core::search::scorable::Scorable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::{LuceneError, Result};

type LeafComparatorParts<'a, LR> = (
  &'a mut LeafFieldComparatorEnum<LR>,
  i32,
  &'a mut [(LeafFieldComparatorEnum<LR>, i32)],
);

pub struct MultiLeafFieldComparator<LR>
where
  LR: LeafReader,
{
  // Keep the first comparator separately to avoid indexing the array in the comparison loop.
  first_comparator: LeafFieldComparatorEnum<LR>,
  first_reverse_mul: i32,
  comparators: Vec<(LeafFieldComparatorEnum<LR>, i32)>,
}
impl<LR> MultiLeafFieldComparator<LR>
where
  LR: LeafReader,
{
  #[inline]
  pub(crate) fn new<IRC, SIM>(
    comparators: &mut [FieldComparatorEnum],
    reverse_mul: &[i32],
    context: &LeafReaderContext<LR>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self>
  where
    IRC: IndexReaderContext<LeafReader = LR>,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    if comparators.len() != reverse_mul.len() {
      return Err(LuceneError::illegal_argument(format!(
        "Must have the same number of comparators and reverse_mul, got {} and {}",
        comparators.len(),
        reverse_mul.len()
      )));
    }

    // Declare the remaining comparators first so that an error still drops
    // the first comparator before any of the remaining ones.
    let mut remaining;
    let first_comparator = comparators[0].get_leaf_comparator_with_searcher(context, searcher)?;
    let first_reverse_mul = reverse_mul[0];
    remaining = Vec::with_capacity(comparators.len() - 1);
    for (comparator, &direction) in comparators[1..].iter_mut().zip(&reverse_mul[1..]) {
      remaining.push((
        comparator.get_leaf_comparator_with_searcher(context, searcher)?,
        direction,
      ));
    }
    Ok(Self {
      first_comparator,
      first_reverse_mul,
      comparators: remaining,
    })
  }
  pub(crate) fn split_first_mut(&mut self) -> LeafComparatorParts<'_, LR> {
    (
      &mut self.first_comparator,
      self.first_reverse_mul,
      &mut self.comparators,
    )
  }

  pub(crate) fn set_bottom(
    &mut self,
    slot: usize,
    comparators: &mut [FieldComparatorEnum],
  ) -> Result<()> {
    debug_assert_eq!(
      self.comparators.len() + 1,
      comparators.len(),
      "comparators length mismatch"
    );

    self
      .first_comparator
      .set_bottom(slot, &mut comparators[0])?;
    if self.comparators.is_empty() {
      return Ok(());
    }
    Self::set_remaining_bottom(&mut self.comparators, slot, &mut comparators[1..])
  }

  #[inline(never)]
  pub(crate) fn set_remaining_bottom(
    remaining: &mut [(LeafFieldComparatorEnum<LR>, i32)],
    slot: usize,
    comparators: &mut [FieldComparatorEnum],
  ) -> Result<()> {
    for ((comp, _), c) in remaining.iter_mut().zip(comparators) {
      comp.set_bottom(slot, c)?;
    }

    Ok(())
  }

  #[inline(always)]
  pub(crate) fn compare_bottom<S>(
    &mut self,
    doc: i32,
    scorer: &mut S,
    comparators: &mut [FieldComparatorEnum],
  ) -> Result<i32>
  where
    S: Scorable + ?Sized,
  {
    debug_assert_eq!(
      self.comparators.len() + 1,
      comparators.len(),
      "comparators length mismatch"
    );
    let cmp = self.first_reverse_mul
      * self
        .first_comparator
        .compare_bottom(doc, scorer, &mut comparators[0])?;
    if cmp != 0 || self.comparators.is_empty() {
      return Ok(cmp);
    }
    Self::compare_remaining_bottom(&mut self.comparators, doc, scorer, &mut comparators[1..])
  }

  // Keep the secondary comparator dispatch out of the first comparison.
  #[inline(never)]
  pub(crate) fn compare_remaining_bottom<S>(
    remaining: &mut [(LeafFieldComparatorEnum<LR>, i32)],
    doc: i32,
    scorer: &mut S,
    comparators: &mut [FieldComparatorEnum],
  ) -> Result<i32>
  where
    S: Scorable + ?Sized,
  {
    for ((comp_self, reverse), comp_arg) in remaining.iter_mut().zip(comparators) {
      let cmp = *reverse * comp_self.compare_bottom(doc, scorer, comp_arg)?;
      if cmp != 0 {
        return Ok(cmp);
      }
    }

    Ok(0)
  }

  pub(crate) fn compare_top<S>(
    &mut self,
    doc: i32,
    scorer: &mut S,
    comparators: &mut [FieldComparatorEnum],
  ) -> Result<i32>
  where
    S: Scorable + ?Sized,
  {
    debug_assert_eq!(
      self.comparators.len() + 1,
      comparators.len(),
      "comparators length mismatch"
    );

    let mut cmp = self.first_reverse_mul
      * self
        .first_comparator
        .compare_top(doc, scorer, &mut comparators[0])?;
    if cmp != 0 {
      return Ok(cmp);
    }

    for ((comp_self, reverse), comp_arg) in self
      .comparators
      .iter_mut()
      .zip(comparators.iter_mut().skip(1))
    {
      cmp = *reverse * comp_self.compare_top(doc, scorer, comp_arg)?;
      if cmp != 0 {
        return Ok(cmp);
      }
    }

    Ok(0)
  }

  pub(crate) fn copy<S>(
    &mut self,
    slot: usize,
    doc: i32,
    scorer: &mut S,
    comparators: &mut [FieldComparatorEnum],
  ) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    debug_assert_eq!(
      self.comparators.len() + 1,
      comparators.len(),
      "comparators length mismatch"
    );

    self
      .first_comparator
      .copy(slot, doc, scorer, &mut comparators[0])?;
    if self.comparators.is_empty() {
      return Ok(());
    }
    Self::copy_remaining(
      &mut self.comparators,
      slot,
      doc,
      scorer,
      &mut comparators[1..],
    )
  }

  #[inline(never)]
  pub(crate) fn copy_remaining<S>(
    remaining: &mut [(LeafFieldComparatorEnum<LR>, i32)],
    slot: usize,
    doc: i32,
    scorer: &mut S,
    comparators: &mut [FieldComparatorEnum],
  ) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    for ((comp_self, _), comp_arg) in remaining.iter_mut().zip(comparators) {
      comp_self.copy(slot, doc, scorer, comp_arg)?;
    }

    Ok(())
  }

  pub(crate) fn set_scorer<S>(
    &mut self,
    scorer: &mut S,
    comparators: &mut [FieldComparatorEnum],
  ) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    debug_assert_eq!(
      self.comparators.len() + 1,
      comparators.len(),
      "comparators length mismatch"
    );

    self
      .first_comparator
      .set_scorer(scorer, &mut comparators[0])?;
    for ((comp_self, _), comp_arg) in self
      .comparators
      .iter_mut()
      .zip(comparators.iter_mut().skip(1))
    {
      comp_self.set_scorer(scorer, comp_arg)?;
    }

    Ok(())
  }

  #[inline(always)]
  pub(crate) fn competitive_iterator(
    &mut self,
    comparators: &mut [FieldComparatorEnum],
  ) -> Result<Option<LeafFieldComparatorDocIdSetIteratorRef<'_, LR>>> {
    debug_assert!(!comparators.is_empty());
    // Only the primary sort key can skip noncompetitive documents.
    self
      .first_comparator
      .competitive_iterator(&mut comparators[0])
  }

  pub(crate) fn set_hits_threshold_reached(
    &mut self,
    comparators: &mut [FieldComparatorEnum],
  ) -> Result<()> {
    // Only the primary comparator receives the threshold notification because
    // it alone supplies the competitive iterator.
    self
      .first_comparator
      .set_hits_threshold_reached(&mut comparators[0])
  }
}
