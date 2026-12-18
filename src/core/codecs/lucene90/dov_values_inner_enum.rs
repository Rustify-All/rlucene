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
use crate::core::codecs::dummy::dummy_sorted_doc_values::DummySortedDocValues;
use crate::core::codecs::indexed_disi::IndexedDISIImpl;
use crate::core::codecs::lucene90::lucene90_doc_values_producer::{
  BaseSortedDocValuesOrdinals, DenseBaseSortedDocValues, DenseBinaryDocValuesBase,
  DenseBinaryDocValuesBaseImpl, DenseBinaryDocValuesBaseImpl1, DenseNumericDocValues,
  DenseNumericDocValuesBase, DenseNumericDocValuesBaseImpl, DenseNumericDocValuesBaseImpl1,
  DenseNumericDocValuesBaseImpl2, DenseNumericDocValuesBaseImpl3, DenseNumericDocValuesBaseImpl4,
  LongValuesImpl, LongValuesImpl1, LongValuesImpl2, LongValuesImpl3, LongValuesImpl4,
  SparseBaseSortedDocValues, SparseBinaryDocValuesBaseImpl, SparseBinaryDocValuesBaseImpl1,
  SparseNumericDocValues, SparseNumericDocValuesBase, SparseNumericDocValuesBaseImpl,
  SparseNumericDocValuesBaseImpl1, SparseNumericDocValuesBaseImpl2,
  SparseNumericDocValuesBaseImpl3, SparseNumericDocValuesBaseImpl4,
};
use crate::core::codecs::lucene90_doc_values_producer::{
  BaseSortedSetDocValuesOrdinals, DenseBaseSortedSetDocValues, SparseBaseSortedSetDocValues,
  SparseBinaryDocValuesBase,
};
use crate::core::index::BytesRef;
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::dummy::dummy_terms_enum::DummyTermsEnum;
use crate::core::index::numeric_doc_values::NumericDocValuesVisitor;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::sorted_set_doc_values::SortedSetDocValues;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::store::IndexInput;
use crate::core::store::random_access_input::RandomAccessInput;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::long_values::{LongValues, Zeroes};
use crate::core::util::packed::direct_reader::{
  DirectPackedReader1, DirectPackedReader2, DirectPackedReader4, DirectPackedReader8,
  DirectPackedReader12, DirectPackedReader16, DirectPackedReader20, DirectPackedReader24,
  DirectPackedReader28, DirectPackedReader32, DirectPackedReader40, DirectPackedReader48,
  DirectPackedReader56, DirectPackedReader64, LongValuesImpl as DirectLongValuesImpl,
};
use std::borrow::Cow;

pub enum BaseSortedDocValuesEnum<I>
where
  I: IndexInput,
{
  Dense(DenseBaseSortedDocValues<I::RandomAccessSlice>),
  Sparse(SparseBaseSortedDocValues<I>),
  Impl(BaseSortedDocValuesOrdinals<I>),
}

impl<I> DocValuesIterator for BaseSortedDocValuesEnum<I>
where
  I: IndexInput,
{
  #[inline(always)]
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    match self {
      Self::Dense(sub) => sub.advance_exact(target),
      Self::Sparse(sub) => sub.advance_exact(target),
      Self::Impl(sub) => sub.advance_exact(target),
    }
  }
}

impl<I> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for BaseSortedDocValuesEnum<I>
where
  I: IndexInput,
{
}
impl<I> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for BaseSortedDocValuesEnum<I>
where
  I: IndexInput,
{
}

impl<I> DocIdSetIterator for BaseSortedDocValuesEnum<I>
where
  I: IndexInput,
{
  fn doc_id(&self) -> i32 {
    match self {
      Self::Dense(sub) => sub.doc_id(),
      Self::Sparse(sub) => sub.doc_id(),
      Self::Impl(sub) => sub.doc_id(),
    }
  }

  #[inline(always)]
  fn next_doc(&mut self) -> Result<i32> {
    match self {
      Self::Dense(sub) => sub.next_doc(),
      Self::Sparse(sub) => sub.next_doc(),
      Self::Impl(sub) => sub.next_doc(),
    }
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::Dense(sub) => sub.advance(target),
      Self::Sparse(sub) => sub.advance(target),
      Self::Impl(sub) => sub.advance(target),
    }
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::Dense(sub) => sub.advance(target),
      Self::Sparse(sub) => sub.advance(target),
      Self::Impl(sub) => sub.advance(target),
    }
  }

  fn cost(&self) -> Result<i64> {
    match self {
      Self::Dense(sub) => sub.cost(),
      Self::Sparse(sub) => sub.cost(),
      Self::Impl(sub) => sub.cost(),
    }
  }
}

