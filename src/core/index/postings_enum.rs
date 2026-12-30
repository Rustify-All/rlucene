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
use crate::core::index::bytes_ref::BytesRefValueEnum;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::util::error::lucene_error::Result;

/// Iterates over postings for a term. Position the cursor on a matching document
/// with [`DocIdSetIterator::next_doc`] or [`DocIdSetIterator::advance`] before
/// accessing per-document data.
pub trait PostingsEnum: DocIdSetIterator {
  /// Returns the frequency for the current document, or one for a field indexed
  /// with [`IndexOptions::Docs`](crate::core::index::index_options::IndexOptions::Docs).
  /// Request [`FREQS`] or a feature that includes it. The result is unspecified with
  /// [`NONE`]. Do not call before positioning the cursor or after it reaches
  /// [`NO_MORE_DOCS`](crate::core::search::doc_id_set_iterator::NO_MORE_DOCS).
  fn freq(&mut self) -> Result<i32>;

  /// Returns the next position, or -1 if positions were not indexed.
  /// Calling this more than [`freq()`](Self::freq) times is undefined.
  fn next_position(&mut self) -> Result<i32>;

  /// Returns start offset for the current position, or -1 if offsets were not
  /// indexed.
  fn start_offset(&self) -> Result<i32>;

  /// Returns end offset for the current position, or -1 if offsets were not
  /// indexed.
  fn end_offset(&self) -> Result<i32>;

  /// Returns the current payload or `None` if this position has none. Copy any
  /// borrowed bytes that must survive advancing the cursor.
  fn get_payload(&self) -> Result<Option<BytesRefValueEnum<'_>>>;

  /// Visits this borrowed cursor while retaining its concrete type.
  /// The default preserves wrapper behavior. Overrides must preserve cursor
  /// state, values, errors and capabilities, including mutations by the visitor.
  fn visit<V: PostingsEnumVisitor>(&mut self, visitor: V) -> V::Output
  where
    Self: Sized,
  {
    visitor.visit(self)
  }
}

/// An operation over a borrowed concrete postings cursor.
/// Its result cannot retain the cursor borrow.
pub trait PostingsEnumVisitor {
  type Output;

  fn visit<P: PostingsEnum>(self, postings: &mut P) -> Self::Output;
}

/// Requests only document IDs from the postings iterator.
pub const NONE: i16 = 0;
/// Requests per-document term frequencies.
pub const FREQS: i16 = 1 << 3;
/// Requests term positions and frequencies.
pub const POSITIONS: i16 = FREQS | 1 << 4;
/// Requests start and end offsets in addition to positions and frequencies.
pub const OFFSETS: i16 = POSITIONS | 1 << 5;
/// Requests payloads in addition to positions and frequencies.
pub const PAYLOADS: i16 = POSITIONS | 1 << 6;
/// Requests positions, offsets and payloads as well as frequencies.
pub const ALL: i16 = OFFSETS | PAYLOADS;

/// Returns `true` if every bit of `feature` is present in `flags`. The zero mask
/// [`NONE`] therefore matches any flags.
pub fn feature_requested(flags: i32, feature: i16) -> bool {
  (flags & (feature as i32)) == (feature as i32)
}
macro_rules! define_postings_enum_enum {
    (
        $enum_name:ident,
        [$($V:ident),+ $(,)?]
    ) => {
        pub enum $enum_name<$($V),+> {
            $($V($V)),+
        }

        impl<$($V),+> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions for $enum_name<$($V),+>
        where
            $($V: PostingsEnum,)+
        {}
        impl<$($V),+> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for $enum_name<$($V),+>
        where
            $($V: PostingsEnum,)+
        {}

        impl<$($V),+> DocIdSetIterator for $enum_name<$($V),+>
        where
            $($V: PostingsEnum,)+
        {
            fn doc_id(&self) -> i32 {
                match self {
                    $(Self::$V(t) => t.doc_id(),)+
                }
            }

            fn next_doc(&mut self) -> Result<i32> {
                match self {
                    $(Self::$V(t) => t.next_doc(),)+
                }
            }

            fn advance(&mut self, target: i32) -> Result<i32> {
                match self {
                    $(Self::$V(t) => t.advance(target),)+
                }
            }

            fn slow_advance(&mut self, target: i32) -> Result<i32> {
                match self {
                    $(Self::$V(t) => t.slow_advance(target),)+
                }
            }

            fn cost(&self) -> Result<i64> {
                match self {
                    $(Self::$V(t) => t.cost(),)+
                }
            }
        }

        impl<$($V),+> PostingsEnum for $enum_name<$($V),+>
        where
            $($V: PostingsEnum,)+
        {
            fn freq(&mut self) -> Result<i32> {
                match self {
                    $(Self::$V(t) => t.freq(),)+
                }
            }

            fn next_position(&mut self) -> Result<i32> {
                match self {
                    $(Self::$V(t) => t.next_position(),)+
                }
            }

            fn start_offset(&self) -> Result<i32> {
                match self {
                    $(Self::$V(t) => t.start_offset(),)+
                }
            }

            fn end_offset(&self) -> Result<i32> {
                match self {
                    $(Self::$V(t) => t.end_offset(),)+
                }
            }

            fn get_payload(&self) -> Result<Option<BytesRefValueEnum<'_>>> {
                match self {
                    $(Self::$V(t) => t.get_payload(),)+
                }
            }

            fn visit<V: PostingsEnumVisitor>(&mut self, visitor: V) -> V::Output {
                match self {
                    $(Self::$V(t) => t.visit(visitor),)+
                }
            }
        }
    };
}
define_postings_enum_enum!(PostingsEnumEnum2, [A, B]);
