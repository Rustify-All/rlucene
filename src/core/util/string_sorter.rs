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
use crate::core::index::{BytesRef, BytesRefBuilder};
use crate::core::util::bytes_ref_comparator::{BYTES_REF_COMPARATOR_TYPE, BytesRefComparator};
use crate::core::util::error::lucene_error::Result;
use crate::core::util::intro_sorter::IntroSorter;
use crate::core::util::{MSBRadixSorter, MSBRadixSorterBase, Sorter};

/// A [`BytesRef`] sorter that attempts to use an efficient radix sorter if
/// [`StringSorter::compare`] is a [`BytesRefComparator`]. Otherwise, it falls
/// back to [`StringSorterBase::fall_back_sorter`].
///
/// # Note
/// - This is an internal API and is not intended for external use.
pub(crate) struct StringSorter<T: StringSorterBase, C> {
  delegate: T,
  scratch1: BytesRefBuilder<Vec<u8>>,
  scratch2: BytesRefBuilder<Vec<u8>>,
  scratch_bytes1: BytesRef<T::Bytes>,
  scratch_bytes2: BytesRef<T::Bytes>,
  pivot_builder: BytesRefBuilder<Vec<u8>>,
  pivot: BytesRef<T::Bytes>,
  cmp: C,
}

impl<T, C> StringSorter<T, C>
where
  T: StringSorterBase,
  C: BytesRefComparator<T::Bytes>,
{
  pub fn new(delegate: T, cmp: C) -> StringSorter<T, C> {
    StringSorter {
      delegate,
      scratch1: BytesRefBuilder::default(),
      scratch2: BytesRefBuilder::default(),
      scratch_bytes1: BytesRef::default(),
      scratch_bytes2: BytesRef::default(),
      pivot_builder: BytesRefBuilder::default(),
      pivot: BytesRef::default(),
      cmp,
    }
  }
  #[cfg(test)]
  pub fn get_delegate(&self) -> &T {
    &self.delegate
  }
}

impl<T, C> Sorter for StringSorter<T, C>
where
  T: StringSorterBase,
  C: BytesRefComparator<T::Bytes>,
{
  fn compare(&mut self, i: usize, j: usize) -> Result<i32> {
    self
      .delegate
      .get(&mut self.scratch1, &mut self.scratch_bytes1, i)?;
    self
      .delegate
      .get(&mut self.scratch2, &mut self.scratch_bytes2, j)?;
    self.cmp.compare(&self.scratch_bytes1, &self.scratch_bytes2)
  }

  fn swap(&mut self, i: usize, j: usize) -> Result<()> {
    self.delegate.swap(i, j)
  }

  fn sort(&mut self, from: usize, to: usize) -> Result<()> {
    // Use radix sorting only when the comparator orders individual bytes.
    // Comparators with different ordering semantics must specify a distinct
    // TYPE so they use the comparison-based fallback.
    if C::TYPE.eq(BYTES_REF_COMPARATOR_TYPE) {
      self.delegate.radix_sorter(&mut self.cmp).sort(from, to)
    } else {
      self
        .delegate
        .fall_back_sorter(
          &mut self.cmp,
          None,
          &mut self.scratch1,
          &mut self.scratch2,
          &mut self.pivot_builder,
          &mut self.scratch_bytes1,
          &mut self.scratch_bytes2,
          &mut self.pivot,
        )
        .sort(from, to)
    }
  }
}

/// A most-significant-byte radix sorter for `BytesRef` values.
pub struct MSBStringRadixSorter<'a, T: StringSorterBase, C> {
  scratch1: BytesRefBuilder<Vec<u8>>,
  scratch_bytes1: BytesRef<T::Bytes>,
  scratch2: BytesRefBuilder<Vec<u8>>,
  scratch_bytes2: BytesRef<T::Bytes>,
  pivot_builder: BytesRefBuilder<Vec<u8>>,
  pivot: BytesRef<T::Bytes>,
  cmp: &'a mut C,
  delegate: &'a mut T,
}
impl<'a, T, C> MSBStringRadixSorter<'a, T, C>
where
  T: StringSorterBase,
  C: BytesRefComparator<T::Bytes>,
{
  pub fn new(cmp: &'a mut C, delegate: &'a mut T) -> MSBStringRadixSorter<'a, T, C> {
    MSBStringRadixSorter {
      scratch1: BytesRefBuilder::default(),
      scratch_bytes1: BytesRef::default(),
      scratch2: BytesRefBuilder::default(),
      scratch_bytes2: BytesRef::default(),
      pivot_builder: BytesRefBuilder::default(),
      pivot: BytesRef::default(),
      cmp,
      delegate,
    }
  }
}

impl<T, C> Sorter for MSBStringRadixSorter<'_, T, C>
where
  T: StringSorterBase,
  C: BytesRefComparator<T::Bytes>,
{
  fn swap(&mut self, i: usize, j: usize) -> Result<()> {
    self.delegate.swap(i, j)
  }
}

impl<T, C> MSBRadixSorterBase for MSBStringRadixSorter<'_, T, C>
where
  T: StringSorterBase,
  C: BytesRefComparator<T::Bytes>,
{
  fn byte_at(&mut self, i: usize, k: usize) -> Result<i32> {
    self
      .delegate
      .get(&mut self.scratch1, &mut self.scratch_bytes1, i)?;
    self.cmp.byte_at(&self.scratch_bytes1, k)
  }

  fn get_fallback_sorter(&mut self, k: usize, _length: usize) -> impl Sorter {
    self.delegate.fall_back_sorter(
      self.cmp,
      Some(k),
      &mut self.scratch1,
      &mut self.scratch2,
      &mut self.pivot_builder,
      &mut self.scratch_bytes1,
      &mut self.scratch_bytes2,
      &mut self.pivot,
    )
  }
}

