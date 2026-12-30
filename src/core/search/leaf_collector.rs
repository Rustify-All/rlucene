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
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_stream::{DocIdStream, DocIdStreamConsumer};
use crate::core::search::scorable::Scorable;
use crate::core::util::error::lucene_error::Result;
use std::fmt::Display;

/// Collects matches from one leaf. Collection and scoring are separate so
/// collectors that only count hits can skip scoring. To obtain a score, call
/// `scorer.score()` on the scorer borrowed by [`Self::collect`]. Use
/// `ScoreCachingWrappingScorer` when several consumers need the same score.
///
/// Document IDs are relative to this leaf. To record hits in an index-wide
/// bit set, allocate space for the reader's `max_doc`, save the leaf context's
/// `doc_base` when creating the collector, then mark
/// `doc_base + doc as usize` for every match. A collector that only counts
/// hits can ignore the base.
///
/// This API is experimental.
pub trait LeafCollector: Display {
  type CompetitiveIterator<'a>: DocIdSetIterator
  where
    Self: 'a;
  /// Called before successive calls to [`LeafCollector::collect`].
  ///
  /// The scorer is borrowed only during this call. Use the scorer passed
  /// to [`Self::collect`] to compute the current hit's score when needed.
  fn set_scorer<SC: Scorable + ?Sized>(&mut self, _scorer: &mut SC) -> Result<()> {
    // Collectors that use the scorer only during collection need no setup here.
    Ok(())
  }
  /// Collects a matching leaf-relative document ID. Returning
  /// [`LuceneErrorKind::CollectionTerminated`](crate::core::util::error::lucene_error::LuceneErrorKind::CollectionTerminated)
  /// ends collection for the current range. The searcher can continue with the
  /// next partition. This method runs in the inner search loop, so avoid loading
  /// [stored fields](crate::core::index::stored_fields::StoredFields::document)
  /// for every hit.
  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()>;

  /// Whether a whole leaf can be collected in doc ID batches without scores,
  /// competitive skipping or early termination. The scorer may read ahead.
  fn accepts_unscored_batches(&self) -> bool {
    false
  }

  /// Consumes a batch of hits immediately. The caller can reuse the stream for
  /// another batch or mix batches with [`Self::collect`]. Document IDs increase
  /// within a batch and across successive batches in the leaf.
  ///
  /// The default consumer calls [`Self::collect`] for each ID with the borrowed
  /// scorer. If the stream supplies a score, it sets that score before collecting.
  fn collect_stream<DS: DocIdStream + ?Sized, SC: Scorable + ?Sized>(
    &mut self,
    stream: &mut DS,
    scorer: &mut SC,
  ) -> Result<()> {
    self.default_collect_stream(stream, scorer)
  }
  fn default_collect_stream<DS: DocIdStream + ?Sized, SC: Scorable + ?Sized>(
    &mut self,
    stream: &mut DS,
    scorer: &mut SC,
  ) -> Result<()> {
    collect_doc_stream(stream, scorer, |doc, scorer| self.collect(doc, scorer))
  }
  /// Optionally borrows a cursor over competitive documents. Delegate to the
  /// comparators when they support skipping. The position persists across calls.
  /// The default returns `None`.
  fn competitive_iterator(&mut self) -> Result<Option<Self::CompetitiveIterator<'_>>> {
    Ok(None)
  }

  /// Finalizes this collector once after successful collection. The default searcher
  /// also calls it when scoring terminates early or times out, or when no scorer
  /// is available. Other errors may bypass this hook.
  ///
  /// Use this hook, for example, to translate leaf facet counts to global ordinals.
  /// The default does nothing.
  fn finish(&mut self) -> Result<()> {
    Ok(())
  }
}

