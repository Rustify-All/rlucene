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
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::sparse_fixed_bit_set::SparseFixedBitSet;

/// Random access supported by bit-set iterators. Ordinary iterators keep the defaults.
/// Wrappers forward these methods only when they preserve random access.
pub trait BitSetIteratorAccess {
  fn is_bit_iter(&self) -> bool {
    false
  }

  fn get(&self, _index: usize) -> Result<bool> {
    Err(LuceneError::unsupported_operation(
      "Iterator does not support bit-set access",
    ))
  }

  fn set_doc_id(&mut self, _doc: i32) -> Result<()> {
    Err(LuceneError::unsupported_operation(
      "Iterator does not support setting its document ID",
    ))
  }

  fn bit_set_length(&self) -> Result<usize> {
    Err(LuceneError::unsupported_operation(
      "Iterator does not expose a bit-set length",
    ))
  }
}

/// Rust-side specialization hooks for [`DocIdSetIterator`].
pub trait DocIdSetIteratorExtensions {
  /// OR the current and following document IDs below `up_to` into a bitmap window.
  ///
  /// The window has a power-of-two number of words. Document IDs are mapped modulo
  /// its bit capacity. On success the iterator is positioned on the first document
  /// at or above the limit, which is returned. Iterators without this specialization
  /// return `None` without changing the bitmap or position.
  #[doc(hidden)]
  fn or_into_bit_set(&mut self, _up_to: i32, _words: &mut [u64]) -> Result<Option<i32>> {
    Ok(None)
  }

  /// Returns the wrapped fixed bit set when this iterator exposes that specialization.
  fn get_fixed_bit_set(&self) -> Option<&FixedBitSet> {
    None
  }

  /// Returns the wrapped sparse fixed bit set when this iterator exposes that specialization.
  fn get_sparse_fixed_bit_set(&self) -> Option<&SparseFixedBitSet> {
    None
  }

  /// Returns the document base and backing bit set of a
  /// [`DocBaseBitSetIterator`](crate::core::util::doc_base_bit_set_iterator::DocBaseBitSetIterator).
  fn get_doc_base_fixed_bit_set(&self) -> Option<(usize, &FixedBitSet)> {
    None
  }
}

/// Iterates over document IDs in nondecreasing order.
///
/// [`NO_MORE_DOCS`] (`i32::MAX`) marks the end of iteration. Implementations
/// must reserve this value and never use it as a document ID.
pub trait DocIdSetIterator: DocIdSetIteratorExtensions + BitSetIteratorAccess {
  /// Returns the following:
  ///
  /// - `-1` if [`next_doc`](DocIdSetIterator::next_doc) or
  ///   [`advance`](DocIdSetIterator::advance) has not been called yet.
  /// - [`NO_MORE_DOCS`] if the iterator has been exhausted.
  /// - Otherwise, it returns the document ID it is currently on.
  fn doc_id(&self) -> i32;
  /// Moves to the next document and returns its ID, or [`NO_MORE_DOCS`] at the end.
  /// Do not call this method again after exhaustion. Implementations need not handle
  /// another call and may, for example, fail a debug assertion.
  fn next_doc(&mut self) -> Result<i32>;
  /// Advances to the first document with ID at least `target`. Returns
  /// [`NO_MORE_DOCS`] and exhausts the iterator if there is no such document.
  ///
  /// Call this only before exhaustion and with `target` strictly greater than
  /// the current ID. Implementations need not handle other calls consistently.
  ///
  /// For a supported advance the result is equivalent to the following loop,
  /// though implementations may skip many documents at once.
  ///
  /// ```text
  /// loop {
  ///     let doc = self.next_doc()?;
  ///     if doc >= target {
  ///         return Ok(doc);
  ///     }
  /// }
  /// ```
  ///
  /// Scorers may pass [`NO_MORE_DOCS`] to request immediate exhaustion. Consider
  /// checking this target explicitly if exhausting the iterator would be costly.
  /// The default implementation returns a not-implemented error. Implementations
  /// can delegate to [`Self::slow_advance`] for the linear fallback.
  fn advance(&mut self, _target: i32) -> Result<i32> {
    Err(LuceneError::not_implemented(""))
  }
  /// Repeatedly calls [`Self::next_doc`] until the returned ID is at least `target`.
  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    debug_assert!(self.doc_id() < target);
    let mut doc;
    loop {
      doc = self.next_doc()?;
      if doc >= target {
        break;
      }
    }
    Ok(doc)
  }
  /// Estimates the cost of iteration, usually an upper bound on the number of
  /// matching documents. A heuristic or fixed estimate can be inaccurate. The
  /// default returns a not-implemented error.
  fn cost(&self) -> Result<i64> {
    Err(LuceneError::not_implemented(""))
  }
}

///An empty [`DocIdSetIterator`]
pub struct EmptyDISI {
  exhausted: bool,
}
impl Default for EmptyDISI {
  fn default() -> Self {
    Self::new()
  }
}

