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
use crate::core::index::index_reader::Identity;
use crate::core::index::vector_encoding::VectorEncoding;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::util::bits::{Bits, BitsEnum2};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::{HasIdentity, TryIntoInt};

/// Experimental trait for addressing per-document vectors indexed with
/// [`KnnFloatVectorField`](crate::core::document::knn_float_vector_field::KnnFloatVectorField) or [`KnnByteVectorField`](crate::core::document::knn_byte_vector_field::KnnByteVectorField).
pub trait KnnVectorValues {
  /// Returns the number of components in each vector.
  fn dimension(&self) -> usize;
  /// Returns the number of vectors for this field. Documents without a vector do not
  /// contribute to this count.
  fn size(&self) -> usize;
  /// Return the docid of the document indexed with the given vector ordinal.
  /// This default implementation returns the argument and is appropriate for
  /// dense values implementations where every doc has a single value.
  fn ord_to_doc(&self, ord: usize) -> Result<usize> {
    Ok(ord)
  }
  type KnnVectorValues: KnnVectorValues;
  /// Creates an independent view so a second lookup can use a separate read buffer
  /// while the first vector is still needed. The default reports an unsupported operation.
  fn copy(&self) -> Result<Self::KnnVectorValues> {
    Err(LuceneError::unsupported_operation(""))
  }
  /// Returns the size of a vector in bytes. The default multiplies the
  /// dimension by the number of bytes per component for this encoding.
  fn get_vector_byte_length(&self) -> usize {
    self.dimension() * self.get_encoding().byte_size()
  }
  /// The vector encoding of these values.
  fn get_encoding(&self) -> VectorEncoding;

  type Bits<'a, B>: Bits
  where
    B: Bits,
    Self: 'a;
  /// Maps a document filter to vector ordinals. An ordinal is accepted
  /// when its document is accepted. With no filter, the default returns
  /// `None` and all ordinals are eligible.
  fn get_accept_ords<'a, B>(&'a self, accept_docs: Option<B>) -> Option<Self::Bits<'a, B>>
  where
    B: Bits;
  // TODO: Dense vector fields could use the accepted document mask directly and leave ordinal
  // translation to sparse fields.
  fn default_get_accept_ords<B>(&self, accept_docs: Option<B>) -> Option<BitsImpl<B, &Self>>
  where
    B: Bits,
    Self: Sized,
  {
    accept_docs.map(|accept_docs| BitsImpl::new(accept_docs, self.size(), self))
  }

  type DocIndexIterator: DocIndexIterator;
  /// Creates an iterator over documents with vectors and their ordinals.
  /// The default reports an unsupported operation.
  fn iterator(&self) -> Result<Self::DocIndexIterator> {
    Err(LuceneError::unsupported_operation(""))
  }
}

impl<T> KnnVectorValues for &T
where
  T: KnnVectorValues,
{
  fn dimension(&self) -> usize {
    (**self).dimension()
  }

  fn size(&self) -> usize {
    (**self).size()
  }

  fn ord_to_doc(&self, ord: usize) -> Result<usize> {
    (**self).ord_to_doc(ord)
  }

  type KnnVectorValues = T::KnnVectorValues;

  fn copy(&self) -> Result<Self::KnnVectorValues> {
    (**self).copy()
  }

  fn get_vector_byte_length(&self) -> usize {
    (**self).get_vector_byte_length()
  }

  fn get_encoding(&self) -> VectorEncoding {
    (**self).get_encoding()
  }

  type Bits<'a, B>
    = T::Bits<'a, B>
  where
    B: Bits,
    Self: 'a,
    T: 'a;

  fn get_accept_ords<'a, B>(&'a self, accept_docs: Option<B>) -> Option<Self::Bits<'a, B>>
  where
    B: Bits,
  {
    (**self).get_accept_ords(accept_docs)
  }

  type DocIndexIterator = T::DocIndexIterator;

  fn iterator(&self) -> Result<Self::DocIndexIterator> {
    (**self).iterator()
  }
}
pub struct BitsImpl<B, T> {
  accept_docs: B,
  size: usize,
  map: T,
  id: Identity,
}
impl<B, T> BitsImpl<B, T> {
  pub(crate) fn new(accept_docs: B, size: usize, map: T) -> Self {
    Self {
      accept_docs,
      size,
      map,
      id: Identity::new(),
    }
  }
}