impl<T> LeafCollector for &mut T
where
  T: LeafCollector + ?Sized,
{
  type CompetitiveIterator<'a>
    = T::CompetitiveIterator<'a>
  where
    Self: 'a;

  fn set_scorer<SC: Scorable + ?Sized>(&mut self, scorer: &mut SC) -> Result<()> {
    (**self).set_scorer(scorer)
  }

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    (**self).collect(doc, scorer)
  }

  fn accepts_unscored_batches(&self) -> bool {
    (**self).accepts_unscored_batches()
  }

  fn collect_stream<DS: DocIdStream + ?Sized, SC: Scorable + ?Sized>(
    &mut self,
    stream: &mut DS,
    scorer: &mut SC,
  ) -> Result<()> {
    (**self).collect_stream(stream, scorer)
  }

  fn competitive_iterator(&mut self) -> Result<Option<Self::CompetitiveIterator<'_>>> {
    (**self).competitive_iterator()
  }

  fn finish(&mut self) -> Result<()> {
    (**self).finish()
  }
}

macro_rules! either_leaf_collector {
    (
        $vis:vis $name:ident, $iter:ident
        { $( $Variant:ident : $T:ident ),+ $(,)? }
    ) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> Display for $name<$( $T ),+>
        where
            $( $T: Display ),+
        {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self {
                    $( Self::$Variant(inner) => Display::fmt(inner, f), )+
                }
            }
        }

        impl<$( $T ),+> LeafCollector for $name<$( $T ),+>
        where
            $( $T: LeafCollector ),+
        {
            type CompetitiveIterator<'a> = crate::core::search::doc_id_set_iterator::$iter<$( $T::CompetitiveIterator<'a> ),+> where Self: 'a;

            fn set_scorer<SC: Scorable + ?Sized>(&mut self, scorer: &mut SC) -> Result<()> {
                match self {
                    $( Self::$Variant(inner) => inner.set_scorer(scorer), )+
                }
            }

            fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
                match self {
                    $( Self::$Variant(inner) => inner.collect(doc, scorer), )+
                }
            }

            fn accepts_unscored_batches(&self) -> bool {
                match self {
                    $( Self::$Variant(inner) => inner.accepts_unscored_batches(), )+
                }
            }

            fn collect_stream<DS: DocIdStream + ?Sized, SC: Scorable + ?Sized>(&mut self, stream: &mut DS, scorer: &mut SC) -> Result<()> {
                match self {
                    $( Self::$Variant(inner) => inner.collect_stream(stream,scorer), )+
                }
            }

            #[inline(always)]
            fn competitive_iterator(&mut self) -> Result<Option<Self::CompetitiveIterator<'_>>> {
                match self {
                    $( Self::$Variant(inner) => Ok(inner.competitive_iterator()?.map(crate::core::search::doc_id_set_iterator::$iter::$Variant)), )+
                }
            }

            fn finish(&mut self) -> Result<()> {
                match self {
                    $( Self::$Variant(inner) => inner.finish(), )+
                }
            }
        }
    };
}

either_leaf_collector!(
    pub LeafCollectorEnum2, DocIdSetIteratorEnum2
    { A: A, B: B }
);

either_leaf_collector!(
    pub LeafCollectorEnum3, DocIdSetIteratorEnum3
    { A: A, B: B, C: C }
);

#[inline]
pub(crate) fn collect_doc_stream<DS, SC, F>(
  stream: &mut DS,
  scorer: &mut SC,
  collect: F,
) -> Result<()>
where
  DS: DocIdStream + ?Sized,
  SC: Scorable + ?Sized,
  F: FnMut(i32, &mut SC) -> Result<()>,
{
  stream.for_each(&mut CollectorConsumer { scorer, collect })
}

struct CollectorConsumer<'a, SC: ?Sized, F> {
  scorer: &'a mut SC,
  collect: F,
}

impl<SC, F> DocIdStreamConsumer for CollectorConsumer<'_, SC, F>
where
  SC: Scorable + ?Sized,
  F: FnMut(i32, &mut SC) -> Result<()>,
{
  #[inline(always)]
  fn accept(&mut self, doc: i32) -> Result<()> {
    (self.collect)(doc, self.scorer)
  }

  #[inline(always)]
  fn accept_with_score(&mut self, doc: i32, score: f32) -> Result<()> {
    self.scorer.set_score(score)?;
    (self.collect)(doc, self.scorer)
  }
}
