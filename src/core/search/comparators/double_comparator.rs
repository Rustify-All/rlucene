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
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::search::comparators::numeric_comparator::{
  NumericComparator, NumericCompetitiveIterator, NumericLeafComparator,
  NumericLeafComparatorDocValues, ToLong, prepare_numeric_doc_values, set_numeric_scorer,
};
use crate::core::search::double_values::DoubleValues;
use crate::core::search::double_values_source::{
  DoubleBitsDecoder, DoubleValuesComparatorSource, DoubleValuesHolder, FieldDoubleValues,
  from_scorer,
};
use crate::core::search::field_comparator::FieldComparator;
use crate::core::search::leaf_field_comparator::LeafFieldComparator;
use crate::core::search::pruning::Pruning;
use crate::core::search::scorable::Scorable;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::numeric_utils::NumericUtils;
use crate::core::util::{CoreHelper, ToInt};
use std::sync::Arc;

/// Compares `f64` values and keeps one value per hit slot. All NaNs compare equal
/// and sort after positive infinity. Negative zero sorts before positive zero.
/// Missing values default to zero. With pruning enabled, compatible indexed points can
/// help skip documents that cannot improve the result.
pub struct DoubleComparator {
  values: smallvec::SmallVec<f64, 2>,
  top_value: f64,
  bottom: f64,
  pub(crate) base: NumericComparator<f64>,
  pub(crate) source: Option<Arc<DoubleValuesComparatorSource>>,
}

impl DoubleComparator {
  pub fn new<FName>(
    field: FName,
    num_hits: usize,
    missing_value: Option<f64>,
    reverse: bool,
    pruning: Pruning,
  ) -> Self
  where
    FName: Into<String>,
  {
    let field = field.into();
    let missing_value = missing_value.unwrap_or(0f64);
    let base = NumericComparator::new(
      field,
      missing_value,
      reverse,
      pruning,
      BitUtil::DOUBLE_BYTES,
      NumericUtils::double_to_sortable_long(missing_value),
    );
    Self {
      values: smallvec::SmallVec::from_iter(std::iter::repeat_n(0.0, num_hits)),
      top_value: 0.0,
      bottom: 0.0,
      base,
      source: None,
    }
  }
}

impl FieldComparator for DoubleComparator {
  type V = f64;
  fn compare(&self, slot1: usize, slot2: usize) -> i32 {
    let slot1_v = self.values[slot1];
    let slot2_v = self.values[slot2];
    CoreHelper::compare_f64(slot1_v, slot2_v).to_int()
  }

  fn set_top_value(&mut self, value: Self::V) -> Result<()> {
    self.base.set_top_value();
    self.top_value = value;
    Ok(())
  }

  fn value(&self, slot: usize) -> Option<Self::V> {
    Some(self.values[slot])
  }

  fn compare_values(&self, first: Option<&Self::V>, second: Option<&Self::V>) -> Result<i32> {
    match (first, second) {
      (None, None) => Ok(0),
      (None, Some(_)) => Ok(-1),
      (Some(_), None) => Ok(1),
      (Some(&first), Some(&second)) => Ok(CoreHelper::compare_f64(first, second).to_int()),
    }
  }

  type LeafFieldComparator<LR>
    = DoubleLeafComparator<LR>
  where
    LR: LeafReader;

  fn get_leaf_comparator<LR>(
    &mut self,
    context: &LeafReaderContext<LR>,
  ) -> Result<Self::LeafFieldComparator<LR>>
  where
    LR: LeafReader,
  {
    DoubleLeafComparator::new(self, context, None, None)
  }

  fn fallback_compare(&self, first: &Self::V, second: &Self::V) -> Result<i32> {
    Ok(if first.is_nan() && second.is_nan() {
      0
    } else if first.is_nan() {
      1
    } else if second.is_nan() {
      -1
    } else {
      0
    })
  }

  fn disable_skipping(&mut self) {
    self.base.disable_skipping()
  }

  fn set_single_sort(&mut self) {
    self.base.set_single_sort();
  }
}
/// Compares `f64` values on one leaf and exposes a competitive iterator when skipping
/// is available.
pub struct DoubleLeafComparator<
  LR,
  D = FieldDoubleValues<NumericLeafComparatorDocValues<LR>, DoubleBitsDecoder>,
> where
  LR: LeafReader,
  D: DoubleValues,
{
  context_reader: Option<LR>,
  base: NumericLeafComparator<
    <LR as LeafReader>::PointValues,
    D,
    DoubleConverter,
    NumericLeafComparatorDocValues<LR>,
  >,
}

impl<LR> DoubleLeafComparator<LR>
where
  LR: LeafReader,
{
  pub fn new(
    comparator: &mut DoubleComparator,
    context: &LeafReaderContext<LR>,
    doc_values: Option<NumericLeafComparatorDocValues<LR>>,
    candidate: Option<NumericLeafComparatorDocValues<LR>>,
  ) -> Result<Self> {
    let (doc_value, candidate, context_reader) =
      prepare_numeric_doc_values!(comparator.base, context, doc_values, candidate);
    Self::with_doc_values(comparator, context, doc_value, candidate, context_reader)
  }
}