impl<I> SortedDocValues for BaseSortedDocValuesEnum<I>
where
  I: IndexInput,
{
  type OrdValue<'a>
    = Cow<'a, BytesRef<Vec<u8>>>
  where
    Self: 'a;

  #[inline(always)]
  fn ord_value(&mut self) -> Result<i32> {
    Ok(match self {
      Self::Dense(sub) => sub.ord_value()?,
      Self::Sparse(sub) => sub.ord_value()?,
      Self::Impl(sub) => sub.ord_value()?,
    })
  }

  type TermsEnum<'a>
    = DummyTermsEnum
  where
    I: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    Err(LuceneError::unsupported_operation(""))
  }
}

pub enum BaseSortedSetDocValuesEnum<I>
where
  I: IndexInput,
{
  Dense(DenseBaseSortedSetDocValues<I::RandomAccessSlice>),
  Sparse(SparseBaseSortedSetDocValues<I>),
  Impl(BaseSortedSetDocValuesOrdinals<I>),
}

impl<I> DocValuesIterator for BaseSortedSetDocValuesEnum<I>
where
  I: IndexInput,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    match self {
      Self::Dense(sub) => sub.advance_exact(target),
      Self::Sparse(sub) => sub.advance_exact(target),
      Self::Impl(sub) => sub.advance_exact(target),
    }
  }
}

impl<I> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for BaseSortedSetDocValuesEnum<I>
where
  I: IndexInput,
{
}
impl<I> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for BaseSortedSetDocValuesEnum<I>
where
  I: IndexInput,
{
}

impl<I> DocIdSetIterator for BaseSortedSetDocValuesEnum<I>
where
  I: IndexInput,
{
  fn doc_id(&self) -> i32 {
    match self {
      Self::Dense(sub) => sub.doc_id(),
      Self::Sparse(sub) => sub.doc_id(),
      Self::Impl(sub) => sub.doc_id(),
    }
  }

  fn next_doc(&mut self) -> Result<i32> {
    match self {
      Self::Dense(sub) => sub.next_doc(),
      Self::Sparse(sub) => sub.next_doc(),
      Self::Impl(sub) => sub.next_doc(),
    }
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::Dense(sub) => sub.advance(target),
      Self::Sparse(sub) => sub.advance(target),
      Self::Impl(sub) => sub.advance(target),
    }
  }

  fn cost(&self) -> Result<i64> {
    match self {
      Self::Dense(sub) => sub.cost(),
      Self::Sparse(sub) => sub.cost(),
      Self::Impl(sub) => sub.cost(),
    }
  }
}

impl<I> SortedSetDocValues for BaseSortedSetDocValuesEnum<I>
where
  I: IndexInput,
{
  type OrdValue<'a>
    = &'a BytesRef<Vec<u8>>
  where
    Self: 'a;

  #[inline(always)]
  fn next_ord(&mut self) -> Result<i64> {
    match self {
      Self::Dense(sub) => sub.next_ord(),
      Self::Sparse(sub) => sub.next_ord(),
      Self::Impl(sub) => sub.next_ord(),
    }
  }

  #[inline(always)]
  fn doc_value_count(&mut self) -> Result<i32> {
    match self {
      Self::Dense(sub) => sub.doc_value_count(),
      Self::Sparse(sub) => sub.doc_value_count(),
      Self::Impl(sub) => sub.doc_value_count(),
    }
  }
  type TermsEnum<'a>
    = DummyTermsEnum
  where
    I: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    Err(LuceneError::unsupported_operation(""))
  }

  type SortedDocValues = DummySortedDocValues;
}

