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
use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;
/// Iterates over matches in one document and field. Read positions or offsets
/// only after [`Self::next`] returns `Ok(true)`. Matches can overlap and are ordered
/// by start and then end position. When positions are unavailable, disjunctions
/// can order matches by offset.
///
/// A match may span multiple positions. [`Self::get_sub_matches`] can expose
/// individual terms when the implementation provides them. Phrase matches, for
/// example, are treated as leaves here.
pub trait MatchesIterator {
  type SubMatches<'a>: MatchesIterator
  where
    Self: 'a;
  /// Advance the iterator to the next match position.
  ///
  /// # Returns
  /// - `Ok(true)` if matches have not been exhausted
  /// - `Ok(false)` if no more matches
  fn next(&mut self) -> Result<bool>;

  /// The start position of the current match, or `-1` if positions are not available.
  ///
  /// Should only be called after [`MatchesIterator::next`] has returned `true`.
  fn start_position(&self) -> Result<i32>;

  /// The end position of the current match, or `-1` if positions are not available.
  ///
  /// Should only be called after [`MatchesIterator::next`] has returned `true`.
  fn end_position(&self) -> Result<i32>;

  /// The starting offset of the current match, or `-1` if offsets are not available.
  ///
  /// Should only be called after [`MatchesIterator::next`] has returned `true`.
  fn start_offset(&self) -> Result<i32>;

  /// The ending offset of the current match, or `-1` if offsets are not available.
  ///
  /// Should only be called after [`MatchesIterator::next`] has returned `true`.
  fn end_offset(&self) -> Result<i32>;

  /// Returns a [`MatchesIterator`] that iterates over the positions and offsets
  /// of individual terms within the current match.
  ///
  /// Returns `None` if there are no submatches (i.e. the current iterator is at the leaf level).
  ///
  /// Should only be called after [`MatchesIterator::next`] has returned `true`.
  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>>;

  /// Borrows the [`Query`] for the current match after [`Self::next`] returns `Ok(true)`.
  /// A term-level submatch can identify the corresponding
  /// [`TermQuery`](crate::core::search::term_query::TermQuery). Clone the `Arc` to keep
  /// the query independently of the iterator, including across the next advance.
  fn get_query(&self) -> Result<&Arc<Query>>;
}

impl<T> MatchesIterator for Box<T>
where
  T: MatchesIterator + ?Sized,
{
  type SubMatches<'a>
    = T::SubMatches<'a>
  where
    Self: 'a;
  fn next(&mut self) -> Result<bool> {
    (**self).next()
  }

  fn start_position(&self) -> Result<i32> {
    (**self).start_position()
  }

  fn end_position(&self) -> Result<i32> {
    (**self).end_position()
  }

  fn start_offset(&self) -> Result<i32> {
    (**self).start_offset()
  }

  fn end_offset(&self) -> Result<i32> {
    (**self).end_offset()
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    (**self).get_sub_matches()
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    (**self).get_query()
  }
}
macro_rules! either_matches_iterator {
    (
        $vis:vis $name:ident
        { $( $Variant:ident : $T:ident ),+ $(,)? }
    ) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> MatchesIterator for $name<$( $T ),+>
        where
            $( $T: MatchesIterator ),+
        {
            type SubMatches<'a> = $name<$( $T::SubMatches<'a> ),+> where Self: 'a;
            #[inline]
            fn next(&mut self) -> Result<bool> {
                match self { $( Self::$Variant(inner) => inner.next(), )+ }
            }

            #[inline]
            fn start_position(&self) -> Result<i32> {
                match self { $( Self::$Variant(inner) => inner.start_position(), )+ }
            }

            #[inline]
            fn end_position(&self) -> Result<i32> {
                match self { $( Self::$Variant(inner) => inner.end_position(), )+ }
            }

            #[inline]
            fn start_offset(&self) -> Result<i32> {
                match self { $( Self::$Variant(inner) => inner.start_offset(), )+ }
            }

            #[inline]
            fn end_offset(&self) -> Result<i32> {
                match self { $( Self::$Variant(inner) => inner.end_offset(), )+ }
            }

            #[inline]
            fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
                match self {
                    $( Self::$Variant(inner) => inner.get_sub_matches().map(|value| value.map($name::$Variant)), )+
                }
            }

            #[inline]
            fn get_query(&self) -> Result<&Arc<Query>> {
                match self { $( Self::$Variant(inner) => inner.get_query(), )+ }
            }
        }
    };
}
either_matches_iterator!(
    pub MatchesIteratorEnum5
    { A: A, B: B,C:C,D:D,E:E }
);
either_matches_iterator!(
    pub MatchesIteratorEnum6
    { A: A, B: B,C:C,D:D,E:E,F:F }
);

either_matches_iterator!(pub MatchesIteratorEnum2 { A: A, B: B });