impl EmptyDISI {
  pub fn new() -> Self {
    Self { exhausted: false }
  }
}
impl DocIdSetIterator for EmptyDISI {
  fn doc_id(&self) -> i32 {
    if self.exhausted { NO_MORE_DOCS } else { -1 }
  }

  fn next_doc(&mut self) -> Result<i32> {
    debug_assert!(!self.exhausted);
    self.exhausted = true;
    Ok(NO_MORE_DOCS)
  }

  fn advance(&mut self, _target: i32) -> Result<i32> {
    debug_assert!(!self.exhausted);
    debug_assert!(_target >= 0);
    self.exhausted = true;
    Ok(NO_MORE_DOCS)
  }

  fn cost(&self) -> Result<i64> {
    Ok(0)
  }
}

/// A [`DocIdSetIterator`] that matches all documents in `0..max_doc`.
pub struct AllDISI {
  doc: i32,
  max_doc: i32,
}
impl AllDISI {
  pub fn new(max_doc: i32) -> Self {
    AllDISI { doc: -1, max_doc }
  }
}
impl DocIdSetIterator for AllDISI {
  fn doc_id(&self) -> i32 {
    self.doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.advance(self.doc + 1)?;
    Ok(self.doc)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.doc = target;
    if self.doc >= self.max_doc {
      self.doc = NO_MORE_DOCS
    }
    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.max_doc as i64)
  }
}

/// Iterates over `min_doc..max_doc`. Construction requires `0 <= min_doc < max_doc`.
pub struct RangeDISI {
  doc: i32,
  min_doc: i32,
  max_doc: i32,
}
impl RangeDISI {
  pub fn new(min_doc: i32, max_doc: i32) -> Result<RangeDISI> {
    if min_doc >= max_doc {
      return Err(LuceneError::illegal_argument(format!(
        "minDoc must be < maxDoc but got minDoc= {min_doc} maxDoc= {max_doc}"
      )));
    }
    if min_doc < 0 {
      return Err(LuceneError::illegal_argument(format!(
        "minDoc must be >= 0 but got minDoc= {min_doc}"
      )));
    }
    Ok(RangeDISI {
      doc: -1,
      min_doc,
      max_doc,
    })
  }
}
impl DocIdSetIterator for RangeDISI {
  fn doc_id(&self) -> i32 {
    self.doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.advance(self.doc + 1)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    if target < self.min_doc {
      self.doc = self.min_doc;
    } else if target >= self.max_doc {
      self.doc = NO_MORE_DOCS
    } else {
      self.doc = target
    }
    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok((self.max_doc - self.min_doc) as i64)
  }
}
impl<T> DocIdSetIterator for Box<T>
where
  T: DocIdSetIterator + ?Sized,
{
  fn doc_id(&self) -> i32 {
    (**self).doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    (**self).next_doc()
  }

  fn advance(&mut self, _target: i32) -> Result<i32> {
    (**self).advance(_target)
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    (**self).slow_advance(target)
  }

  fn cost(&self) -> Result<i64> {
    (**self).cost()
  }
}
impl<T: DocIdSetIterator + ?Sized> DocIdSetIteratorExtensions for Box<T> {
  #[inline]
  fn or_into_bit_set(&mut self, up_to: i32, words: &mut [u64]) -> Result<Option<i32>> {
    (**self).or_into_bit_set(up_to, words)
  }

  fn get_fixed_bit_set(&self) -> Option<&FixedBitSet> {
    (**self).get_fixed_bit_set()
  }

  fn get_sparse_fixed_bit_set(&self) -> Option<&SparseFixedBitSet> {
    (**self).get_sparse_fixed_bit_set()
  }

  fn get_doc_base_fixed_bit_set(&self) -> Option<(usize, &FixedBitSet)> {
    (**self).get_doc_base_fixed_bit_set()
  }
}
impl<T: DocIdSetIterator + ?Sized> BitSetIteratorAccess for Box<T> {
  fn is_bit_iter(&self) -> bool {
    (**self).is_bit_iter()
  }
  fn get(&self, index: usize) -> Result<bool> {
    (**self).get(index)
  }
  fn bit_set_length(&self) -> Result<usize> {
    (**self).bit_set_length()
  }
  fn set_doc_id(&mut self, doc: i32) -> Result<()> {
    (**self).set_doc_id(doc)
  }
}

impl DocIdSetIteratorExtensions for EmptyDISI {}
impl BitSetIteratorAccess for EmptyDISI {}

impl DocIdSetIteratorExtensions for AllDISI {}
impl BitSetIteratorAccess for AllDISI {}

impl DocIdSetIteratorExtensions for RangeDISI {}
impl BitSetIteratorAccess for RangeDISI {}

impl<T: DocIdSetIterator + ?Sized> DocIdSetIterator for &mut T {
  fn doc_id(&self) -> i32 {
    (**self).doc_id()
  }

  #[inline(always)]
  fn next_doc(&mut self) -> Result<i32> {
    (**self).next_doc()
  }