pub enum SparseBinaryDocValuesBaseEnum<R> {
  Sparse(SparseBinaryDocValuesBaseImpl<R>),
  Sparse1(SparseBinaryDocValuesBaseImpl1<R>),
}

impl<I> SparseBinaryDocValuesBase<I> for SparseBinaryDocValuesBaseEnum<I::RandomAccessSlice>
where
  I: IndexInput,
{
  fn binary_value(
    &self,
    disi: &IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
  ) -> Result<Cow<'_, [u8]>> {
    match self {
      SparseBinaryDocValuesBaseEnum::Sparse(sub) => <SparseBinaryDocValuesBaseImpl<
        I::RandomAccessSlice,
      > as SparseBinaryDocValuesBase<I>>::binary_value(
        sub, disi
      ),
      SparseBinaryDocValuesBaseEnum::Sparse1(sub) => <SparseBinaryDocValuesBaseImpl1<
        I::RandomAccessSlice,
      > as SparseBinaryDocValuesBase<I>>::binary_value(
        sub, disi
      ),
    }
  }
}

pub enum DenseBinaryDocValuesBaseEnum<R> {
  Dense(DenseBinaryDocValuesBaseImpl<R>),
  Dense1(DenseBinaryDocValuesBaseImpl1<R>),
}

impl<R> DenseBinaryDocValuesBase for DenseBinaryDocValuesBaseEnum<R>
where
  R: RandomAccessInput,
{
  fn binary_value(&self, doc: i32) -> Result<Cow<'_, [u8]>> {
    match self {
      DenseBinaryDocValuesBaseEnum::Dense(sub) => sub.binary_value(doc),
      DenseBinaryDocValuesBaseEnum::Dense1(sub) => sub.binary_value(doc),
    }
  }
}
pub enum LongValuesEnums<R> {
  Constant(LongValuesImpl),
  Block(LongValuesImpl1<R>),
  Table(LongValuesImpl2<R>),
  Gcd(LongValuesImpl3<R>),
  Delta(LongValuesImpl4<R>),
  Direct1(DirectPackedReader1<R>),
  Direct2(DirectPackedReader2<R>),
  Direct4(DirectPackedReader4<R>),
  Direct8(DirectPackedReader8<R>),
  Direct12(DirectPackedReader12<R>),
  Direct16(DirectPackedReader16<R>),
  Direct20(DirectPackedReader20<R>),
  Direct24(DirectPackedReader24<R>),
  Direct28(DirectPackedReader28<R>),
  Direct32(DirectPackedReader32<R>),
  Direct40(DirectPackedReader40<R>),
  Direct48(DirectPackedReader48<R>),
  Direct56(DirectPackedReader56<R>),
  Direct64(DirectPackedReader64<R>),
  Merge(DirectLongValuesImpl<R>),
  Zeroes(Zeroes),
}

impl<R> LongValues for LongValuesEnums<R>
where
  R: RandomAccessInput,
{
  fn get_mut(&mut self, index: usize) -> Result<i64> {
    match self {
      Self::Constant(values) => values.get(index),
      Self::Block(values) => values.get_mut(index),
      Self::Table(values) => values.get_mut(index),
      Self::Gcd(values) => values.get_mut(index),
      Self::Delta(values) => values.get_mut(index),
      Self::Direct1(values) => values.get(index),
      Self::Direct2(values) => values.get(index),
      Self::Direct4(values) => values.get(index),
      Self::Direct8(values) => values.get(index),
      Self::Direct12(values) => values.get(index),
      Self::Direct16(values) => values.get(index),
      Self::Direct20(values) => values.get(index),
      Self::Direct24(values) => values.get(index),
      Self::Direct28(values) => values.get(index),
      Self::Direct32(values) => values.get(index),
      Self::Direct40(values) => values.get(index),
      Self::Direct48(values) => values.get(index),
      Self::Direct56(values) => values.get(index),
      Self::Direct64(values) => values.get(index),
      Self::Merge(values) => values.get_mut(index),
      Self::Zeroes(values) => values.get(index),
    }
  }

  fn get(&self, index: usize) -> Result<i64> {
    match self {
      Self::Constant(values) => values.get(index),
      Self::Block(values) => values.get(index),
      Self::Table(values) => values.get(index),
      Self::Gcd(values) => values.get(index),
      Self::Delta(values) => values.get(index),
      Self::Direct1(values) => values.get(index),
      Self::Direct2(values) => values.get(index),
      Self::Direct4(values) => values.get(index),
      Self::Direct8(values) => values.get(index),
      Self::Direct12(values) => values.get(index),
      Self::Direct16(values) => values.get(index),
      Self::Direct20(values) => values.get(index),
      Self::Direct24(values) => values.get(index),
      Self::Direct28(values) => values.get(index),
      Self::Direct32(values) => values.get(index),
      Self::Direct40(values) => values.get(index),
      Self::Direct48(values) => values.get(index),
      Self::Direct56(values) => values.get(index),
      Self::Direct64(values) => values.get(index),
      Self::Merge(values) => values.get(index),
      Self::Zeroes(values) => values.get(index),
    }
  }
}

