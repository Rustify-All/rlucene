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
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::sorted_doc_values_terms_enum::SortedDocValuesTermsEnum;
use crate::core::search::conjunction_disi::{ConjunctionDISI, ConjunctionDISIEnum};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorEnum2, DocIdSetIteratorExtensions,
  NO_MORE_DOCS,
};
use crate::core::util::bit_set::BitSet;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::join::block_join_selector::BlockJoinSelectorType;

// The iterator stores just the accumulated value. Each operation borrows the
// doc values cursor from the conjunction, without a reference back to its owner.
pub(super) trait Accumulator<V> {
  type Value: Copy;

  fn reset(values: &mut V) -> Result<Self::Value>;

  fn increment(value: Self::Value, values: &mut V) -> Result<Self::Value>;
}

/// Sorted values selected from the children of each parent document.
pub struct SortedDVs<V: SortedDocValues, P, C, const MIN: bool> {
  iter: ToParentDocValues<V, P, C, Self>,
}

impl<V: SortedDocValues, P: BitSet, C: DocIdSetIterator, const MIN: bool> SortedDVs<V, P, C, MIN> {
  fn new(
    values: V,
    _selection: BlockJoinSelectorType<MIN>,
    parents: P,
    children: C,
  ) -> Result<Self> {
    Ok(Self {
      iter: ToParentDocValues::new(values, parents, children, -1)?,
    })
  }
}

impl<V: SortedDocValues, P, C, const MIN: bool> Accumulator<V> for SortedDVs<V, P, C, MIN> {
  type Value = i32;

  fn reset(values: &mut V) -> Result<i32> {
    values.ord_value()
  }

  fn increment(ord: i32, values: &mut V) -> Result<i32> {
    Ok(if MIN {
      ord.min(values.ord_value()?)
    } else {
      ord.max(values.ord_value()?)
    })
  }
}

impl<V: SortedDocValues, P, C, const MIN: bool> DocIdSetIteratorExtensions
  for SortedDVs<V, P, C, MIN>
{
}
impl<V: SortedDocValues, P, C, const MIN: bool> BitSetIteratorAccess for SortedDVs<V, P, C, MIN> {}

impl<V: SortedDocValues, P: BitSet, C: DocIdSetIterator, const MIN: bool> DocIdSetIterator
  for SortedDVs<V, P, C, MIN>
{
  fn doc_id(&self) -> i32 {
    self.iter.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.iter.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.iter.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.iter.values()?.cost()
  }
}

impl<V: SortedDocValues, P: BitSet, C: DocIdSetIterator, const MIN: bool> DocValuesIterator
  for SortedDVs<V, P, C, MIN>
{
  fn advance_exact(&mut self, target_parent_doc_id: i32) -> Result<bool> {
    self.iter.advance_exact(target_parent_doc_id)
  }
}

impl<V: SortedDocValues, P: BitSet, C: DocIdSetIterator, const MIN: bool> SortedDocValues
  for SortedDVs<V, P, C, MIN>
{
  type OrdValue<'a>
    = V::OrdValue<'a>
  where
    Self: 'a;

  fn ord_value(&mut self) -> Result<i32> {
    Ok(self.iter.collector)
  }

  fn lookup_ord(&mut self, ord: i32) -> Result<Self::OrdValue<'_>> {
    self.iter.values_mut()?.lookup_ord(ord)
  }

  fn get_value_count(&self) -> Result<i32> {
    self.iter.values()?.get_value_count()
  }

  type TermsEnum<'a>
    = SortedDocValuesTermsEnum<&'a mut Self>
  where
    Self: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    self.default_terms_enum()
  }
}

/// Numeric values selected from the children of each parent document.
pub struct NumDV<V: NumericDocValues, P, C, const MIN: bool> {
  iter: ToParentDocValues<V, P, C, Self>,
}

impl<V: NumericDocValues, P: BitSet, C: DocIdSetIterator, const MIN: bool> NumDV<V, P, C, MIN> {
  fn new(
    values: V,
    _selection: BlockJoinSelectorType<MIN>,
    parents: P,
    children: C,
  ) -> Result<Self> {
    Ok(Self {
      iter: ToParentDocValues::new(values, parents, children, 0)?,
    })
  }
}