  #[inline(always)]
  fn advance(&mut self, target: i32) -> Result<i32> {
    (**self).advance(target)
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    (**self).slow_advance(target)
  }

  fn cost(&self) -> Result<i64> {
    (**self).cost()
  }
}
impl<T: DocIdSetIterator + ?Sized> DocIdSetIteratorExtensions for &mut T {
  fn get_fixed_bit_set(&self) -> Option<&FixedBitSet> {
    (**self).get_fixed_bit_set()
  }

  fn get_sparse_fixed_bit_set(&self) -> Option<&SparseFixedBitSet> {
    (**self).get_sparse_fixed_bit_set()
  }

  fn get_doc_base_fixed_bit_set(&self) -> Option<(usize, &FixedBitSet)> {
    (**self).get_doc_base_fixed_bit_set()
  }
}
impl<T: DocIdSetIterator + ?Sized> BitSetIteratorAccess for &mut T {
  fn is_bit_iter(&self) -> bool {
    (**self).is_bit_iter()
  }
  fn get(&self, index: usize) -> Result<bool> {
    (**self).get(index)
  }
  fn bit_set_length(&self) -> Result<usize> {
    (**self).bit_set_length()
  }
  fn set_doc_id(&mut self, doc: i32) -> Result<()> {
    (**self).set_doc_id(doc)
  }
}

impl<T: DocIdSetIterator + ?Sized> DocIdSetIterator for &T {
  fn doc_id(&self) -> i32 {
    (**self).doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    Err(LuceneError::not_implemented(
      "next_doc() not implement for &T",
    ))
  }

  fn advance(&mut self, _target: i32) -> Result<i32> {
    Err(LuceneError::not_implemented(
      "advance() not implement for &T",
    ))
  }

  fn slow_advance(&mut self, _target: i32) -> Result<i32> {
    Err(LuceneError::not_implemented(
      "slow_advance() not implement for &T",
    ))
  }

  fn cost(&self) -> Result<i64> {
    (**self).cost()
  }
}
impl<T: DocIdSetIterator + ?Sized> DocIdSetIteratorExtensions for &T {
  fn get_fixed_bit_set(&self) -> Option<&FixedBitSet> {
    (**self).get_fixed_bit_set()
  }

  fn get_sparse_fixed_bit_set(&self) -> Option<&SparseFixedBitSet> {
    (**self).get_sparse_fixed_bit_set()
  }

  fn get_doc_base_fixed_bit_set(&self) -> Option<(usize, &FixedBitSet)> {
    (**self).get_doc_base_fixed_bit_set()
  }
}
impl<T: DocIdSetIterator + ?Sized> BitSetIteratorAccess for &T {
  fn is_bit_iter(&self) -> bool {
    (**self).is_bit_iter()
  }
  fn get(&self, index: usize) -> Result<bool> {
    (**self).get(index)
  }
  fn bit_set_length(&self) -> Result<usize> {
    (**self).bit_set_length()
  }
}

/// When returned by
/// [`next_doc`](DocIdSetIterator::next_doc),
/// [`advance`](DocIdSetIterator::advance),
/// and [`doc_id`](DocIdSetIterator::doc_id),
/// it means there are no more documents in the iterator.
pub const NO_MORE_DOCS: i32 = i32::MAX;
#[macro_export]
macro_rules! either_docidsetiterator_named {
    ($vis:vis $name:ident { $( $Variant:ident : $T:ident ),+ $(,)? }) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> DocIdSetIterator for $name<$( $T ),+>
        where
            $( $T: DocIdSetIterator ),+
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


            #[inline(always)]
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

        impl<$( $T ),+> $crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
          for $name<$( $T ),+>
        where
            $( $T: $crate::core::search::doc_id_set_iterator::DocIdSetIterator ),+
        {}
        impl<$( $T ),+> $crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
          for $name<$( $T ),+>
        where
            $( $T: $crate::core::search::doc_id_set_iterator::DocIdSetIterator ),+
        {
            fn is_bit_iter(&self) -> bool {
                match self { $( Self::$Variant(inner) => inner.is_bit_iter(), )+ }
            }
            fn get(&self, index: usize) -> Result<bool> {
                match self { $( Self::$Variant(inner) => inner.get(index), )+ }
            }
            fn set_doc_id(&mut self, doc: i32) -> Result<()> {
                match self { $( Self::$Variant(inner) => inner.set_doc_id(doc), )+ }
            }
            fn bit_set_length(&self) -> Result<usize> {
                match self { $( Self::$Variant(inner) => inner.bit_set_length(), )+ }
            }
        }

    };
}
either_docidsetiterator_named!(pub DocIdSetIteratorEnum2 { A: A, B: B});
either_docidsetiterator_named!(pub DocIdSetIteratorEnum3 { A: A, B: B,C:C});
either_docidsetiterator_named!(pub DocIdSetIteratorEnum4 { A: A, B: B,C:C,D:D});
either_docidsetiterator_named!(pub DocIdSetIteratorEnum5 { A: A, B: B, C: C, D: D, E: E });
