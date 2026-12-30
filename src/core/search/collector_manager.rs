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
use crate::core::search::collector::Collector;
use crate::core::util::error::lucene_error::Result;

/// Coordinates collectors for parallel searches. [`Self::new_collector`] supplies a fresh
/// collector for each task. All collectors in a search must use the same score mode. Once
/// the tasks finish, [`Self::reduce`] combines their results.
///
/// A leaf can be split across tasks. Different collectors may receive the same
/// [`LeafReaderContext`](crate::core::index::leaf_reader_context::LeafReaderContext)
/// through [`Collector::get_leaf_collector`]. Coordinate any work that should run just
/// once per segment in the manager.
///
/// See [`IndexSearcher::search_with_collector_manager`](crate::core::search::index_searcher::IndexSearcher::search_with_collector_manager).
///
/// This API is experimental.
pub trait CollectorManager {
  /// The collector type assigned to each search task.
  type C: Collector;

  /// The final reduced result type.
  type T;

  /// Return a new collector. This **must return a different instance on each call**.
  fn new_collector(&self) -> Result<Self::C>;

  /// Consumes the collectors after collection has finished on all of them. For example,
  /// a top-score manager can gather each collector’s hits and merge the score-ordered
  /// lists with `merge_top_docs`.
  fn reduce(&self, collectors: Vec<Self::C>) -> Result<Self::T>;
}

impl<M> CollectorManager for &M
where
  M: CollectorManager + ?Sized,
{
  type C = M::C;
  type T = M::T;

  fn new_collector(&self) -> Result<Self::C> {
    (**self).new_collector()
  }

  fn reduce(&self, collectors: Vec<Self::C>) -> Result<Self::T> {
    (**self).reduce(collectors)
  }
}
