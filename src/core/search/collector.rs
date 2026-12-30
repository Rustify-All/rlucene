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
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::weight::Weight;
use crate::core::util::error::lucene_error::Result;

/// Collects raw search results for sorting, custom filtering, collation and
/// other processing. This is an experimental API for advanced use.
///
/// Lucene's core collectors implement this trait or
/// [`SimpleCollector`](super::simple_collector::SimpleCollector). Most applications
/// can use an existing collector or implement
/// [`TopDocsCollector`](super::top_docs_collector::TopDocsCollector).
///
/// * `TopDocsCollector` provides the top N documents according to a chosen
///   criterion once collection finishes.
/// * `TopScoreDocCollector` collects top hits by descending score, breaking
///   ties by ascending document ID. This is the most common collector.
///   [`IndexSearcher`] uses it when no explicit [`Sort`](super::sort::Sort) is given.
/// * [`TopFieldCollector`](super::top_field_collector::TopFieldCollector) collects
///   top hits by field. The searcher uses it for an explicit sort.
/// * [`PositiveScoresOnlyCollector`](super::positive_scores_only_collector::PositiveScoresOnlyCollector)
///   wraps another collector and excludes hits with scores at or below zero.
pub trait Collector {
  type LeafCollector<'a, IRC>: LeafCollector
  where
    Self: 'a,
    IRC: IndexReaderContext + 'a;
  /// Creates a [`LeafCollector`] for a leaf reader context. It may borrow the collector
  /// for the duration of this visit. The searcher also supplies the optional weight used
  /// to create scorers for the leaf.
  fn get_leaf_collector<'a, W, IRC, SIM>(
    &'a mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    weight: Option<&W>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::LeafCollector<'a, IRC>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
    IndexSearcher<IRC, SIM>: Sync;

  /// Indicates what features are required from the scorer.
  fn score_mode(&self) -> ScoreMode;

  /// Notifies the collector of the optional [`Weight`] before searching leaves. The default
  /// does nothing. [`Self::get_leaf_collector`] receives the weight separately and can use
  /// [`Weight::count`] when available.
  fn set_weight<W, IRC, SIM>(&self, _weight: Option<&W>) -> Result<()>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
  {
    Ok(())
  }
}