pub struct IntroSorterImpl<'a, T: StringSorterBase, C> {
  pivot_builder: &'a mut BytesRefBuilder<Vec<u8>>,
  pivot: &'a mut BytesRef<T::Bytes>,
  scratch1: &'a mut BytesRefBuilder<Vec<u8>>,
  scratch2: &'a mut BytesRefBuilder<Vec<u8>>,
  scratch_bytes1: &'a mut BytesRef<T::Bytes>,
  scratch_bytes2: &'a mut BytesRef<T::Bytes>,
  cmp: &'a mut C,
  delegate: &'a mut T,
  k: Option<usize>,
}
impl<'a, T, C> IntroSorterImpl<'a, T, C>
where
  T: StringSorterBase,
  C: BytesRefComparator<T::Bytes>,
{
  #[allow(clippy::too_many_arguments)]
  pub fn new(
    cmp: &'a mut C,
    delegate: &'a mut T,
    k: Option<usize>,
    scratch1: &'a mut BytesRefBuilder<Vec<u8>>,
    scratch2: &'a mut BytesRefBuilder<Vec<u8>>,
    pivot_builder: &'a mut BytesRefBuilder<Vec<u8>>,
    scratch_bytes1: &'a mut BytesRef<T::Bytes>,
    scratch_bytes2: &'a mut BytesRef<T::Bytes>,
    pivot: &'a mut BytesRef<T::Bytes>,
  ) -> IntroSorterImpl<'a, T, C> {
    IntroSorterImpl {
      pivot_builder,
      pivot,
      scratch1,
      scratch2,
      scratch_bytes1,
      scratch_bytes2,
      cmp,
      delegate,
      k,
    }
  }
}
impl<T, C> Sorter for IntroSorterImpl<'_, T, C>
where
  T: StringSorterBase,
  C: BytesRefComparator<T::Bytes>,
{
  fn compare(&mut self, i: usize, j: usize) -> Result<i32> {
    self.delegate.get(self.scratch1, self.scratch_bytes1, i)?;
    self.delegate.get(self.scratch2, self.scratch_bytes2, j)?;
    match self.k {
      Some(k) => self
        .cmp
        .compare_with_offset(self.scratch_bytes1, self.scratch_bytes2, k),
      None => self.cmp.compare(self.scratch_bytes1, self.scratch_bytes2),
    }
  }

  fn swap(&mut self, i: usize, j: usize) -> Result<()> {
    self.delegate.swap(i, j)
  }

  fn set_pivot(&mut self, i: usize) -> Result<()> {
    self.delegate.get(self.pivot_builder, self.pivot, i)?;
    Ok(())
  }

  fn compare_pivot(&mut self, j: usize) -> Result<i32> {
    self.delegate.get(self.scratch1, self.scratch_bytes1, j)?;
    match self.k {
      Some(k) => self
        .cmp
        .compare_with_offset(self.pivot, self.scratch_bytes1, k),
      None => self.cmp.compare(self.pivot, self.scratch_bytes1),
    }
  }

  fn sort(&mut self, from: usize, to: usize) -> Result<()> {
    IntroSorter::sort_range(self, from, to)?;
    Ok(())
  }
}

impl<T, C> IntroSorter for IntroSorterImpl<'_, T, C>
where
  T: StringSorterBase,
  C: BytesRefComparator<T::Bytes>,
{
}

pub trait StringSorterBase: Sorter {
  /// Storage returned by `get`; borrowed storage must remain valid across swaps
  /// and subsequent reads, including while a fallback sorter holds its pivot.
  type Bytes: Default;

  fn get(
    &mut self,
    builder: &mut BytesRefBuilder<Vec<u8>>,
    result: &mut BytesRef<Self::Bytes>,
    i: usize,
  ) -> Result<()>;
  #[allow(clippy::too_many_arguments)]
  fn fall_back_sorter<'a, C>(
    &'a mut self,
    cmp: &'a mut C,
    k: Option<usize>,
    scratch1: &'a mut BytesRefBuilder<Vec<u8>>,
    scratch2: &'a mut BytesRefBuilder<Vec<u8>>,
    pivot_builder: &'a mut BytesRefBuilder<Vec<u8>>,
    scratch_bytes1: &'a mut BytesRef<Self::Bytes>,
    scratch_bytes2: &'a mut BytesRef<Self::Bytes>,
    pivot: &'a mut BytesRef<Self::Bytes>,
  ) -> impl Sorter + 'a
  where
    C: BytesRefComparator<Self::Bytes>,
    Self: Sorter + Sized,
  {
    IntroSorterImpl::new(
      cmp,
      self,
      k,
      scratch1,
      scratch2,
      pivot_builder,
      scratch_bytes1,
      scratch_bytes2,
      pivot,
    )
  }
  fn radix_sorter<'a, C>(&'a mut self, cmp: &'a mut C) -> impl Sorter + 'a
  where
    C: BytesRefComparator<Self::Bytes>,
    Self: Sorter + Sized,
  {
    let length = cmp.compared_bytes_count();
    let delegate = MSBStringRadixSorter::new(cmp, self);
    MSBRadixSorter::new(length, delegate)
  }
}
