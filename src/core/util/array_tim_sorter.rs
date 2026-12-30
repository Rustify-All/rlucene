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
use crate::core::util::{Comparator, Sorter, TimSorter, TimSorterBase};

/// A [`TimSorter`] for mutable slices.
///
/// # Note
/// This is an internal API.
pub struct ArrayTimSorter<'a, T, C> {
  arr: &'a mut [T],
  tmp: Vec<T>,
  max_temp_slots: usize,
  comparator: C,
  pivot_index: usize,
}
impl<'a, T, C: Comparator<T>> ArrayTimSorter<'a, T, C>
where
  T: Copy,
{
  /// Creates a TimSort adapter for the slice and comparator. The first save
  /// normally reserves `max_temp_slots` for temporary copies.
  pub fn new(
    arr: &'a mut [T],
    comparator: C,
    max_temp_slots: usize,
  ) -> TimSorter<ArrayTimSorter<'a, T, C>> {
    // Preserve Vec's constructor overflow behavior for oversized capacities.
    let tmp = if max_temp_slots > isize::MAX as usize / size_of::<T>().max(1) {
      Vec::with_capacity(max_temp_slots)
    } else {
      Vec::new()
    };
    let sub = ArrayTimSorter {
      arr,
      tmp,
      max_temp_slots,
      comparator,
      pivot_index: 0,
    };
    TimSorter::new(max_temp_slots, sub)
  }
}
impl<T, C: Comparator<T>> Sorter for ArrayTimSorter<'_, T, C>
where
  T: Copy,
{
  fn compare(&mut self, i: usize, j: usize) -> Result<i32> {
    self.comparator.compare(&self.arr[i], &self.arr[j])
  }

  fn swap(&mut self, i: usize, j: usize) -> Result<()> {
    self.arr.swap(i, j);
    Ok(())
  }

  fn set_pivot(&mut self, i: usize) -> Result<()> {
    self.pivot_index = i;
    Ok(())
  }

  fn compare_pivot(&mut self, j: usize) -> Result<i32> {
    self.compare(self.pivot_index, j)
  }
}
impl<T, C: Comparator<T>> TimSorterBase for ArrayTimSorter<'_, T, C>
where
  T: Copy,
{
  fn copy(&mut self, src: usize, dest: usize) -> Result<()> {
    self.arr[dest] = self.arr[src];
    Ok(())
  }

  fn save(&mut self, start: usize, len: usize) -> Result<()> {
    if self.tmp.capacity() == 0 {
      self.tmp.reserve_exact(self.max_temp_slots);
    }
    self.tmp.clear();
    self.tmp.extend_from_slice(&self.arr[start..start + len]);
    Ok(())
  }

  fn restore(&mut self, src: usize, dest: usize) {
    self.arr[dest] = self.tmp[src];
  }

  fn compare_saved(&self, i: usize, j: usize) -> Result<i32> {
    self.comparator.compare(&self.tmp[i], &self.arr[j])
  }
}
