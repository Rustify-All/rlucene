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
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::bulk_scorer::BulkScorer;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::scorer::Scorer;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::weight::DefaultBulkScorer;
use crate::core::util::error::lucene_error::Result;
#[cfg(test)]
use std::any::Any;

/// A supplier of [`Scorer`].
///
/// This allows to get an estimate of the cost before building the [`Scorer`].
pub trait ScorerSupplier<
  IRC: IndexReaderContext,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: Similarity,
{
  type Scorer: Scorer;
  type BulkScorer: BulkScorer;

  /// Builds the scorer for this leaf `context` and `searcher`. Call at most once.
  ///
  /// `lead_cost` estimates the work of the iterator driving the search. It gives
  /// an approximate upper bound on calls to `next_doc`, `advance` and two-phase
  /// `matches`. When unknown, pass `i64::MAX` to favor efficient full traversal.
  fn get(
    &mut self,
    lead_cost: i64,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Scorer>
  where
    IndexSearcher<IRC, SIM>: Sync;

  /// Requests a bulk scorer for the leaf. Implementations can specialize range
  /// scoring or use [`Self::default_bulk_scorer`], which calls [`Self::get`] with
  /// `i64::MAX` and wraps the scorer in [`DefaultBulkScorer`].
  fn bulk_scorer(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::BulkScorer>>
  where
    IndexSearcher<IRC, SIM>: Sync;
  fn default_bulk_scorer(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<DefaultBulkScorer<Self::Scorer>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let scorer = self.get(i64::MAX, context, searcher)?;
    Ok(DefaultBulkScorer::new(scorer))
  }

  /// Estimates the [iteration cost](crate::core::search::doc_id_set_iterator::DocIdSetIterator::cost)
  /// of the scorer [`Self::get`] would build. Computing the estimate can itself be
  /// expensive, so request it only when needed.
  fn cost(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i64>
  where
    IndexSearcher<IRC, SIM>: Sync;

  /// Marks this supplier as producing the final scores passed to the collector.
  /// A partial contribution still needs to be combined with other scores and may
  /// not be able to use the collector’s threshold directly.
  ///
  /// The searcher can also call this when scores are unnecessary. Check the score
  /// mode before preparing to handle competitive-score updates. The default
  /// does nothing.
  fn set_top_level_scoring_clause(&mut self) -> Result<()> {
    Ok(())
  }
  #[cfg(test)]
  fn as_any(&mut self) -> &mut dyn std::any::Any {
    unreachable!("")
  }
}

impl<IRC, T, SIM> ScorerSupplier<IRC, SIM> for Box<T>
where
  SIM: Similarity,
  IRC: IndexReaderContext,
  T: ScorerSupplier<IRC, SIM> + ?Sized,
{
  type Scorer = T::Scorer;
  type BulkScorer = T::BulkScorer;

  fn get(
    &mut self,
    lead_cost: i64,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Scorer>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    (**self).get(lead_cost, context, searcher)
  }

  fn bulk_scorer(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::BulkScorer>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    (**self).bulk_scorer(context, searcher)
  }

  fn default_bulk_scorer(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<DefaultBulkScorer<Self::Scorer>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    (**self).default_bulk_scorer(context, searcher)
  }

  fn cost(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i64>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    (**self).cost(context, searcher)
  }

  fn set_top_level_scoring_clause(&mut self) -> Result<()> {
    (**self).set_top_level_scoring_clause()
  }
  #[cfg(test)]
  fn as_any(&mut self) -> &mut dyn Any {
    (**self).as_any()
  }
}