impl<B, T> HasIdentity for BitsImpl<B, T> {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl<B, T> Bits for BitsImpl<B, T>
where
  B: Bits,
  T: KnnVectorValues,
{
  fn get(&self, index: usize) -> Result<bool> {
    self.accept_docs.get(self.map.ord_to_doc(index)?)
  }

  fn length(&self) -> usize {
    self.size
  }
}

/// A document iterator that also exposes the vector ordinal for the current document.
pub trait DocIndexIterator: DocIdSetIterator {
  /// Returns the current vector ordinal, which may differ from the document ID.
  fn index(&self) -> Result<i32>;
}

#[macro_export]
macro_rules! either_doc_index_iterator_named {
    ($vis:vis $name:ident { $( $Variant:ident : $T:ident ),+ $(,)? }) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> $crate::core::search::doc_id_set_iterator::DocIdSetIterator for $name<$( $T ),+>
        where
            $( $T: $crate::core::search::doc_id_set_iterator::DocIdSetIterator ),+
        {
            fn doc_id(&self) -> i32 {
                match self {
                    $( Self::$Variant(inner) => inner.doc_id(), )+
                }
            }

            fn next_doc(&mut self) -> Result<i32> {
                match self {
                    $( Self::$Variant(inner) => inner.next_doc(), )+
                }
            }

            fn advance(&mut self, target: i32) -> Result<i32> {
                match self {
                    $( Self::$Variant(inner) => inner.advance(target), )+
                }
            }

            fn slow_advance(&mut self, target: i32) -> Result<i32> {
                match self {
                    $( Self::$Variant(inner) => inner.slow_advance(target), )+
                }
            }

            fn cost(&self) -> Result<i64> {
                match self {
                    $( Self::$Variant(inner) => inner.cost(), )+
                }
            }
        }

        impl<$( $T ),+>
          $crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
          for $name<$( $T ),+>
        where
            $( $T: $crate::core::search::doc_id_set_iterator::DocIdSetIterator ),+
        {}
        impl<$( $T ),+>
          $crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
          for $name<$( $T ),+>
        where
            $( $T: $crate::core::search::doc_id_set_iterator::DocIdSetIterator ),+
        {}


        impl<$( $T ),+> $crate::core::index::knn_vector_values::DocIndexIterator for $name<$( $T ),+>
        where
            $( $T: $crate::core::index::knn_vector_values::DocIndexIterator ),+
        {
            fn index(&self) -> Result<i32> {
                match self {
                    $( Self::$Variant(inner) => inner.index(), )+
                }
            }
        }
    };
}

either_doc_index_iterator_named!(pub DocIndexIteratorEnum2 { A: A, B: B });

pub struct DenseDocIndexIterator {
  doc: i32,
  size: i32,
}
impl DenseDocIndexIterator {
  pub(crate) fn new(size: i32) -> Self {
    Self { doc: -1, size }
  }
}

impl crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for DenseDocIndexIterator
{
}
impl crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for DenseDocIndexIterator {}

impl DocIdSetIterator for DenseDocIndexIterator {
  fn doc_id(&self) -> i32 {
    self.doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    if self.doc >= self.size - 1 {
      self.doc = NO_MORE_DOCS;
    } else {
      self.doc += 1;
    }
    Ok(self.doc)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    if target >= self.size {
      self.doc = NO_MORE_DOCS;
    } else {
      self.doc = target;
    }
    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.size as i64)
  }
}

impl DocIndexIterator for DenseDocIndexIterator {
  fn index(&self) -> Result<i32> {
    Ok(self.doc)
  }
}

pub struct DocIndexIteratorImpl2<D> {
  ord: i32,
  docs_with_field: D,
}

impl<D> DocIndexIteratorImpl2<D> {
  pub fn new(docs_with_field: D) -> Self {
    Self {
      ord: -1,
      docs_with_field,
    }
  }
}

impl<D> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for DocIndexIteratorImpl2<D>
where
  D: DocIdSetIterator,
{
}
impl<D> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for DocIndexIteratorImpl2<D> where
  D: DocIdSetIterator
{
}