// Use the same variant declarations for ordinary reads and concrete cursor visits.
macro_rules! sparse_numeric_decoders {
  ($r:ident; $($variant:ident($decoder:ty)),+ $(,)?) => {
    pub enum SparseNumericDocValuesSubEnum<$r> {
      $($variant($decoder)),+
    }

    impl<I: IndexInput> SparseNumericDocValuesBase<I>
      for SparseNumericDocValuesSubEnum<I::RandomAccessSlice>
    {
      fn long_value(
        &mut self,
        disi: &IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
      ) -> Result<i64> {
        match self {
          $(Self::$variant(sub) => SparseNumericDocValuesBase::<I>::long_value(sub, disi)),+
        }
      }
    }

    impl<$r: RandomAccessInput> SparseNumericDocValuesSubEnum<$r> {
      pub(super) fn visit<I, V>(
        &mut self,
        disi: &mut IndexedDISIImpl<I::IndexInput, $r>,
        visitor: V,
      ) -> V::Output
      where
        I: IndexInput<RandomAccessSlice = $r>,
        V: NumericDocValuesVisitor,
      {
        match self {
          $(Self::$variant(sub) => visitor.visit(Some(
            &mut SparseNumericDocValues::<I, _, _>::new(sub, disi),
          ))),+
        }
      }
    }
  };
}

sparse_numeric_decoders! {
  R;
  Sparse(SparseNumericDocValuesBaseImpl),
  Sparse1(SparseNumericDocValuesBaseImpl1<R>),
  Sparse2(SparseNumericDocValuesBaseImpl2<R>),
  Sparse3(SparseNumericDocValuesBaseImpl3<R>),
  Sparse4(SparseNumericDocValuesBaseImpl4<R>),
}

macro_rules! dense_numeric_decoders {
  ($r:ident; $($variant:ident($decoder:ty)),+ $(,)?) => {
    pub enum DenseNumericDocValuesSubEnum<$r> {
      $($variant($decoder)),+
    }

    impl<$r: RandomAccessInput> DenseNumericDocValuesBase for DenseNumericDocValuesSubEnum<$r> {
      #[inline(always)]
      fn long_value(&mut self, doc: i32) -> Result<i64> {
        match self {
          $(Self::$variant(sub) => sub.long_value(doc)),+
        }
      }
    }

    impl<$r: RandomAccessInput> DenseNumericDocValuesSubEnum<$r> {
      pub(super) fn visit<V: NumericDocValuesVisitor>(
        &mut self,
        max_doc: i32,
        doc: &mut i32,
        visitor: V,
      ) -> V::Output {
        match self {
          $(Self::$variant(sub) => visitor.visit(Some(
            &mut DenseNumericDocValues::<$r, _, _>::new(sub, max_doc, doc),
          ))),+
        }
      }
    }
  };
}

dense_numeric_decoders! {
  R;
  Dense(DenseNumericDocValuesBaseImpl),
  Dense1(DenseNumericDocValuesBaseImpl1<R>),
  Dense2(DenseNumericDocValuesBaseImpl2<R>),
  Dense3(DenseNumericDocValuesBaseImpl3<R>),
  Dense4(DenseNumericDocValuesBaseImpl4<R>),
}
