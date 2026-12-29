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
use crate::core::util::comparator::Comparator;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::intro_sorter::IntroSorter;
use crate::core::util::sorter::Sorter;

/// An [`IntroSorter`] for mutable slices.
///
/// # Note
/// This is an internal API.
pub(crate) struct ArrayIntroSorter<'a, T, C> {
  pub arr: &'a mut [T],
  comparator: C,
  pivot: usize,
}

impl<'a, T, C> ArrayIntroSorter<'a, T, C> {
  /// Creates an introsort adapter for the given slice and comparator.
  pub fn new(arr: &'a mut [T], comparator: C) -> ArrayIntroSorter<'a, T, C> {
    ArrayIntroSorter {
      arr,
      comparator,
      pivot: 0,
    }
  }
}

impl<T, C> Sorter for ArrayIntroSorter<'_, T, C>
where
  C: Comparator<T>,
{
  fn compare(&mut self, i: usize, j: usize) -> Result<i32> {
    self.comparator.compare(&self.arr[i], &self.arr[j])
  }

  fn swap(&mut self, i: usize, j: usize) -> Result<()> {
    // The data pointed to by the pivot has been swapped.
    // We need to adjust the pivot value to ensure that
    // the value corresponding to the pivot remains unchanged.
    // To avoid Copying the value, we just swap the pivot index.
    let pivot = self.pivot;
    if pivot == i || pivot == j {
      self.pivot = if pivot == i { j } else { i };
    }
    self.arr.swap(i, j);
    Ok(())
  }

  fn set_pivot(&mut self, i: usize) -> Result<()> {
    self.pivot = i;
    Ok(())
  }

  fn compare_pivot(&mut self, i: usize) -> Result<i32> {
    self.comparator.compare(&self.arr[self.pivot], &self.arr[i])
  }

  fn sort(&mut self, from: usize, to: usize) -> Result<()> {
    IntroSorter::sort_range(self, from, to)?;
    Ok(())
  }
}

impl<T, C: Comparator<T>> IntroSorter for ArrayIntroSorter<'_, T, C> {}
