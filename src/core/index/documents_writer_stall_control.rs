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
use parking_lot::{Condvar, Mutex};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::thread::ThreadId;
use std::time::Duration;
/// Temporarily blocks indexing when flushing falls behind. Flush control sets the
/// stall flag when active plus flushing bytes exceed twice the configured RAM
/// buffer while active bytes alone remain below that limit. This lets completed
/// flushes relieve the pressure. If active bytes alone reach the limit, indexing
/// must be able to continue so more writers can be selected for flushing.
///
/// Waiters wake on a change of state or a timeout. The indexing loop can then
/// help with queued flushes and check whether it still needs to wait.
pub(crate) struct DocumentsWriterStallControl {
  inner: Mutex<State>,
  pausing: Condvar,
  stalled: AtomicBool,
}
pub(crate) struct State {
  // Number of threads currently in the timed wait.
  num_waiting: i32,
  // Remains true after the first stall, even when indexing resumes.
  was_stalled: bool,
  // Debug assertions track each waiting thread by identity.
  waiting: HashMap<ThreadId, bool>,
}

impl DocumentsWriterStallControl {
  pub(crate) fn new() -> Self {
    Self {
      inner: Mutex::new(State {
        num_waiting: 0,
        was_stalled: false,
        waiting: HashMap::new(),
      }),
      pausing: Condvar::new(),
      stalled: AtomicBool::new(false),
    }
  }
  /// Publishes the stall decision supplied by flush control. On either transition,
  /// wake all waiters so they can recheck the flag and pending flush work.
  pub(crate) fn update_stalled(&self, stalled: bool) {
    let mut st = self.inner.lock();
    let prev = self.stalled.load(Ordering::SeqCst);
    if prev != stalled {
      self.stalled.store(stalled, Ordering::SeqCst);
      if stalled {
        st.was_stalled = true;
      }
      self.pausing.notify_all();
    }
  }
  /// If indexing is stalled, waits for a notification or a timeout of one
  /// second. Callers may need to check the stall condition again.
  pub(crate) fn wait_if_stalled(&self) {
    if self.stalled.load(Ordering::SeqCst) {
      let mut st = self.inner.lock();
      if self.stalled.load(Ordering::SeqCst) {
        self.inc_waiters(&mut st);
        // Return on the first wakeup so the caller can recheck flush work. The timeout also
        // lets it recover if a notification was missed.
        let _ = self.pausing.wait_for(&mut st, Duration::from_millis(1000));

        self.decr_waiters(&mut st);
      }
    }
  }
  pub(crate) fn any_stalled_threads(&self) -> bool {
    self.stalled.load(Ordering::SeqCst)
  }
  fn inc_waiters(&self, st: &mut State) {
    st.num_waiting += 1;
    debug_assert!(st.waiting.insert(thread::current().id(), true).is_none());
    debug_assert!(st.num_waiting > 0);
  }

  fn decr_waiters(&self, st: &mut State) {
    st.num_waiting -= 1;
    debug_assert!(st.waiting.remove(&thread::current().id()).is_some());
    debug_assert!(st.num_waiting >= 0);
  }
  // Tests distinguish current waiters, a previous stall and the current stall flag.
  #[cfg(test)]
  pub(crate) fn has_blocked(&self) -> bool {
    let st = self.inner.lock();
    st.num_waiting > 0
  }

  #[cfg(test)]
  pub(crate) fn get_num_waiting(&self) -> i32 {
    let st = self.inner.lock();
    st.num_waiting
  }

  #[cfg(test)]
  pub(crate) fn is_healthy(&self) -> bool {
    // Read the published stall state directly without taking the waiter lock.
    !self.stalled.load(Ordering::SeqCst)
  }

  #[cfg(test)]
  pub(crate) fn is_thread_queued(&self, tid: &ThreadId) -> bool {
    let st = self.inner.lock();
    st.waiting.contains_key(tid)
  }

  #[cfg(test)]
  pub(crate) fn was_stalled(&self) -> bool {
    let st = self.inner.lock();
    st.was_stalled
  }

  #[cfg(test)]
  pub(crate) fn notify_all(&self) {
    let _st = self.inner.lock();
    self.pausing.notify_all();
  }
}
