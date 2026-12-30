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

use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::Result;

/// Scores a document range for [`Weight::bulk_scorer`](crate::core::search::weight::Weight::bulk_scorer).
/// Queries can supply a specialized implementation. The default wraps the individual
/// [`Scorer`](crate::core::search::scorer::Scorer) in a
/// [`DefaultBulkScorer`](crate::core::search::weight::DefaultBulkScorer).
pub trait BulkScorer {
  /// Passes matching documents in `min..max` to `collector`. Ignore documents before `min`
  /// and exclude `max` itself. When present, `accept_docs` further restricts the matches.
  ///
  /// Returns a lower bound on the next matching document at or beyond `max`. Returning
  /// `max` is valid. A larger bound lets the caller skip documents, but must not pass the
  /// next match. Return
  /// [`NO_MORE_DOCS`](crate::core::search::doc_id_set_iterator::NO_MORE_DOCS) if the
  /// scorer is exhausted.
  fn score<CLC: crate::core::search::leaf_collector::LeafCollector, AB: Bits + ?Sized>(
    &mut self,
    collector: &mut CLC,
    accept_docs: Option<&AB>,
    min: i32,
    max: i32,
  ) -> Result<i32>;

  /// Same as [`DocIdSetIterator::cost`](crate::core::search::doc_id_set_iterator::DocIdSetIterator::cost) for bulk scorers.
  fn cost(&mut self) -> Result<i64>;

  #[cfg(test)]
  fn kind(&self) -> BulkScorerKind {
    unimplemented!("")
  }
}
#[cfg(test)]
pub enum BulkScorerKind {
  Asserting,
  Default,
  ReqExcl,
}
macro_rules! either_bulk_scorer {
    ($vis:vis $name:ident { $( $Variant:ident : $T:ident ),+ $(,)? }) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> BulkScorer for $name<$( $T ),+>
        where
            $( $T: BulkScorer ),+
        {
            #[inline]
            fn score<CLC: crate::core::search::leaf_collector::LeafCollector, AB: Bits + ?Sized>(
                &mut self,
                collector: &mut CLC,
                accept_docs: Option<&AB>,
                min: i32,
                max: i32,
            ) -> Result<i32> {
                match self {
                    $( Self::$Variant(inner) => inner.score(collector, accept_docs, min, max), )+
                }
            }

            #[inline]
            fn cost(&mut self) -> Result<i64> {
                match self {
                    $( Self::$Variant(inner) => inner.cost(), )+
                }
            }
             #[cfg(test)]
            fn kind(&self) -> BulkScorerKind{
                match self { $( Self::$Variant(inner) => inner.kind(), )+ }
            }
        }
    };
}
either_bulk_scorer!(pub BulkScorerEnum2 { A: A1, B: B1});
either_bulk_scorer!(pub BulkScorerEnum3 { A: A1, B: B1, C: C1});
either_bulk_scorer!(pub BulkScorerEnum4 { A: A1, B: B1, C: C1, D: D1});
impl<T> BulkScorer for Box<T>
where
  T: BulkScorer + ?Sized,
{
  fn score<CLC: crate::core::search::leaf_collector::LeafCollector, AB: Bits + ?Sized>(
    &mut self,
    collector: &mut CLC,
    accept_docs: Option<&AB>,
    min: i32,
    max: i32,
  ) -> Result<i32> {
    (**self).score(collector, accept_docs, min, max)
  }

  fn cost(&mut self) -> Result<i64> {
    (**self).cost()
  }
  #[cfg(test)]
  fn kind(&self) -> BulkScorerKind {
    (**self).kind()
  }
}
