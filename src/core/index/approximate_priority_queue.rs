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
use std::vec::Vec;

/// An approximate priority queue that favors higher weight buckets without
/// ensuring strict order. Each occupied slot holds `Some(entry)` and each
/// vacant slot holds `None`.
pub(crate) struct ApproximatePriorityQueue<T> {
  /// The first 64 slots are sparse, with heavier entries tending to land
  /// near the front. Overflow entries form a dense tail.
  pub(crate) slots: Vec<Option<T>>,
  /// One bit per sparse slot. A set bit marks an occupied slot.
  used_slots: u64,
}
impl<T> ApproximatePriorityQueue<T> {
  const SPARSE_SLOTS: usize = i64::BITS as usize;

  pub(crate) fn new() -> Self {
    let mut slots = Vec::with_capacity(Self::SPARSE_SLOTS);
    slots.resize_with(Self::SPARSE_SLOTS, || None);
    ApproximatePriorityQueue {
      slots,
      used_slots: 0,
    }
  }
}

impl<T> ApproximatePriorityQueue<T>
where
  T: IdentityId,
{
  /// Add an entry to this queue that has the provided weight.
  pub(crate) fn add(&mut self, entry: T, weight: i64) {
    // For positive weights, the leading-zero count puts larger powers of two
    // closer to the front. A zero weight starts at slot 64 in the dense tail.
    let expected_slot = weight.leading_zeros();
    // Invert the occupancy mask and count trailing zeros from the expected slot.
    // This finds the next free slot without scanning entries one by one.
    let free_slots = !self.used_slots;
    let offset = free_slots.wrapping_shr(expected_slot).trailing_zeros();
    let destination_slot = (expected_slot + offset) as usize;

    if destination_slot < Self::SPARSE_SLOTS {
      self.used_slots |= 1 << destination_slot;
      debug_assert!(self.slots[destination_slot].is_none());
      self.slots[destination_slot] = Some(entry);
    } else {
      self.slots.push(Some(entry));
    }
  }
  /// Removes the first entry that satisfies the predicate in scan order. This
  /// usually favors a high weight. Returns `None` if no entry matches, even
  /// when the queue still contains entries.
  pub(crate) fn poll<F>(&mut self, predicate: F) -> Option<T>
  where
    F: Fn(&T) -> bool,
  {
    // Visit occupied slots in the sparse prefix in increasing index order.
    let mut next_slot = 0;
    while next_slot < Self::SPARSE_SLOTS {
      let next_used_slot = next_slot + (self.used_slots >> next_slot).trailing_zeros() as usize;
      if next_used_slot >= Self::SPARSE_SLOTS {
        break;
      }
      if let Some(ref entry) = self.slots[next_used_slot] {
        if predicate(entry) {
          self.used_slots &= !(1 << next_used_slot);
          return self.slots[next_used_slot].take();
        } else {
          next_slot = next_used_slot + 1;
        }
      }
    }
    // Scan the dense tail backwards so a smaller set of indexing threads can
    // reuse the same entries. Removing near the end also shifts fewer elements.
    for i in (Self::SPARSE_SLOTS..self.slots.len()).rev() {
      if let Some(ref entry) = self.slots[i]
        && predicate(entry)
      {
        return self.slots.remove(i);
      }
    }
    // No entry matching the predicate was found.
    None
  }
  // Check entry identity across both regions for assertions.
  pub(crate) fn contains(&self, o: &str) -> bool {
    self
      .slots
      .iter()
      .any(|slot| slot.as_ref().is_some_and(|v| v.id() == o))
  }

  #[cfg(test)]
  pub(crate) fn is_empty(&self) -> bool {
    self.used_slots == 0 && self.slots.len() == Self::SPARSE_SLOTS
  }

  pub(crate) fn remove(&mut self, o: &str) -> Option<T> {
    let index = self
      .slots
      .iter()
      .position(|slot| slot.as_ref().is_some_and(|v| v.id() == o))?;

    if index < Self::SPARSE_SLOTS {
      self.used_slots &= !(1u64 << index);
      self.slots[index].take()
    } else {
      self.slots.remove(index)
    }
  }
}

pub(crate) trait IdentityId {
  fn id(&self) -> &str;
}