impl<D> DocIdSetIterator for DocIndexIteratorImpl2<D>
where
  D: DocIdSetIterator,
{
  fn doc_id(&self) -> i32 {
    self.docs_with_field.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    if self.doc_id() == NO_MORE_DOCS {
      return Ok(NO_MORE_DOCS);
    }
    self.ord += 1;
    self.docs_with_field.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.docs_with_field.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.docs_with_field.cost()
  }
}

impl<D> DocIndexIterator for DocIndexIteratorImpl2<D>
where
  D: DocIdSetIterator,
{
  fn index(&self) -> Result<i32> {
    Ok(self.ord)
  }
}

pub struct SparseDocIndexIterator<T> {
  ord: i32,
  size: usize,
  map: T,
}

impl<T> SparseDocIndexIterator<T> {
  pub fn new(size: usize, ord_to_doc: T) -> Self {
    Self {
      ord: -1,
      size,
      map: ord_to_doc,
    }
  }
}

impl<T> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for SparseDocIndexIterator<T>
where
  T: OrdToDoc,
{
}
impl<T> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for SparseDocIndexIterator<T> where
  T: OrdToDoc
{
}

impl<T> DocIdSetIterator for SparseDocIndexIterator<T>
where
  T: OrdToDoc,
{
  fn doc_id(&self) -> i32 {
    if self.ord == -1 {
      -1
    } else if self.ord == NO_MORE_DOCS {
      NO_MORE_DOCS
    } else {
      self.map.ord_to_doc(self.ord as usize)
    }
  }

  fn next_doc(&mut self) -> Result<i32> {
    if (self.ord + 1).try_convert()? >= self.size {
      self.ord = NO_MORE_DOCS;
    } else {
      self.ord += 1;
    }
    Ok(self.doc_id())
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.slow_advance(target)
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.size as i64)
  }
}

impl<T> DocIndexIterator for SparseDocIndexIterator<T>
where
  T: OrdToDoc,
{
  fn index(&self) -> Result<i32> {
    Ok(self.ord)
  }
}

pub trait OrdToDoc {
  fn ord_to_doc(&self, ord: usize) -> i32;
}

/// Creates an iterator for dense vectors, where the ordinal equals the document ID.
pub(crate) fn create_dense_iterator(size: i32) -> DenseDocIndexIterator {
  DenseDocIndexIterator::new(size)
}

/// Wraps an iterator over the documents with vectors, in increasing document ID order.
/// Use `next_doc` to enumerate successive ordinals. This adapter delegates `advance`
/// to the underlying iterator without updating its ordinal counter.
pub fn from_disi<D>(disi: D) -> DocIndexIteratorImpl2<D>
where
  D: DocIdSetIterator,
{
  DocIndexIteratorImpl2::new(disi)
}

/// Creates an iterator from a monotonic ordinal-to-document mapping.
/// Document IDs must increase as ordinals increase.
pub fn create_sparse_iterator<T>(size: usize, map: T) -> SparseDocIndexIterator<T>
where
  T: OrdToDoc,
{
  SparseDocIndexIterator::new(size, map)
}
pub enum KnnVectorValuesType<B, F> {
  Byte(B),
  Float(F),
}

