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
use crate::core::index::approximate_priority_queue::IdentityId;
use crate::core::index::concurrent_approximate_priority_queue::ConcurrentApproximatePriorityQueue;
use crate::core::util::error::lucene_error::Result;
use std::sync::atomic::{AtomicI32, Ordering};

/// A `ConcurrentApproximatePriorityQueue` whose entries implement [`Lock`].
pub(crate) struct LockableConcurrentApproximatePriorityQueue<T> {
  queue: ConcurrentApproximatePriorityQueue<T>,
  add_and_unlock_counter: AtomicI32,
}
impl<T> LockableConcurrentApproximatePriorityQueue<T> {
  #[cfg(test)]
  pub(crate) fn with_concurrency(concurrency: usize) -> Result<Self> {
    Ok(Self {
      queue: ConcurrentApproximatePriorityQueue::with_concurrency(concurrency)?,
      add_and_unlock_counter: AtomicI32::new(0),
    })
  }

  pub(crate) fn new() -> Result<Self> {
    Ok(Self {
      queue: ConcurrentApproximatePriorityQueue::new()?,
      add_and_unlock_counter: AtomicI32::new(0),
    })
  }
}

impl<T> LockableConcurrentApproximatePriorityQueue<T>
where
  T: Clone + Lock + IdentityId,
{
  /// Locks an entry before removing it from the queue. Returns `None` if
  /// no entry can be found and locked.
  pub(crate) fn lock_and_poll(&self) -> Option<T> {
    loop {
      let prev = self.add_and_unlock_counter.load(Ordering::SeqCst);
      if let Some(entry) = self.queue.poll(|e| e.try_lock()) {
        return Some(entry);
      }
      // An entry could have been added and unlocked during the scan. Retry if that happened
      // before concluding there is nothing available.
      if prev == self.add_and_unlock_counter.load(Ordering::SeqCst) {
        break;
      }
    }
    None
  }
  /// Removes the entry with this identity, if present, without acquiring its lock.
  pub(crate) fn remove(&self, o: &str) -> Option<T> {
    self.queue.remove(o)
  }
  /// Used only for assertions.
  pub(crate) fn contains(&self, o: &str) -> bool {
    self.queue.contains(o)
  }

  /// Queues the entry before releasing its lock through a cloned handle. Advance
  /// the retry counter only after the unlock succeeds.
  pub(crate) fn add_and_unlock(&self, entry: T, weight: i64) -> Result<()> {
    let entry_to_unlock = entry.clone();
    self.queue.add(entry, weight);
    entry_to_unlock.unlock()?;
    self.add_and_unlock_counter.fetch_add(1, Ordering::SeqCst);
    Ok(())
  }
}

pub(crate) trait Lock {
  fn lock(&self);
  fn try_lock(&self) -> bool;
  fn unlock(&self) -> Result<()>;
}
