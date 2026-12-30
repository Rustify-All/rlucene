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
use crate::core::index::numeric_doc_values::{NumericDocValues, NumericDocValuesEnum2};
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::util::error::lucene_error::{LuceneError, Result};
/// Per-document `i64` values in nondecreasing signed order. Repeated values are retained.
pub trait SortedNumericDocValues: DocValuesIterator {
  /// Reads the next value. Call at most [`Self::doc_value_count`] times while positioned
  /// on a document with values.
  fn next_value(&mut self) -> Result<i64>;

  /// Retrieves the number of values for the current document. This must
  /// always be greater than zero. It is illegal to call this method after
  /// [`advance_exact`](DocValuesIterator::advance_exact) returned
  /// `false`.
  fn doc_value_count(&mut self) -> Result<i32>;

  fn is_single_valued(&self) -> bool {
    false
  }
  type NumericDocValues: NumericDocValues;
  fn get_numeric_doc_values(&mut self) -> Result<Self::NumericDocValues> {
    Err(LuceneError::unsupported_operation(""))
  }
}

pub enum SingletonOrMultiSortedNumericDocValuesEnum<A, B> {
  Singleton(A),
  Multi(B),
}

impl<A, B> DocValuesIterator for SingletonOrMultiSortedNumericDocValuesEnum<A, B>
where
  A: DocValuesIterator,
  B: DocValuesIterator,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    match self {
      Self::Singleton(values) => values.advance_exact(target),
      Self::Multi(values) => values.advance_exact(target),
    }
  }
}

impl<A, B> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for SingletonOrMultiSortedNumericDocValuesEnum<A, B>
where
  A: DocIdSetIterator,
  B: DocIdSetIterator,
{
}
impl<A, B> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for SingletonOrMultiSortedNumericDocValuesEnum<A, B>
where
  A: DocIdSetIterator,
  B: DocIdSetIterator,
{
}

impl<A, B> DocIdSetIterator for SingletonOrMultiSortedNumericDocValuesEnum<A, B>
where
  A: DocIdSetIterator,
  B: DocIdSetIterator,
{
  fn doc_id(&self) -> i32 {
    match self {
      Self::Singleton(values) => values.doc_id(),
      Self::Multi(values) => values.doc_id(),
    }
  }

  fn next_doc(&mut self) -> Result<i32> {
    match self {
      Self::Singleton(values) => values.next_doc(),
      Self::Multi(values) => values.next_doc(),
    }
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::Singleton(values) => values.advance(target),
      Self::Multi(values) => values.advance(target),
    }
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::Singleton(values) => values.slow_advance(target),
      Self::Multi(values) => values.slow_advance(target),
    }
  }

  fn cost(&self) -> Result<i64> {
    match self {
      Self::Singleton(values) => values.cost(),
      Self::Multi(values) => values.cost(),
    }
  }
}

impl<A, B> SortedNumericDocValues for SingletonOrMultiSortedNumericDocValuesEnum<A, B>
where
  A: SortedNumericDocValues,
  B: SortedNumericDocValues,
{
  fn next_value(&mut self) -> Result<i64> {
    match self {
      Self::Singleton(values) => values.next_value(),
      Self::Multi(values) => values.next_value(),
    }
  }

  fn doc_value_count(&mut self) -> Result<i32> {
    match self {
      Self::Singleton(values) => values.doc_value_count(),
      Self::Multi(values) => values.doc_value_count(),
    }
  }

  fn is_single_valued(&self) -> bool {
    match self {
      Self::Singleton(values) => values.is_single_valued(),
      Self::Multi(values) => values.is_single_valued(),
    }
  }

  type NumericDocValues = A::NumericDocValues;

  fn get_numeric_doc_values(&mut self) -> Result<Self::NumericDocValues> {
    match self {
      Self::Singleton(values) => values.get_numeric_doc_values(),
      Self::Multi(_) => Err(LuceneError::unsupported_operation("")),
    }
  }
}