#[macro_export]
macro_rules! either_knn_vector_values_named {
    (
        $vis:vis $name:ident {
            iter = $iter_ty:ident,
            bits = $bits_ty:ident;
            $( $Variant:ident : $T:ident ),+ $(,)?
        }
    ) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> $crate::core::index::knn_vector_values::KnnVectorValues for $name<$( $T ),+>
        where
            $( $T: $crate::core::index::knn_vector_values::KnnVectorValues ),+
        {
            #[inline]
            fn dimension(&self) -> usize {
                match self {
                    $( Self::$Variant(inner) => inner.dimension(), )+
                }
            }

            #[inline]
            fn size(&self) -> usize {
                match self {
                    $( Self::$Variant(inner) => inner.size(), )+
                }
            }

            #[inline]
            fn ord_to_doc(&self, ord: usize) -> $crate::core::util::error::lucene_error::Result<usize> {
                match self {
                    $( Self::$Variant(inner) => inner.ord_to_doc(ord), )+
                }
            }

            type KnnVectorValues =
                $name<$( < $T as $crate::core::index::knn_vector_values::KnnVectorValues >::KnnVectorValues ),+>;

            #[inline]
            fn copy(&self) -> $crate::core::util::error::lucene_error::Result<Self::KnnVectorValues> {
                match self {
                    $( Self::$Variant(inner) => inner.copy().map($name::$Variant), )+
                }
            }

            #[inline]
            fn get_vector_byte_length(&self) -> usize {
                match self {
                    $( Self::$Variant(inner) => inner.get_vector_byte_length(), )+
                }
            }

            #[inline]
            fn get_encoding(&self) -> $crate::core::index::vector_encoding::VectorEncoding {
                match self {
                    $( Self::$Variant(inner) => inner.get_encoding(), )+
                }
            }

            type Bits<'a, AcceptDocs> =
                $bits_ty<$( < $T as $crate::core::index::knn_vector_values::KnnVectorValues >::Bits<'a, AcceptDocs> ),+>
            where
                AcceptDocs: $crate::core::util::bits::Bits,
                Self: 'a;

            #[inline]
            fn get_accept_ords<'a, AcceptDocs>(&'a self, accept_docs: Option<AcceptDocs>) -> Option<Self::Bits<'a, AcceptDocs>>
            where
                AcceptDocs: $crate::core::util::bits::Bits,
            {
                match self {
                    $( Self::$Variant(inner) => inner.get_accept_ords(accept_docs).map($bits_ty::$Variant), )+
                }
            }

            type DocIndexIterator =
                $iter_ty<$( < $T as $crate::core::index::knn_vector_values::KnnVectorValues >::DocIndexIterator ),+>;

            #[inline]
            fn iterator(&self) -> $crate::core::util::error::lucene_error::Result<Self::DocIndexIterator> {
                match self {
                    $( Self::$Variant(inner) => inner.iterator().map($iter_ty::$Variant), )+
                }
            }
        }
    };
}

either_knn_vector_values_named!(
    pub KnnVectorValuesEnm2 {
        iter = DocIndexIteratorEnum2,
        bits = BitsEnum2;
        A: A, B: B,
    }
);

/// No separate read-buffer instance is returned by `float_copy` or `byte_copy`.
/// An optional value of this type can only be `None`; explicit `TryClone`
/// snapshots of the original provider remain independent operations.
#[doc(hidden)]
pub type NoVectorValuesCopy = std::convert::Infallible;

impl crate::core::util::clone::TryClone for NoVectorValuesCopy {
  fn try_clone(&self) -> Result<Self> {
    match *self {}
  }
}

impl KnnVectorValues for NoVectorValuesCopy {
  fn dimension(&self) -> usize {
    match *self {}
  }

  fn size(&self) -> usize {
    match *self {}
  }

  type KnnVectorValues = Self;

  fn get_encoding(&self) -> VectorEncoding {
    match *self {}
  }

  type Bits<'a, B>
    = B
  where
    B: Bits,
    Self: 'a;

  fn get_accept_ords<'a, B>(&'a self, _accept_docs: Option<B>) -> Option<Self::Bits<'a, B>>
  where
    B: Bits,
  {
    match *self {}
  }

  type DocIndexIterator =
    crate::core::index::dummy::dummy_doc_index_iterator::DummyDocIndexIterator;
}

impl crate::core::index::float_vector_values::FloatVectorValues for NoVectorValuesCopy {
  type VectorValue<'v>
    = &'v [f32]
  where
    Self: 'v;

  fn vector_value(&self, _ord: usize) -> Result<Self::VectorValue<'_>> {
    match *self {}
  }

  type FloatVectorValues = Self;
  type VectorScorer = crate::core::search::dummy::dummy_vector_scorer::DummyVectorScorer;
}

impl crate::core::index::byte_vector_values::ByteVectorValues for NoVectorValuesCopy {
  type VectorValue<'v>
    = &'v [u8]
  where
    Self: 'v;

  fn vector_value(&self, _ord: usize) -> Result<Self::VectorValue<'_>> {
    match *self {}
  }

  type ByteVectorValues = Self;
  type VectorScorer = crate::core::search::dummy::dummy_vector_scorer::DummyVectorScorer;
}
