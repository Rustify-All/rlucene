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
use crate::core::index::BytesRef;
use crate::core::index::doc_values::DocValues;
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::sorted_doc_values_terms_enum::SortedDocValuesTermsEnum;
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, NO_MORE_DOCS,
};
use crate::core::util::bit_set::BitSet;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::join::{BlockJoinSelector, BlockJoinSelectorType};
use crate::test_framework::core::util::lucene_test_case::random;
use rand::{Rng, RngExt};

#[test]
fn test_docs_with_value() -> Result<()> {
  let mut parents = FixedBitSet::new(20);
  parents.set(0)?;
  parents.set(5)?;
  parents.set(6)?;
  parents.set(10)?;
  parents.set(15)?;
  parents.set(19)?;

  let mut children = FixedBitSet::new(20);
  children.set(2)?;
  children.set(3)?;
  children.set(4)?;
  children.set(12)?;
  children.set(17)?;

  let mut child_docs_with_value = FixedBitSet::new(20);
  child_docs_with_value.set(2)?;
  child_docs_with_value.set(3)?;
  child_docs_with_value.set(4)?;
  child_docs_with_value.set(8)?;
  child_docs_with_value.set(16)?;

  let docs_with_value = BlockJoinSelector::wrap(&child_docs_with_value, &parents, &children);
  assert!(!docs_with_value.get(0)?);
  assert!(docs_with_value.get(5)?);
  assert!(!docs_with_value.get(6)?);
  assert!(!docs_with_value.get(10)?);
  assert!(!docs_with_value.get(15)?);
  assert!(!docs_with_value.get(19)?);
  Ok(())
}

fn assert_no_more_doc(
  sdv: &mut impl DocValuesIterator,
  max_doc: i32,
  r: &mut impl Rng,
) -> Result<()> {
  if r.random() {
    assert_eq!(NO_MORE_DOCS, sdv.next_doc()?);
  } else if r.random() {
    assert_eq!(
      NO_MORE_DOCS,
      sdv.advance(sdv.doc_id() + r.random_range(0..max_doc - sdv.doc_id()))?
    );
  } else {
    let no_match_doc = sdv.doc_id() + r.random_range(0..max_doc - sdv.doc_id() - 1) + 1;
    assert!(!advance_exact(sdv, no_match_doc)?);
    assert_eq!(no_match_doc, sdv.doc_id());
    if r.random() {
      assert_eq!(NO_MORE_DOCS, sdv.next_doc()?);
    }
  }
  Ok(())
}

fn next_doc(sdv: &mut impl DocValuesIterator, doc_id: i32, r: &mut impl Rng) -> Result<i32> {
  if r.random() {
    sdv.next_doc()
  } else if r.random() {
    sdv.advance(sdv.doc_id() + r.random_range(0..doc_id - sdv.doc_id() - 1) + 1)
  } else {
    if r.random() {
      let no_match_doc = sdv.doc_id() + r.random_range(0..doc_id - sdv.doc_id() - 1) + 1;
      assert!(!advance_exact(sdv, no_match_doc)?);
      assert_eq!(no_match_doc, sdv.doc_id());
    }
    assert!(advance_exact(sdv, doc_id)?);
    Ok(sdv.doc_id())
  }
}

fn advance_exact(sdv: &mut impl DocValuesIterator, target: i32) -> Result<bool> {
  sdv.advance_exact(target)
}

#[test]
fn test_sorted_selector() -> Result<()> {
  let mut parents = FixedBitSet::new(20);
  parents.set(0)?;
  parents.set(5)?;
  parents.set(6)?;
  parents.set(10)?;
  parents.set(15)?;
  parents.set(19)?;

  let mut children = FixedBitSet::new(20);
  children.set(2)?;
  children.set(3)?;
  children.set(4)?;
  children.set(12)?;
  children.set(17)?;

  let mut ords = [-1; 20];
  ords[2] = 5;
  ords[3] = 7;
  ords[4] = 3;
  ords[12] = 10;
  ords[18] = 10;

  let mut mins = BlockJoinSelector::wrap_sorted_set(
    DocValues::singleton_sorted(CannedSortedDocValues::new(&ords))?,
    BlockJoinSelectorType::MIN,
    parents.clone(),
    BlockJoinSelector::to_iter(children.clone())?,
  )?;
  let mut r = random();
  assert_eq!(5, next_doc(&mut mins, 5, &mut r)?);
  assert_eq!(3, mins.ord_value()?);
  assert_eq!(15, next_doc(&mut mins, 15, &mut r)?);
  assert_eq!(10, mins.ord_value()?);
  assert_no_more_doc(&mut mins, 20, &mut r)?;

  let mut maxs = BlockJoinSelector::wrap_sorted_set(
    DocValues::singleton_sorted(CannedSortedDocValues::new(&ords))?,
    BlockJoinSelectorType::MAX,
    parents,
    BlockJoinSelector::to_iter(children)?,
  )?;
  assert_eq!(5, next_doc(&mut maxs, 5, &mut r)?);
  assert_eq!(7, maxs.ord_value()?);
  assert_eq!(15, next_doc(&mut maxs, 15, &mut r)?);
  assert_eq!(10, maxs.ord_value()?);
  assert_no_more_doc(&mut maxs, 20, &mut r)
}

struct CannedSortedDocValues<'a> {
  ords: &'a [i32],
  doc_id: i32,
}

impl<'a> CannedSortedDocValues<'a> {
  fn new(ords: &'a [i32]) -> Self {
    Self { ords, doc_id: -1 }
  }
}

impl DocIdSetIteratorExtensions for CannedSortedDocValues<'_> {}
impl BitSetIteratorAccess for CannedSortedDocValues<'_> {}