macro_rules! either_sorted_numeric_docvalues {
    ($vis:vis $name:ident => $numdv:ident { $( $Variant:ident : $T:ident ),+ $(,)? }) => {
        $vis enum $name<$( $T ),+> { $( $Variant($T), )+ }

        impl<$( $T ),+> DocValuesIterator for $name<$( $T ),+>
        where
            $( $T: DocValuesIterator ),+
        {

            fn advance_exact(&mut self, target: i32) -> Result<bool> {
                match self {
                    $( Self::$Variant(inner) => inner.advance_exact(target), )+
                }
            }
        }

        impl<$( $T ),+> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions for $name<$( $T ),+>
        where
            $( $T: DocIdSetIterator ),+
        {}
        impl<$( $T ),+> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for $name<$( $T ),+>
        where
            $( $T: DocIdSetIterator ),+
        {}

        impl<$( $T ),+> DocIdSetIterator for $name<$( $T ),+>
        where
            $( $T: DocIdSetIterator ),+
        {

            fn doc_id(&self) -> i32 {
                match self { $( Self::$Variant(inner) => inner.doc_id(), )+ }
            }

            fn next_doc(&mut self) -> Result<i32> {
                match self { $( Self::$Variant(inner) => inner.next_doc(), )+ }
            }

            fn advance(&mut self, target: i32) -> Result<i32> {
                match self { $( Self::$Variant(inner) => inner.advance(target), )+ }
            }

            fn slow_advance(&mut self, target: i32) -> Result<i32> {
                match self { $( Self::$Variant(inner) => inner.slow_advance(target), )+ }
            }

            fn cost(&self) -> Result<i64> {
                match self { $( Self::$Variant(inner) => inner.cost(), )+ }
            }
        }

        impl<$( $T ),+> SortedNumericDocValues for $name<$( $T ),+>
        where
            $( $T: SortedNumericDocValues ),+
        {

            fn next_value(&mut self) -> Result<i64> {
                match self { $( Self::$Variant(inner) => inner.next_value(), )+ }
            }

            fn doc_value_count(&mut self) -> Result<i32> {
                match self { $( Self::$Variant(inner) => inner.doc_value_count(), )+ }
            }

            fn is_single_valued(&self) -> bool {
                match self { $( Self::$Variant(inner) => inner.is_single_valued(), )+ }
            }

            type NumericDocValues = $numdv<$( $T::NumericDocValues ),+>;


            fn get_numeric_doc_values(&mut self) -> Result<Self::NumericDocValues> {
                match self {
                   $( Self::$Variant(inner) => {
                   let ndv = inner.get_numeric_doc_values()?;
                   Ok($numdv::$Variant(ndv))
            } ),+
    }
}
        }
    };
}
either_sorted_numeric_docvalues!(
    pub SortedNumericDocValuesEnum2
    => NumericDocValuesEnum2
    {
        A: A,
        B: B
    }
);

pub enum SortedNumericDocValuesEnum2WithUnsupportedSecondNumeric<A, B> {
  A(A),
  B(B),
}

impl<A, B> DocValuesIterator for SortedNumericDocValuesEnum2WithUnsupportedSecondNumeric<A, B>
where
  A: DocValuesIterator,
  B: DocValuesIterator,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    match self {
      Self::A(values) => values.advance_exact(target),
      Self::B(values) => values.advance_exact(target),
    }
  }
}

impl<A, B> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for SortedNumericDocValuesEnum2WithUnsupportedSecondNumeric<A, B>
where
  A: DocIdSetIterator,
  B: DocIdSetIterator,
{
}
impl<A, B> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for SortedNumericDocValuesEnum2WithUnsupportedSecondNumeric<A, B>
where
  A: DocIdSetIterator,
  B: DocIdSetIterator,
{
}

impl<A, B> DocIdSetIterator for SortedNumericDocValuesEnum2WithUnsupportedSecondNumeric<A, B>
where
  A: DocIdSetIterator,
  B: DocIdSetIterator,
{
  fn doc_id(&self) -> i32 {
    match self {
      Self::A(values) => values.doc_id(),
      Self::B(values) => values.doc_id(),
    }
  }

  fn next_doc(&mut self) -> Result<i32> {
    match self {
      Self::A(values) => values.next_doc(),
      Self::B(values) => values.next_doc(),
    }
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::A(values) => values.advance(target),
      Self::B(values) => values.advance(target),
    }
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::A(values) => values.slow_advance(target),
      Self::B(values) => values.slow_advance(target),
    }
  }

  fn cost(&self) -> Result<i64> {
    match self {
      Self::A(values) => values.cost(),
      Self::B(values) => values.cost(),
    }
  }
}

impl<A, B> SortedNumericDocValues for SortedNumericDocValuesEnum2WithUnsupportedSecondNumeric<A, B>
where
  A: SortedNumericDocValues,
  B: SortedNumericDocValues,
{
  fn next_value(&mut self) -> Result<i64> {
    match self {
      Self::A(values) => values.next_value(),
      Self::B(values) => values.next_value(),
    }
  }

  fn doc_value_count(&mut self) -> Result<i32> {
    match self {
      Self::A(values) => values.doc_value_count(),
      Self::B(values) => values.doc_value_count(),
    }
  }

  fn is_single_valued(&self) -> bool {
    match self {
      Self::A(values) => values.is_single_valued(),
      Self::B(values) => values.is_single_valued(),
    }
  }

  type NumericDocValues = A::NumericDocValues;

  fn get_numeric_doc_values(&mut self) -> Result<Self::NumericDocValues> {
    match self {
      Self::A(values) => values.get_numeric_doc_values(),
      Self::B(values) => match values.get_numeric_doc_values() {
        Err(error) => Err(error),
        Ok(_) => Err(LuceneError::illegal_state(
          "the second SortedNumericDocValues unexpectedly returned numeric doc values",
        )),
      },
    }
  }
}