impl<LR, D> DoubleLeafComparator<LR, FieldDoubleValues<D, DoubleBitsDecoder>>
where
  LR: LeafReader,
  D: NumericDocValues,
{
  pub(crate) fn with_doc_values(
    comparator: &mut DoubleComparator,
    context: &LeafReaderContext<LR>,
    doc_value: D,
    candidate: Option<NumericLeafComparatorDocValues<LR>>,
    context_reader: Option<LR>,
  ) -> Result<Self> {
    Self::with_values(
      comparator,
      context,
      FieldDoubleValues::new(doc_value, DoubleBitsDecoder),
      candidate,
      context_reader,
    )
  }
}

impl<LR: LeafReader, D: DoubleValues> DoubleLeafComparator<LR, DoubleValuesHolder<D>> {
  pub(crate) fn from_source(
    comparator: &mut DoubleComparator,
    context: &LeafReaderContext<LR>,
    values: D,
  ) -> Result<Self> {
    Self::with_values(
      comparator,
      context,
      DoubleValuesHolder { values },
      None,
      None,
    )
  }
}

impl<LR: LeafReader, D: DoubleValues> DoubleLeafComparator<LR, D> {
  fn with_values(
    comparator: &mut DoubleComparator,
    context: &LeafReaderContext<LR>,
    doc_value: D,
    candidate: Option<NumericLeafComparatorDocValues<LR>>,
    context_reader: Option<LR>,
  ) -> Result<Self> {
    let top_value = comparator.top_value;
    let base = NumericLeafComparator::with_candidate(
      context,
      &mut comparator.base,
      doc_value,
      candidate,
      DoubleConverter,
      top_value,
    )?;
    Ok(Self {
      context_reader,
      base,
    })
  }
  fn get_value_for_doc<S: Scorable + ?Sized>(
    &mut self,
    doc: i32,
    scorer: &mut S,
    comparator: &NumericComparator<f64>,
  ) -> Result<f64> {
    let doc_values = &mut self.base.doc_values;
    if doc_values.advance_exact(doc)? {
      doc_values.double_value(Some(&mut from_scorer(scorer)))
    } else {
      Ok(comparator.missing_value)
    }
  }
}

impl<LR, D> LeafFieldComparator for DoubleLeafComparator<LR, D>
where
  LR: LeafReader,
  D: DoubleValues,
{
  type FieldComparator = DoubleComparator;
  fn set_bottom(&mut self, slot: usize, comparator: &mut Self::FieldComparator) -> Result<()> {
    comparator.bottom = comparator.values[slot];
    self.base.set_bottom(
      comparator.bottom,
      comparator.top_value,
      &mut comparator.base,
      NumericComparator::doc_values_supplier(self.context_reader.as_ref()),
    )
  }

  fn compare_bottom<S>(
    &mut self,
    doc: i32,
    scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<i32>
  where
    S: Scorable + ?Sized,
  {
    let v = self.get_value_for_doc(doc, scorer, &comparator.base)?;
    Ok(CoreHelper::compare_f64(comparator.bottom, v).to_int())
  }

  fn compare_top<S>(
    &mut self,
    doc: i32,
    scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<i32>
  where
    S: Scorable + ?Sized,
  {
    let v = self.get_value_for_doc(doc, scorer, &comparator.base)?;
    Ok(CoreHelper::compare_f64(comparator.top_value, v).to_int())
  }

  fn copy<S>(
    &mut self,
    slot: usize,
    doc: i32,
    scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    let v = self.get_value_for_doc(doc, scorer, &comparator.base)?;
    comparator.values[slot] = v;
    self.base.copy(doc)
  }

  fn set_scorer<S>(&mut self, scorer: &mut S, comparator: &mut Self::FieldComparator) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    set_numeric_scorer!(self, scorer, comparator)
  }

  type DocIdSetIteratorRef<'a>
    = &'a mut NumericCompetitiveIterator<LR>
  where
    LR: 'a,
    D: 'a;

  fn competitive_iterator(
    &mut self,
    _comparator: &mut Self::FieldComparator,
  ) -> Result<Option<Self::DocIdSetIteratorRef<'_>>> {
    Ok(self.base.competitive_iterator())
  }

  fn set_hits_threshold_reached(&mut self, comparator: &mut Self::FieldComparator) -> Result<()> {
    self.base.set_hits_threshold_reached(
      comparator.bottom,
      comparator.top_value,
      &mut comparator.base,
      NumericComparator::doc_values_supplier(self.context_reader.as_ref()),
    )
  }
}
pub(crate) struct DoubleConverter;
impl ToLong for DoubleConverter {
  type V = f64;

  fn value_to_long(&self, v: Self::V) -> i64 {
    NumericUtils::double_to_sortable_long(v)
  }

  fn bytes_to_long(&self, bytes: &[u8]) -> i64 {
    NumericUtils::sortable_bytes_to_long(bytes, 0)
  }
}