impl<V: NumericDocValues, P, C, const MIN: bool> Accumulator<V> for NumDV<V, P, C, MIN> {
  type Value = i64;

  fn reset(values: &mut V) -> Result<i64> {
    values.long_value()
  }

  fn increment(value: i64, values: &mut V) -> Result<i64> {
    Ok(if MIN {
      value.min(values.long_value()?)
    } else {
      value.max(values.long_value()?)
    })
  }
}

impl<V: NumericDocValues, P, C, const MIN: bool> DocIdSetIteratorExtensions
  for NumDV<V, P, C, MIN>
{
}
impl<V: NumericDocValues, P, C, const MIN: bool> BitSetIteratorAccess for NumDV<V, P, C, MIN> {}

impl<V: NumericDocValues, P: BitSet, C: DocIdSetIterator, const MIN: bool> DocIdSetIterator
  for NumDV<V, P, C, MIN>
{
  fn next_doc(&mut self) -> Result<i32> {
    self.iter.next_doc()
  }

  fn advance(&mut self, target_parent_doc_id: i32) -> Result<i32> {
    self.iter.advance(target_parent_doc_id)
  }

  fn doc_id(&self) -> i32 {
    self.iter.doc_id()
  }

  fn cost(&self) -> Result<i64> {
    self.iter.values()?.cost()
  }
}

impl<V: NumericDocValues, P: BitSet, C: DocIdSetIterator, const MIN: bool> DocValuesIterator
  for NumDV<V, P, C, MIN>
{
  fn advance_exact(&mut self, target_parent_doc_id: i32) -> Result<bool> {
    self.iter.advance_exact(target_parent_doc_id)
  }
}

impl<V: NumericDocValues, P: BitSet, C: DocIdSetIterator, const MIN: bool> NumericDocValues
  for NumDV<V, P, C, MIN>
{
  fn long_value(&mut self) -> Result<i64> {
    Ok(self.iter.collector)
  }
}

pub(super) struct ToParentDocValues<V, P, C, A: Accumulator<V>> {
  parents: P,
  doc_id: i32,
  collector: A::Value,
  seen: bool,
  child_with_values: ConjunctionDISIEnum<DocIdSetIteratorEnum2<C, V>>,
}

impl<V: DocIdSetIterator, P: BitSet, C: DocIdSetIterator, A: Accumulator<V>>
  ToParentDocValues<V, P, C, A>
{
  fn new(values: V, parents: P, children: C, collect: A::Value) -> Result<Self> {
    let child_with_values = ConjunctionDISI::create_conjunction(vec![
      DocIdSetIteratorEnum2::A(children),
      DocIdSetIteratorEnum2::B(values),
    ])?;
    Ok(Self {
      parents,
      doc_id: -1,
      child_with_values,
      collector: collect,
      seen: false,
    })
  }

  // Input indices are stable even when the conjunction orders its leads by cost.
  fn values(&self) -> Result<&V> {
    let DocIdSetIteratorEnum2::B(values) = self.child_with_values.iterator_at(1) else {
      return Err(LuceneError::illegal_state(
        "Expected doc values as the second conjunction iterator",
      ));
    };
    Ok(values)
  }

  fn values_mut(&mut self) -> Result<&mut V> {
    let DocIdSetIteratorEnum2::B(values) = self.child_with_values.iterator_at_mut(1) else {
      return Err(LuceneError::illegal_state(
        "Expected doc values as the second conjunction iterator",
      ));
    };
    Ok(values)
  }
}

impl<V, P, C, A: Accumulator<V>> DocIdSetIteratorExtensions for ToParentDocValues<V, P, C, A> {}
impl<V, P, C, A: Accumulator<V>> BitSetIteratorAccess for ToParentDocValues<V, P, C, A> {}

