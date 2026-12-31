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
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::Number;
use crate::core::util::priority_queue::{Compare, PriorityQueue};
use std::ops::{Deref, DerefMut};

/// Keeps the highest values, breaking ties in favor of smaller ordinals.
pub struct TopOrdAndNumberQueue<E> {
  queue: PriorityQueue<E, OrdAndValueComparator>,
}

/// An entry with an ordinal and a value of the queue's concrete numeric type.
pub trait OrdAndValue: Default {
  /// Returns whether this entry ranks below the other entry.
  fn less_than(&self, other: &Self) -> bool;

  /// Returns the stored value for the facet result.
  fn get_value(&self) -> Number;
}

impl<E: OrdAndValue> TopOrdAndNumberQueue<E> {
  /// Creates an empty queue with room for up to `top_n` entries.
  pub fn new(top_n: i32) -> Result<Self> {
    let max_size = usize::try_from(top_n).map_err(|_| {
      LuceneError::illegal_argument(format!(
        "maxSize must be >= 0 and < {}; got: {top_n}",
        ArrayUtil::MAX_ARRAY_LENGTH
      ))
    })?;
    Ok(Self {
      queue: PriorityQueue::new(max_size, OrdAndValueComparator)?,
    })
  }

  /// Compares entries using the ordering defined by their concrete type.
  pub fn less_than(&self, a: &E, b: &E) -> bool {
    a.less_than(b)
  }

  /// Creates a default entry of the queue’s concrete type. The built-in numeric entries
  /// initialize the ordinal and value to zero.
  pub fn new_ord_and_value(&self) -> E {
    E::default()
  }
}

/// Adapts the entry ordering to the shared priority queue.
pub struct OrdAndValueComparator;

impl<E: OrdAndValue> Compare<E> for OrdAndValueComparator {
  fn less_than(&self, a: &E, b: &E) -> Result<bool> {
    Ok(a.less_than(b))
  }
}

impl<E> Deref for TopOrdAndNumberQueue<E> {
  type Target = PriorityQueue<E, OrdAndValueComparator>;

  fn deref(&self) -> &Self::Target {
    &self.queue
  }
}

impl<E> DerefMut for TopOrdAndNumberQueue<E> {
  fn deref_mut(&mut self) -> &mut Self::Target {
    &mut self.queue
  }
}
