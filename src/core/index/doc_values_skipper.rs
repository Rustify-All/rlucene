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
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::util::error::lucene_error::Result;

/// Forward-only iterator over nested intervals of doc values. Level zero is the
/// finest interval. Higher levels cover that interval and can allow larger skips.
/// Move by document ID with [`Self::advance`] or skip disjoint value ranges with
/// [`Self::advance_with_range`].
pub trait DocValuesSkipper {
  /// Advances to intervals covering the next document with a value at or after
  /// `target`, or exhausts the skipper. The target must be strictly greater than
  /// `max_doc_id_with_level(0)`. If the target has no value, the minimum document
  /// ID of the new interval can be greater than the target.
  fn advance(&mut self, target: i32) -> Result<()>;

  /// Return the number of levels. This number may change when moving to a
  /// different interval.
  fn num_levels(&self) -> usize;

  /// Returns the inclusive lower document ID bound, `-1` before positioning or
  /// [`NO_MORE_DOCS`] after exhaustion. Moving to a higher level can only decrease
  /// this bound or leave it unchanged.
  fn min_doc_id_with_level(&self, level: usize) -> i32;

  /// Returns the inclusive upper document ID bound, `-1` before positioning or
  /// [`NO_MORE_DOCS`] after exhaustion. Moving to a higher level can only increase
  /// this bound or leave it unchanged.
  fn max_doc_id_with_level(&self, level: usize) -> i32;

  /// Return the minimum value of the interval at the given level, inclusive.
  ///
  /// NOTE: It is only guaranteed that values in this interval are greater
  /// than or equal to the returned value. There is no guarantee that one
  /// document actually has this value.
  fn min_value_with_level(&self, level: usize) -> i64;

  /// Return the maximum value of the interval at the given level, inclusive.
  ///
  /// NOTE: It is only guaranteed that values in this interval are less than
  /// or equal to the returned value. There is no guarantee that one
  /// document actually has this value.
  fn max_value_with_level(&self, level: usize) -> i64;

  /// Return the number of documents that have a value in the interval
  /// associated with the given level.
  fn doc_count_with_level(&self, level: usize) -> i32;

  /// Return the global minimum value.
  ///
  /// NOTE: It is only guaranteed that values are greater than or equal to the
  /// returned value. There is no guarantee that one document actually has
  /// this value.
  fn min_value(&self) -> i64;

  /// Return the global maximum value.
  ///
  /// NOTE: It is only guaranteed that values are less than or equal to the
  /// returned value. There is no guarantee that one document actually has
  /// this value.
  fn max_value(&self) -> i64;

  /// Return the global number of documents with a value for the field.
  fn doc_count(&self) -> i32;

  /// Skips intervals whose value bounds are disjoint from the inclusive query range.
  /// Stops at a possible match at level zero or exhausts the skipper. Overlap alone
  /// does not guarantee that a document has a matching value.
  fn advance_with_range(&mut self, min_value: i64, max_value: i64) -> Result<()> {
    if self.min_doc_id_with_level(0) == -1 {
      // Request the first interval at or after document zero on the first call.
      self.advance(0)?;
    }
    // Keep the current interval if its bounds overlap the requested range.
    while self.min_doc_id_with_level(0) != NO_MORE_DOCS
      && (self.min_value_with_level(0) > max_value || self.max_value_with_level(0) < min_value)
    {
      let mut max_doc_id = self.max_doc_id_with_level(0);
      let mut next_level = 1;
      // Climb through disjoint enclosing intervals and advance past the largest one
      // that can be ruled out. Stop climbing at the first possible overlap.
      while next_level < self.num_levels()
        && (self.min_value_with_level(next_level) > max_value
          || self.max_value_with_level(next_level) < min_value)
      {
        max_doc_id = self.max_doc_id_with_level(next_level);
        next_level += 1;
      }
      self.advance(max_doc_id + 1)?;
    }
    Ok(())
  }
}