impl<V: DocIdSetIterator, P: BitSet, C: DocIdSetIterator, A: Accumulator<V>> DocIdSetIterator
  for ToParentDocValues<V, P, C, A>
{
  fn doc_id(&self) -> i32 {
    self.doc_id
  }

  fn next_doc(&mut self) -> Result<i32> {
    debug_assert_ne!(self.doc_id, NO_MORE_DOCS);

    debug_assert!(self.child_with_values.doc_id() != self.doc_id || self.doc_id == -1);
    if self.child_with_values.doc_id() < self.doc_id || self.doc_id == -1 {
      self.child_with_values.next_doc()?;
    }
    if self.child_with_values.doc_id() == NO_MORE_DOCS {
      self.doc_id = NO_MORE_DOCS;
      return Ok(self.doc_id);
    }

    debug_assert!(!self.parents.get(self.child_with_values.doc_id() as usize)?);

    let next_parent_doc_id = self
      .parents
      .next_set_bit(self.child_with_values.doc_id() as usize) as i32;
    self.collector = A::reset(self.values_mut()?)?;
    self.seen = true;

    loop {
      let child_doc_id = self.child_with_values.next_doc()?;
      debug_assert_ne!(child_doc_id, next_parent_doc_id);
      if child_doc_id > next_parent_doc_id {
        break;
      }
      self.collector = A::increment(self.collector, self.values_mut()?)?;
    }
    self.doc_id = next_parent_doc_id;
    Ok(self.doc_id)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    if target >= self.parents.length() as i32 {
      self.doc_id = NO_MORE_DOCS;
      return Ok(self.doc_id);
    }
    if target == 0 {
      debug_assert_eq!(self.doc_id(), -1);
      return self.next_doc();
    }
    let prev_parent_doc_id = self
      .parents
      .prev_set_bit((target - 1) as usize)
      .map_or(-1, |doc| doc as i32);
    if self.child_with_values.doc_id() <= prev_parent_doc_id {
      self.child_with_values.advance(prev_parent_doc_id + 1)?;
    }
    self.next_doc()
  }

  fn cost(&self) -> Result<i64> {
    Ok(0)
  }
}

impl<V: DocIdSetIterator, P: BitSet, C: DocIdSetIterator, A: Accumulator<V>> DocValuesIterator
  for ToParentDocValues<V, P, C, A>
{
  fn advance_exact(&mut self, target_parent_doc_id: i32) -> Result<bool> {
    if target_parent_doc_id < self.doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "target must be after the current document: current={} target={target_parent_doc_id}",
        self.doc_id
      )));
    }
    let previous_doc_id = self.doc_id;
    self.doc_id = target_parent_doc_id;
    if target_parent_doc_id == previous_doc_id {
      return Ok(self.seen); // ord != -1; rlly???
    }
    self.doc_id = target_parent_doc_id;
    self.seen = false;
    // ord = -1;
    if !self.parents.get(target_parent_doc_id as usize)? {
      return Ok(false);
    }
    let prev_parent_doc_id = if self.doc_id == 0 {
      -1
    } else {
      self
        .parents
        .prev_set_bit((self.doc_id - 1) as usize)
        .map_or(-1, |doc| doc as i32)
    };
    let mut child_doc = self.child_with_values.doc_id();
    if child_doc <= prev_parent_doc_id {
      child_doc = self.child_with_values.advance(prev_parent_doc_id + 1)?;
    }
    if child_doc >= self.doc_id {
      return Ok(false);
    }

    if self.child_with_values.doc_id() < self.doc_id {
      self.collector = A::reset(self.values_mut()?)?;
      self.seen = true;
      self.child_with_values.next_doc()?;
    }

    if !self.seen {
      return Ok(false);
    }

    let mut doc = self.child_with_values.doc_id();
    while doc < self.doc_id {
      self.collector = A::increment(self.collector, self.values_mut()?)?;
      doc = self.child_with_values.next_doc()?;
    }
    Ok(true)
  }
}

impl<V: NumericDocValues, P: BitSet, C: DocIdSetIterator, const MIN: bool>
  ToParentDocValues<V, P, C, NumDV<V, P, C, MIN>>
{
  pub(super) fn wrap_numeric(
    values: V,
    selection: BlockJoinSelectorType<MIN>,
    parents: P,
    children: C,
  ) -> Result<NumDV<V, P, C, MIN>> {
    NumDV::new(values, selection, parents, children)
  }
}

impl<V: SortedDocValues, P: BitSet, C: DocIdSetIterator, const MIN: bool>
  ToParentDocValues<V, P, C, SortedDVs<V, P, C, MIN>>
{
  pub(super) fn wrap_sorted(
    values: V,
    selection: BlockJoinSelectorType<MIN>,
    parents: P,
    children: C,
  ) -> Result<SortedDVs<V, P, C, MIN>> {
    SortedDVs::new(values, selection, parents, children)
  }
}