impl DocIdSetIterator for CannedSortedDocValues<'_> {
  fn doc_id(&self) -> i32 {
    self.doc_id
  }

  fn next_doc(&mut self) -> Result<i32> {
    loop {
      self.doc_id += 1;
      if self.doc_id == self.ords.len() as i32 {
        self.doc_id = NO_MORE_DOCS;
        break;
      }
      if self.ords[self.doc_id as usize] != -1 {
        break;
      }
    }
    Ok(self.doc_id)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    if target >= self.ords.len() as i32 {
      self.doc_id = NO_MORE_DOCS;
    } else {
      self.doc_id = target;
      if self.ords[self.doc_id as usize] == -1 {
        self.next_doc()?;
      }
    }
    Ok(self.doc_id)
  }

  fn cost(&self) -> Result<i64> {
    Ok(5)
  }
}

impl DocValuesIterator for CannedSortedDocValues<'_> {
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.doc_id = target;
    Ok(self.ords[self.doc_id as usize] != -1)
  }
}

impl SortedDocValues for CannedSortedDocValues<'_> {
  type OrdValue<'a>
    = BytesRef<&'a [u8]>
  where
    Self: 'a;

  fn ord_value(&mut self) -> Result<i32> {
    debug_assert_ne!(self.ords[self.doc_id as usize], -1);
    Ok(self.ords[self.doc_id as usize])
  }

  fn lookup_ord(&mut self, _ord: i32) -> Result<Self::OrdValue<'_>> {
    Err(LuceneError::unsupported_operation(""))
  }

  fn get_value_count(&self) -> Result<i32> {
    Ok(11)
  }

  type TermsEnum<'a>
    = SortedDocValuesTermsEnum<&'a mut Self>
  where
    Self: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    self.default_terms_enum()
  }
}

#[test]
fn test_numeric_selector() -> Result<()> {
  let mut parents = FixedBitSet::new(20);
  parents.set(0)?;
  parents.set(5)?;
  parents.set(6)?;
  parents.set(10)?;
  parents.set(15)?;
  parents.set(19)?;

  let mut children = FixedBitSet::new(20);
  children.set(2)?;
  children.set(3)?;
  children.set(4)?;
  children.set(12)?;
  children.set(17)?;

  let mut longs = [0; 20];
  let mut docs_with_value = FixedBitSet::new(20);
  docs_with_value.set(2)?;
  longs[2] = 5;
  docs_with_value.set(3)?;
  longs[3] = 7;
  docs_with_value.set(4)?;
  longs[4] = 3;
  docs_with_value.set(12)?;
  longs[12] = 10;
  docs_with_value.set(18)?;
  longs[18] = 10;

  let mut mins = BlockJoinSelector::wrap_sorted_numeric(
    DocValues::singleton_numeric(CannedNumericDocValues::new(&longs, &docs_with_value))?,
    BlockJoinSelectorType::MIN,
    parents.clone(),
    BlockJoinSelector::to_iter(children.clone())?,
  )?;
  let mut r = random();
  assert_eq!(5, next_doc(&mut mins, 5, &mut r)?);
  assert_eq!(3, mins.long_value()?);
  assert_eq!(15, next_doc(&mut mins, 15, &mut r)?);
  assert_eq!(10, mins.long_value()?);
  assert_no_more_doc(&mut mins, 20, &mut r)?;

  let mut maxs = BlockJoinSelector::wrap_sorted_numeric(
    DocValues::singleton_numeric(CannedNumericDocValues::new(&longs, &docs_with_value))?,
    BlockJoinSelectorType::MAX,
    parents,
    BlockJoinSelector::to_iter(children)?,
  )?;
  assert_eq!(5, next_doc(&mut maxs, 5, &mut r)?);
  assert_eq!(7, maxs.long_value()?);
  assert_eq!(15, next_doc(&mut maxs, 15, &mut r)?);
  assert_eq!(10, maxs.long_value()?);
  assert_no_more_doc(&mut maxs, 20, &mut r)
}

struct CannedNumericDocValues<'a> {
  docs_with_value: &'a FixedBitSet,
  values: &'a [i64],
  doc_id: i32,
}

impl<'a> CannedNumericDocValues<'a> {
  fn new(values: &'a [i64], docs_with_value: &'a FixedBitSet) -> Self {
    Self {
      values,
      docs_with_value,
      doc_id: -1,
    }
  }
}

impl DocIdSetIteratorExtensions for CannedNumericDocValues<'_> {}
impl BitSetIteratorAccess for CannedNumericDocValues<'_> {}

impl DocIdSetIterator for CannedNumericDocValues<'_> {
  fn doc_id(&self) -> i32 {
    self.doc_id
  }

  fn next_doc(&mut self) -> Result<i32> {
    loop {
      self.doc_id += 1;
      if self.doc_id == self.values.len() as i32 {
        self.doc_id = NO_MORE_DOCS;
        break;
      }
      if self.docs_with_value.get(self.doc_id as usize)? {
        break;
      }
    }
    Ok(self.doc_id)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    if target >= self.values.len() as i32 {
      self.doc_id = NO_MORE_DOCS;
      Ok(self.doc_id)
    } else {
      self.doc_id = target - 1;
      self.next_doc()
    }
  }

  fn cost(&self) -> Result<i64> {
    Ok(5)
  }
}

impl DocValuesIterator for CannedNumericDocValues<'_> {
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.doc_id = target;
    self.docs_with_value.get(self.doc_id as usize)
  }
}

impl NumericDocValues for CannedNumericDocValues<'_> {
  fn long_value(&mut self) -> Result<i64> {
    Ok(self.values[self.doc_id as usize])
  }
}
