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
use super::*;

/// Provides an [`IntervalIterator`] to an [`IntervalQuery`] for a given field and segment.
///
/// See [`Intervals`] for factory methods that create different kinds of sources.
pub trait IntervalsSource {
  /// The interval iterator produced for a leaf.
  type Iter<LR: LeafReader>: IntervalIterator;

  /// The matches iterator produced for one document in a leaf.
  type Matches<LR: LeafReader>: IntervalMatchesIterator;

  /// Creates an [`IntervalIterator`] over the minimal intervals defined by this source.
  ///
  /// Reads positions from `field` in the segment identified by `ctx`. Returns
  /// `None` if no intervals exist for that field in this segment.
  fn intervals<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>>;

  /// Returns an [`IntervalMatchesIterator`], a [`MatchesIterator`] over this
  /// source's intervals for document `doc` in the leaf context `ctx`.
  ///
  /// Reads positions from `field`. Returns `None` if no intervals exist for
  /// that document and field.
  fn matches<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
  ) -> Result<Option<Self::Matches<LR>>>;

  /// **Expert** Visits the tree of sources.
  fn visit<QV: QueryVisitor>(&self, field: &str, visitor: &mut QV) -> Result<()>;

  /// Returns the minimum possible width of an interval from this source.
  fn min_extent(&self) -> i32;

  /// **Expert** Returns the set of disjunctions that make up this source.
  ///
  /// Most implementations can return a vector containing only this source.
  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>>;
}
