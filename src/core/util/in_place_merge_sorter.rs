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
use crate::core::util::error::lucene_error::Result;
use crate::core::util::{BINARY_SORT_THRESHOLD, Sorter, check_range};

/// A stable merge sorter that merges in place without an auxiliary buffer.
/// It uses binary insertion sort on short ranges. This makes it useful for
/// small lists where allocation matters, and it performs well on sorted input.
pub struct InPlaceMergeSorter<S> {
  sub: S,
  pivot_index: usize,
}
impl<S> InPlaceMergeSorter<S> {
  /// Creates an in-place merge sorter using `sub` to compare and swap elements.
  pub fn new(sub: S) -> Self {
    InPlaceMergeSorter {
      sub,
      pivot_index: 0,
    }
  }
}

impl<S> InPlaceMergeSorter<S>
where
  S: Sorter,
{
  fn merge_sort(&mut self, from: usize, to: usize) -> Result<()> {
    if to - from < BINARY_SORT_THRESHOLD {
      self.binary_sort(from, to)
    } else {
      let mid = (from + to) >> 1;
      self.merge_sort(from, mid)?;
      self.merge_sort(mid, to)?;
      self.merge_in_place(from, mid, to)
    }
  }
}
impl<S> Sorter for InPlaceMergeSorter<S>
where
  S: Sorter,
{
  fn compare(&mut self, i: usize, j: usize) -> Result<i32> {
    self.sub.compare(i, j)
  }

  fn swap(&mut self, i: usize, j: usize) -> Result<()> {
    self.sub.swap(i, j)
  }

  fn set_pivot(&mut self, i: usize) -> Result<()> {
    self.pivot_index = i;
    Ok(())
  }

  fn compare_pivot(&mut self, j: usize) -> Result<i32> {
    self.compare(self.pivot_index, j)
  }

  fn sort(&mut self, from: usize, to: usize) -> Result<()> {
    check_range(from, to)?;
    self.merge_sort(from, to)
  }
}
