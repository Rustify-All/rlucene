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
use crate::core::search::matches_iterator::MatchesIterator;
use crate::core::util::error::lucene_error::Result;

/// Extends [`MatchesIterator`] with the gap and width information needed to
/// treat matches as intervals. This lets a source wrap the matches in an
/// [`IntervalIterator`](super::IntervalIterator) when constructing other matches.
pub trait IntervalMatchesIterator: MatchesIterator {
  /// The number of top-level gaps inside the current match.
  /// See [`IntervalIterator::gaps`](super::IntervalIterator::gaps).
  fn gaps(&self) -> Result<i32>;

  /// The width of the current match.
  /// See [`IntervalIterator::width`](super::IntervalIterator::width).
  fn width(&self) -> Result<i32>;
}
