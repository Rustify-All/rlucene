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
use std::borrow::Borrow;

use crate::core::index::approximate_priority_queue::IdentityId;
use crate::core::index::documents_writer::{DocumentsWriter, FlushNotifications};
use crate::core::index::documents_writer_delete_queue::DocumentsWriterDeleteQueue;

use crate::core::index::documents_writer_per_thread::{DocumentsWriterPerThread, State};
use crate::core::index::documents_writer_per_thread_pool::{
  DocumentsWriterPerThreadPool, DwptWrapper,
};
use crate::core::index::documents_writer_stall_control::DocumentsWriterStallControl;
use crate::core::index::flush_policy::FlushPolicy;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::DISABLE_AUTO_FLUSH;
use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::index::lockable_concurrent_approximate_priority_queue::Lock;
use crate::core::store::directory::Directory;
use crate::core::util::TryIntoInt;
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::info_stream::{InfoStream, InfoStreamMT};
use parking_lot::{Condvar, Mutex, MutexGuard};
use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// Controls flushing of per-thread document writers during indexing.
/// Tracks memory consumption per writer and consults the configured flush
/// policy. A writer exceeding the hard per-thread RAM limit can also be
/// marked for flushing independently of the policy to avoid exhausting
/// its address space.
pub struct DocumentsWriterFlushControl<D>
where
  D: Directory,
{
  flush_deletes: AtomicBool,
  closed: AtomicBool,
  pub(crate) info_stream: InfoStreamMT,
  pub(crate) inner: Mutex<Inner<D>>,
  pub(crate) stall_control: DocumentsWriterStallControl,
  pausing: Condvar,
  pub(crate) per_thread_pool: DocumentsWriterPerThreadPool<D>,
  pub(crate) delete_queue: Mutex<Arc<DocumentsWriterDeleteQueue>>,
}
pub struct Inner<D>
where
  D: Directory,
{
  // Once flushing by RAM has been disabled, the RAM limit can no longer
  // bound the amount of memory accumulated by a writer.
  flush_by_ram_was_disabled: bool,
  // Highest buffer limit seen by the memory assertion, in MiB.
  max_configured_ram_buffer: f64,
  hard_max_bytes_per_dwpt: i64,
  active_bytes: i64,
  flush_bytes: i64,
  num_pending: i32,
  full_flush: bool,
  // After marking, the pool must never return a writer tied to the old delete queue.
  full_flush_mark_done: bool,
  // A commit or near-real-time refresh can enqueue writers for a full flush.
  // Indexing threads can help by taking ready writers from the front.
  flush_queue: VecDeque<Arc<DwptWrapper<D>>>,
  // A writer nearing its RAM limit can become pending during a full
  // flush. Check it out so it cannot grow further, then hold it here
  // until its delete queue is eligible to flush.
  blocked_flushes: VecDeque<Arc<DwptWrapper<D>>>,
  // Includes writers waiting in flush_queue as well as writers actively flushing.
  // The flush completes only after all of them have been removed.
  flushing_writers: Vec<Arc<DwptWrapper<D>>>,
  stall_start_ns: Instant,
  // High-water marks for the RAM assertions. Track the largest individual
  // increase separately to allow for documents added while writers stall.
  peak_active_bytes: i64,
  peak_flush_bytes: i64,
  peak_net_bytes: i64,
  peak_delta: i64,
  num_docs_since_stalled: i32,
}

impl<D> DocumentsWriterFlushControl<D>
where
  D: Directory,
{
  pub(crate) fn new<L>(config: &L, delete_queue: Arc<DocumentsWriterDeleteQueue>) -> Result<Self>
  where
    L: LiveIndexWriterConfig,
  {
    // Initialize the counters and flush queues for the configured per-writer limit.
    let inner = Inner {
      flush_by_ram_was_disabled: false,
      max_configured_ram_buffer: 0f64,
      hard_max_bytes_per_dwpt: i64::from(config.get_ram_per_thread_hard_limit_mb()) * 1024 * 1024,
      active_bytes: 0,
      flush_bytes: 0,
      num_pending: 0,
      full_flush: false,
      full_flush_mark_done: false,
      flush_queue: VecDeque::new(),
      blocked_flushes: VecDeque::new(),
      flushing_writers: Vec::new(),
      stall_start_ns: Instant::now(),
      peak_active_bytes: 0,
      peak_flush_bytes: 0,
      peak_net_bytes: 0,
      peak_delta: 0,
      num_docs_since_stalled: 0,
    };

    Ok(DocumentsWriterFlushControl {
      flush_deletes: AtomicBool::new(false),
      closed: AtomicBool::new(false),
      info_stream: config.get_info_stream(),
      inner: Mutex::new(inner),
      stall_control: DocumentsWriterStallControl::new(),
      pausing: Condvar::new(),
      per_thread_pool: DocumentsWriterPerThreadPool::new()?,
      delete_queue: Mutex::new(delete_queue),
    })
  }

  pub(crate) fn active_bytes(&self, inner: Option<&Inner<D>>) -> i64 {
    let inner = match inner {
      Some(inner) => inner,
      None => &mut *self.inner.lock(),
    };
    inner.active_bytes
  }

  pub(crate) fn get_flushing_bytes(&self, inner: Option<&Inner<D>>) -> i64 {
    let inner = match inner {
      Some(inner) => inner,
      None => &mut *self.inner.lock(),
    };
    inner.flush_bytes
  }

  pub(crate) fn net_bytes(&self, inner: Option<&Inner<D>>) -> i64 {
    let inner = match inner {
      Some(inner) => inner,
      None => &mut *self.inner.lock(),
    };
    inner.flush_bytes + inner.active_bytes
  }

  fn stall_limit_bytes<L>(&self, config: &L) -> i64
  where
    L: LiveIndexWriterConfig,
  {
    let max_ram_mb = config.get_ram_buffer_size_mb();
    if max_ram_mb != DISABLE_AUTO_FLUSH as f64 {
      (2.0 * (max_ram_mb * 1024.0 * 1024.0)) as i64
    } else {
      i64::MAX
    }
  }
  fn assert_memory<L>(&self, inner: &mut Inner<D>, config: &L) -> bool
  where
    L: LiveIndexWriterConfig,
  {
    let max_ram_mb = config.get_ram_buffer_size_mb();
    // Flushing by document count alone can accumulate more bytes than a later
    // RAM limit allows. Only check the bound if RAM flushing stayed enabled.
    if max_ram_mb != DISABLE_AUTO_FLUSH as f64 && !inner.flush_by_ram_was_disabled {
      // A smaller limit does not reclaim bytes that are already buffered.
      inner.max_configured_ram_buffer =
        CoreHelper::max_f64(max_ram_mb, inner.max_configured_ram_buffer);
      let flush_bytes = inner.flush_bytes;
      let active_bytes = inner.active_bytes;
      let num_pending = inner.num_pending;

      let ram = flush_bytes + active_bytes;
      let ram_buffer_bytes = (inner.max_configured_ram_buffer * 1024.0 * 1024.0) as i64;
      // Use twice the largest observed RAM budget as the base allowance. Add one peak
      // delta per pending, flushing or blocked writer and per accounting update that
      // completed while stalled, since work already in flight can still add bytes.

      let expected = (2 * ram_buffer_bytes)
        + ((num_pending as i64
          + self.num_flushing_dwpt(Some(inner)) as i64
          + self.num_blocked_flushes(Some(inner)) as i64)
          * inner.peak_delta)
        + (inner.num_docs_since_stalled as i64 * inner.peak_delta);
      // Check the combined active and flushing bytes against this allowance.
      if inner.peak_delta < (ram_buffer_bytes >> 1) {
        // With a small RAM budget, several threads can still be processing
        // large documents when the document count triggers a flush. Such
        // threads may reach this assertion before the stall check. Only test
        // the bound if the peak increase is less than half the RAM budget.
        debug_assert!(
          ram <= expected,
          "actual mem: {} byte, expected mem: {} byte, flush mem: {}, active mem: {}, pending DWPT: {}, flushing DWPT: {}, blocked DWPT: {}, peakDelta mem: {} bytes, ramBufferBytes={}, maxConfiguredRamBuffer={}",
          ram,
          expected,
          flush_bytes,
          active_bytes,
          num_pending,
          self.num_flushing_dwpt(Some(inner)),
          self.num_blocked_flushes(Some(inner)),
          inner.peak_delta,
          ram_buffer_bytes,
          inner.max_configured_ram_buffer
        );
      }
    } else {
      inner.flush_by_ram_was_disabled = true;
    }
    true
  }

  // Maintain high-water marks for debug assertions.
  fn update_peaks(&self, delta: i64, inner: &mut Inner<D>) {
    let net = self.net_bytes(Some(inner));
    let active = inner.active_bytes;
    let flush = inner.flush_bytes;

    inner.peak_active_bytes = inner.peak_active_bytes.max(active);
    inner.peak_flush_bytes = inner.peak_flush_bytes.max(flush);
    inner.peak_net_bytes = inner.peak_net_bytes.max(net);
    inner.peak_delta = inner.peak_delta.max(delta);
  }
  /// Returns the byte threshold for reporting a writer's accumulated RAM delta.
  /// Use the per-thread hard limit as the reference when RAM flushing is disabled.
  fn ram_buffer_granularity<L>(&self, config: &L) -> i64
  where
    L: LiveIndexWriterConfig,
  {
    let mut ram_buffer_mb = config.get_ram_buffer_size_mb();
    if ram_buffer_mb == DISABLE_AUTO_FLUSH as f64 {
      ram_buffer_mb = config.get_ram_per_thread_hard_limit_mb() as f64;
    }
    // Use 1/1024 of the reference budget, about 0.1%.
    let mut granularity = (ram_buffer_mb * 1024.0) as i64;
    // Cap the threshold at 16 KiB. Across 64 writers, unreported positive deltas
    // below that threshold account for less than 1 MiB.
    granularity = granularity.min(16 * 1024);
    granularity
  }
  pub(crate) fn do_after_document<L>(
    &self,
    per_thread: &MutexGuard<'_, DocumentsWriterPerThread<D>>,
    config: &L,
  ) -> Result<Option<Arc<DwptWrapper<D>>>>
  where
    L: LiveIndexWriterConfig,
  {
    let delta = per_thread.get_commit_last_bytes_used_delta()?;
    // Batch small RAM deltas to reduce contention. If document-count flushing is enabled,
    // run the accounting step for every completed update, even for a tiny byte delta.
    if config.get_max_buffered_docs() == DISABLE_AUTO_FLUSH
      && delta < self.ram_buffer_granularity(config)
    {
      // Leave the last committed byte count unchanged so this delta carries forward.
      return Ok(None);
    }
    let mut inner = self.inner.lock();
    // Measure outside the lock to keep the critical section short. Commit
    // the delta here because `set_flush_pending` reads the committed byte
    // count and transfers it between counters under this same lock,
    // without locking the per-thread writer.
    per_thread.commit_last_bytes_used(delta)?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      // A delete may already have made this writer pending and moved
      // its previous usage to `flush_bytes`. Charge the delta to the
      // counter that now owns the writer's memory.
      if per_thread.is_flush_pending() {
        inner.flush_bytes += delta;
        if cfg!(debug_assertions) {
          self.update_peaks(delta, &mut inner);
        }
      } else {
        inner.active_bytes += delta;
        if cfg!(debug_assertions) {
          self.update_peaks(delta, &mut inner);
        }
        config
          .get_flush_policy()
          .on_change(self, &mut inner, Some(per_thread), config)?;
        if !per_thread.is_flush_pending()
          && per_thread.ram_bytes_used()? > inner.hard_max_bytes_per_dwpt
        {
          // Enforce the hard per-writer limit even if the policy did
          // not select this writer. Its signed 32-bit buffer offsets
          // cannot address more than 2 GiB.
          self.set_flush_pending(&per_thread.state, Some(&mut inner), config)?;
        }
      }
      self.checkout(&mut inner, per_thread, false, config)
    }));

    let stall = self.update_stall_state(&mut inner, config)?;
    debug_assert!(
      self.assert_num_docs_since_stalled(stall, &mut inner)
        && self.assert_memory(&mut inner, config)
    );

    unwrap_caught_result!(result)
  }
  fn checkout<L>(
    &self,
    inner: &mut Inner<D>, // Exclusive access to the flush control state.
    per_thread: &MutexGuard<'_, DocumentsWriterPerThread<D>>,
    mark_pending: bool,
    config: &L,
  ) -> Result<Option<Arc<DwptWrapper<D>>>>
  where
    L: LiveIndexWriterConfig,
  {
    if inner.full_flush {
      if per_thread.is_flush_pending() {
        self.checkout_and_block(per_thread, inner);
        return self.next_pending_flush(Some(inner), config);
      }
    } else {
      if mark_pending {
        debug_assert!(!per_thread.is_flush_pending());
        self.set_flush_pending(&per_thread.state, Some(inner), config)?;
      }
      if per_thread.is_flush_pending() {
        return Ok(Some(self.check_out_for_flush(per_thread, inner, config)?));
      }
    }
    Ok(None)
  }
  fn assert_num_docs_since_stalled(&self, stalled: bool, inner: &mut Inner<D>) -> bool {
    // Track accounting updates that finish while stalled. Work already in flight can cross
    // the stall check before the flag is set, so the debug memory bound needs an allowance
    // for these increments. Reset the count when the stall ends.
    if stalled {
      inner.num_docs_since_stalled += 1;
    } else {
      inner.num_docs_since_stalled = 0;
    }
    true
  }
  pub(crate) fn do_after_flush<L, W>(
    &self,
    inner: Option<&mut Inner<D>>,
    dwpt: W,
    config: &L,
  ) -> Result<()>
  where
    L: LiveIndexWriterConfig,
    W: Borrow<Arc<DwptWrapper<D>>>,
  {
    let dwpt = dwpt.borrow();
    let inner = match inner {
      Some(inner) => inner,
      None => &mut *self.inner.lock(),
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      debug_assert!(inner.flushing_writers.contains(dwpt));
      if let Some(pos) = inner
        .flushing_writers
        .iter()
        .position(|w| w.state.id == dwpt.state.id)
      {
        inner.flushing_writers.remove(pos);
      }
      inner.flush_bytes -= dwpt.state.get_last_committed_bytes_used();
      debug_assert!(self.assert_memory(inner, config));
      Ok(())
    }));

    let stall_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      self.update_stall_state(inner, config)
    }));
    self.pausing.notify_all();

    unwrap_caught_result!(stall_result)?;
    unwrap_caught_result!(result)
  }
  fn update_stall_state<L>(&self, inner: &mut Inner<D>, config: &L) -> Result<bool>
  where
    L: LiveIndexWriterConfig,
  {
    let limit = self.stall_limit_bytes(config);
    let active = inner.active_bytes;
    let flush = inner.flush_bytes;
    // Stall only when completing flushes can bring memory below the limit. A large document can
    // put active bytes alone over a small buffer's limit. Waiting then would prevent the
    // indexing work needed to start another flush.
    let stall = (active + flush) > limit && active < limit && !self.closed.load(Ordering::SeqCst);

    if self.info_stream.is_enabled("DWFC") && stall != self.stall_control.any_stalled_threads() {
      if stall {
        self.info_stream.message(
          "DW",
          &format!(
            "now stalling flushes: netBytes: {:.1} MB flushBytes: {:.1} MB fullFlush: {}",
            (self.net_bytes(Some(inner)) as f64) / 1024.0 / 1024.0,
            (self.get_flushing_bytes(Some(inner)) as f64) / 1024.0 / 1024.0,
            inner.full_flush
          ),
        )?;
        inner.stall_start_ns = Instant::now()
      } else {
        let elapsed = Instant::now()
          .duration_since(inner.stall_start_ns)
          .as_secs_f64()
          * 1000.0;
        self.info_stream.message(
                        "DW",
                        &format!(
                            "done stalling flushes for {:.1} msec: netBytes: {:.1} MB flushBytes: {:.1} MB fullFlush: {}",
                            elapsed,
                            (self.net_bytes(Some(inner)) as f64) / 1024.0 / 1024.0,
                            (self.get_flushing_bytes(Some(inner)) as f64) / 1024.0 / 1024.0,
                            inner.full_flush
                        ),
                    )?;
      }
    }

    self.stall_control.update_stalled(stall);
    Ok(stall)
  }

  pub(crate) fn wait_for_flush(&self) {
    let mut inner = self.inner.lock();
    while !inner.flushing_writers.is_empty() {
      self.pausing.wait(&mut inner);
    }
  }
  /// Marks a non-pending writer for flushing if it has buffered documents. A writer
  /// with no documents is left unchanged.
  pub(crate) fn set_flush_pending<L>(
    &self,
    state: &State,
    inner: Option<&mut Inner<D>>,
    config: &L,
  ) -> Result<()>
  where
    L: LiveIndexWriterConfig,
  {
    let inner = match inner {
      Some(inner) => inner,
      None => &mut *self.inner.lock(),
    };
    debug_assert!(!state.is_flush_pending());
    if state.get_num_docs_in_ram() > 0 {
      // Move the writer's bytes from active to flushing and update the pending count under the
      // same lock.
      state.set_flush_pending()?;
      let bytes = state.get_last_committed_bytes_used();
      inner.flush_bytes += bytes;
      inner.active_bytes -= bytes;
      inner.num_pending += 1;
      debug_assert!(self.assert_memory(inner, config));
    }
    Ok(())
  }
  pub(crate) fn do_on_abort<L>(&self, per_thread: &Arc<DwptWrapper<D>>, config: &L) -> Result<()>
  where
    L: LiveIndexWriterConfig,
  {
    // An abort can race with flush selection, so the selected writer need not have documents
    // left.
    let mut inner = self.inner.lock();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      let dwpt = per_thread.dwpt.lock();
      debug_assert!(self.per_thread_pool.is_registered(per_thread.id()));
      let bytes = dwpt.get_last_committed_bytes_used();
      if dwpt.is_flush_pending() {
        inner.flush_bytes -= bytes;
      } else {
        inner.active_bytes -= bytes;
      };
      debug_assert!(self.assert_memory(&mut inner, config));
      // This aborted writer is stale. Remove it from the pool after updating the stall state.
      Ok(())
    }));

    self.update_stall_state(&mut inner, config)?;
    let checked_out = {
      let dwpt = per_thread.dwpt.lock();
      self.per_thread_pool.checkout(&dwpt)
    };
    debug_assert!(checked_out.is_some());

    unwrap_caught_result!(result)
  }
  /// Call while holding the per-thread writer lock and exclusive access to
  /// the flush control state.
  fn checkout_and_block(
    &self,
    per_thread: &MutexGuard<'_, DocumentsWriterPerThread<D>>,
    inner: &mut Inner<D>,
  ) {
    let id = &per_thread.state.id;
    debug_assert!(self.per_thread_pool.is_registered(id));
    debug_assert!(
      per_thread.is_flush_pending(),
      "can not block non-pending threadstate"
    );
    debug_assert!(inner.full_flush, "can not block if fullFlush == false");
    // A blocked writer leaves the pending count now, even though it cannot flush yet.
    inner.num_pending -= 1;
    match self.per_thread_pool.checkout(per_thread) {
      Some(v) => {
        inner.blocked_flushes.push_back(v);
      },
      None => {
        debug_assert!(false, "should not be here")
      },
    }
  }
  fn check_out_for_flush<L>(
    &self,
    per_thread: &MutexGuard<'_, DocumentsWriterPerThread<D>>,
    inner: &mut Inner<D>, // Exclusive access to the flush control state.
    config: &L,
  ) -> Result<Arc<DwptWrapper<D>>>
  where
    L: LiveIndexWriterConfig,
  {
    debug_assert!(per_thread.is_flush_pending());
    debug_assert!(per_thread.state.is_held_by_current_thread());
    debug_assert!(self.per_thread_pool.is_registered(&per_thread.state.id));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
      || -> Result<Arc<DwptWrapper<D>>> {
        // Check the writer out and adjust the pending count while holding the flush-control
        // lock.
        inner.num_pending -= 1;
        let v = match self.per_thread_pool.checkout(per_thread) {
          Some(v) => {
            self.add_flushing_dwpt(v.clone(), inner);
            v
          },
          None => return Err(LuceneError::illegal_state("DWPT not registered in pool")),
        };
        Ok(v)
      },
    ));
    self.update_stall_state(inner, config)?;
    unwrap_caught_result!(result)
  }
  fn add_flushing_dwpt(&self, per_thread: Arc<DwptWrapper<D>>, inner: &mut Inner<D>) {
    debug_assert!(
      !inner.flushing_writers.contains(&per_thread),
      "DWPT is already flushing"
    );
    // Track this writer until do_after_flush removes its committed byte charge.
    inner.flushing_writers.push(per_thread);
  }
  pub(crate) fn next_pending_flush<L>(
    &self,
    inner: Option<&mut Inner<D>>,
    config: &L,
  ) -> Result<Option<Arc<DwptWrapper<D>>>>
  where
    L: LiveIndexWriterConfig,
  {
    let num_pending;
    let full_flush;
    {
      let inner = if let Some(inner) = inner {
        inner
      } else {
        &mut *self.inner.lock()
      };
      if let Some(dwpt) = inner.flush_queue.pop_front() {
        // Reevaluate stalling before handing the queued writer to the caller.
        self.update_stall_state(inner, config)?;
        return Ok(Some(dwpt));
      }
      full_flush = inner.full_flush;
      num_pending = inner.num_pending;
    }
    // During a full flush the queue already identifies eligible writers. Scanning the pool
    // could pick one from the next generation.
    if num_pending > 0 && !full_flush {
      let dwpts = self.per_thread_pool.iterator();
      for next in &dwpts {
        if next.state.is_flush_pending() && next.try_lock() {
          let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if self.per_thread_pool.is_registered(&next.state.id) {
              let mut inner = self.inner.lock();
              return Ok(Some(self.check_out_for_flush(
                &next.dwpt.lock(),
                &mut inner,
                config,
              )?));
            } else {
              Ok(None)
            }
          }));
          next.unlock()?;
          return unwrap_caught_result!(result);
        }
      }
    }
    Ok(None)
  }

  pub(crate) fn close(&self) {
    let _inner = self.inner.lock();
    // Prevent future stall decisions from blocking producers once closing begins.
    self.closed.store(true, Ordering::SeqCst);
  }

  pub(crate) fn do_on_delete<L>(&self, config: &L) -> Result<()>
  where
    L: LiveIndexWriterConfig,
  {
    let mut inner = self.inner.lock();
    // A global deletion has no per-thread writer to pass to the flush policy.
    config
      .get_flush_policy()
      .on_change(self, &mut inner, None, config)?;
    Ok(())
  }

  /// Returns the RAM charged to buffered updates in the current delete queue.
  /// Frozen packets already pushed to the update stream are excluded.
  pub(crate) fn get_delete_bytes_used(&self) -> Result<i64> {
    self.delete_queue.lock().ram_bytes_used()
  }

  pub(crate) fn num_flushing_dwpt(&self, inner: Option<&Inner<D>>) -> usize {
    let inner = match inner {
      Some(inner) => inner,
      None => &*self.inner.lock(),
    };
    inner.flushing_writers.len()
  }
  pub(crate) fn get_and_reset_apply_all_deletes(&self) -> bool {
    self.flush_deletes.swap(false, Ordering::SeqCst)
  }
  /// Checks the request flag without consuming it. Use [`Self::get_and_reset_apply_all_deletes`]
  /// to claim the request atomically after checking that deletes can be applied.
  pub(crate) fn get_apply_all_deletes(&self) -> bool {
    self.flush_deletes.load(Ordering::SeqCst)
  }

  pub(crate) fn set_apply_all_deletes(&self) {
    self.flush_deletes.store(true, Ordering::SeqCst);
  }

  pub(crate) fn obtain_and_lock(&self, writer: &IndexWriter<D>) -> Result<Arc<DwptWrapper<D>>> {
    loop {
      if self.closed.load(Ordering::SeqCst) {
        return Err(LuceneError::already_closed("flush control is closed"));
      }
      let per_thread = self
        .per_thread_pool
        .get_and_lock(writer, || self.delete_queue.lock().clone())?;
      if Arc::ptr_eq(&per_thread.state.delete_queue, &self.delete_queue.lock()) {
        // While this writer is locked, its queue identity establishes
        // which side of the full-flush boundary it belongs to. A writer
        // using the new queue cannot join the flush of the previous one.
        return Ok(per_thread);
      } else {
        // A full flush advanced the delete queue. Check the marking phase before unlocking,
        // since the flush can progress as soon as we release this stale writer. Then retry with
        // another writer.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
          #[cfg(debug_assertions)]
          {
            let inner = self.inner.lock();
            debug_assert!(
              inner.full_flush && !inner.full_flush_mark_done,
              "found a stale DWPT but full flush mark phase is already done fullFlush: {} markDone: {}",
              inner.full_flush,
              inner.full_flush_mark_done
            );
          }
        }));
        per_thread.unlock()?;
        resume_caught_panic!(result);
      }
    }
  }
  pub(crate) fn mark_for_full_flush<FN, L>(
    &self,
    documents_writer: &DocumentsWriter<D, FN>,
    guard: &MutexGuard<'_, ()>,
    config: &L,
  ) -> Result<i64>
  where
    FN: FlushNotifications,
    L: LiveIndexWriterConfig,
  {
    let flushing_queue;
    let seq_no = {
      let mut inner = self.inner.lock();
      debug_assert!(
        !inner.full_flush,
        "called mark_for_full_flush while already in full flush"
      );
      debug_assert!(
        !inner.full_flush_mark_done,
        "fullFlushMarkDone is already true"
      );

      inner.full_flush = true;
      flushing_queue = self.delete_queue.lock().clone();
      // Switch to a new delete queue. Writers created after the switch use that queue.
      self.per_thread_pool.lock_new_writers();
      // Block writer creation only while counting registered writers and switching
      // queues, so the reserved sequence range cannot be too small.

      let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
        let size = self.per_thread_pool.size();
        // Reserve room for one in-flight operation per registered writer. Some sequence
        // numbers in this range may never be used.
        documents_writer.reset_delete_queue(guard, size.try_convert()?)
      }));
      self.per_thread_pool.unlock_new_writers();
      unwrap_caught_result!(result)
    }?;

    let mut full_flush_buffer = smallvec::SmallVec::<_, 4>::new();
    let dwpts = {
      self
        .per_thread_pool
        .filter_and_lock(|v| Arc::ptr_eq(&v.state.delete_queue, &flushing_queue))?
    };

    for dwpt in dwpts {
      let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
        let next = dwpt.dwpt.lock();
        if next.get_num_docs_in_ram() > 0 {
          let flushing_dwpt = {
            let mut inner = self.inner.lock();
            if !next.is_flush_pending() {
              self.set_flush_pending(&next.state, Some(&mut inner), config)?;
            }
            self.check_out_for_flush(&next, &mut inner, config)?
          };
          debug_assert!(Arc::ptr_eq(&dwpt, &flushing_dwpt));
          full_flush_buffer.push(flushing_dwpt);
        } else {
          // A writer can be registered before its first document is added. Remove such
          // a writer from the retiring generation without scheduling an empty flush.
          let checked_out = self.per_thread_pool.checkout(&next);
          debug_assert!(checked_out.is_some());
        }
        Ok(())
      }));
      dwpt.unlock()?;
      unwrap_caught_result!(result)?;
    }

    {
      // Indexing continues during full-flush marking. Move writers from the old
      // delete queue that became blocked meanwhile into the ready flush queue.
      let delete_queue = self.delete_queue.lock().clone();
      let mut inner = self.inner.lock();
      self.prune_blocked_queue(&flushing_queue, &mut inner);
      debug_assert!(self.assert_blocked_flushes(&inner, &delete_queue));
      inner.flush_queue.extend(full_flush_buffer);
      self.update_stall_state(&mut inner, config)?;
      inner.full_flush_mark_done = true;
    }

    // All writers attached to the old delete queue must have left the active pool by now. Only
    // writers using the new queue may remain.
    debug_assert!(self.assert_active_delete_queue());
    debug_assert!(flushing_queue.get_last_sequence_number() <= flushing_queue.get_max_seq_no());

    Ok(seq_no)
  }
  pub(crate) fn assert_active_delete_queue(&self) -> bool {
    let queue = self.delete_queue.lock().clone();
    let dwpts = self.per_thread_pool.iterator();
    for next in &dwpts {
      debug_assert!(
        Arc::ptr_eq(&next.state.delete_queue, &queue),
        "{}",
        format!(
          "num_docs: {}, next_queue_gen: {}, dwpt_queue_gen: {}",
          next.state.num_docs_in_ram.load(Relaxed),
          queue.generation,
          next.state.delete_queue.generation
        )
      );
    }
    true
  }

  /// Move blocked writers that share `flushing_queue` into the flush queue.
  /// Compare delete queues by identity and leave writers from other queues
  /// blocked in their original order.
  fn prune_blocked_queue(
    &self,
    flushing_queue: &Arc<DocumentsWriterDeleteQueue>,
    inner: &mut Inner<D>, // Exclusive access to the flush control state.
  ) {
    let num_blocked = inner.blocked_flushes.len();
    for _ in 0..num_blocked {
      if let Some(dwpt) = inner.blocked_flushes.pop_front() {
        if Arc::ptr_eq(&dwpt.state.delete_queue, flushing_queue) {
          // Blocking already removed this writer from the pending count.
          self.add_flushing_dwpt(dwpt.clone(), inner);
          inner.flush_queue.push_back(dwpt);
        } else {
          inner.blocked_flushes.push_back(dwpt);
        }
      }
    }
  }
  pub(crate) fn finish_full_flush<L>(&self, config: &L) -> Result<()>
  where
    L: LiveIndexWriterConfig,
  {
    let delete_queue = self.delete_queue.lock().clone();
    let mut inner = self.inner.lock();
    debug_assert!(inner.full_flush);
    debug_assert!(inner.flush_queue.is_empty());
    debug_assert!(
      inner.flushing_writers.is_empty(),
      "flushing_writers must be empty"
    );

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      if !inner.blocked_flushes.is_empty() {
        debug_assert!(self.assert_blocked_flushes(&inner, &delete_queue));
        self.prune_blocked_queue(&delete_queue, &mut inner);
        debug_assert!(
          inner.blocked_flushes.is_empty(),
          "blocked_flushes must be empty after pruning"
        );
      }
      Ok(())
    }));

    inner.full_flush_mark_done = false;
    inner.full_flush = false;
    self.update_stall_state(&mut inner, config)?;
    unwrap_caught_result!(result)
  }
  pub(crate) fn assert_blocked_flushes(
    &self,
    inner: &Inner<D>,
    flushing_queue: &Arc<DocumentsWriterDeleteQueue>,
  ) -> bool {
    for blocked in inner.blocked_flushes.iter() {
      debug_assert!(Arc::ptr_eq(&blocked.state.delete_queue, flushing_queue));
    }
    true
  }
  pub(crate) fn abort_full_flushes<FN, L>(
    &self,
    documents_writer: &DocumentsWriter<D, FN>,
    config: &L,
  ) -> Result<()>
  where
    FN: FlushNotifications,
    L: LiveIndexWriterConfig,
  {
    let mut inner = self.inner.lock();

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      self.abort_pending_flushes(Some(&mut inner), config, documents_writer)
    }));

    inner.full_flush_mark_done = false;
    inner.full_flush = false;

    unwrap_caught_result!(result)
  }

  pub(crate) fn abort_pending_flushes<FN, L>(
    &self,
    inner: Option<&mut Inner<D>>,
    config: &L,
    documents_writer: &DocumentsWriter<D, FN>,
  ) -> Result<()>
  where
    FN: FlushNotifications,
    L: LiveIndexWriterConfig,
  {
    let inner = match inner {
      Some(inner) => inner,
      None => &mut *self.inner.lock(),
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      let flush_queue = std::mem::take(&mut inner.flush_queue);

      // Abort pending writers and run the usual flush accounting even when an abort fails.
      for dwpt_wrapper in flush_queue {
        let abort_result =
          std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
            let num_docs_in_ram = {
              let dwpt = dwpt_wrapper.dwpt.lock();
              dwpt.get_num_docs_in_ram()
            };
            documents_writer.subtract_flushed_num_docs(num_docs_in_ram);
            dwpt_wrapper.dwpt.lock().abort()?;
            Ok(())
          }));

        self.do_after_flush(Some(inner), &dwpt_wrapper, config)?;
        resume_caught_panic!(abort_result);
      }

      let blocked_flushes = std::mem::take(&mut inner.blocked_flushes);

      // Blocked writers also need cleanup, even though they never reached the flush queue.
      for dwpt_wrapper in blocked_flushes {
        let abort_result =
          std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
            // Register the blocked writer so do_after_flush can release its flush byte charge.
            self.add_flushing_dwpt(dwpt_wrapper.clone(), inner);
            let num_docs_in_ram = {
              let dwpt = dwpt_wrapper.dwpt.lock();
              dwpt.get_num_docs_in_ram()
            };
            documents_writer.subtract_flushed_num_docs(num_docs_in_ram);
            dwpt_wrapper.dwpt.lock().abort()?;
            Ok(())
          }));
        self.do_after_flush(Some(inner), &dwpt_wrapper, config)?;
        resume_caught_panic!(abort_result);
      }

      Ok(())
    }));

    inner.flush_queue.clear();
    inner.blocked_flushes.clear();

    self.update_stall_state(inner, config)?;

    unwrap_caught_result!(result)
  }

  /// Returns `true` if a full flush is currently running
  pub(crate) fn is_full_flush(&self) -> bool {
    let inner = self.inner.lock();
    inner.full_flush
  }

  /// Returns the number of checked-out writers waiting in the ready queue.
  pub(crate) fn num_queued_flushes(&self) -> usize {
    let inner = self.inner.lock();
    inner.flush_queue.len()
  }

  /// Returns the number of writers checked out during a full flush that are still
  /// waiting for their delete queue to become eligible.
  pub(crate) fn num_blocked_flushes(&self, inner: Option<&Inner<D>>) -> usize {
    let inner = match inner {
      Some(inner) => inner,
      None => &*self.inner.lock(),
    };
    inner.blocked_flushes.len()
  }

  /// Waits for a notification or timeout if the memory-based stall flag is set.
  /// The caller rechecks whether it can help with outstanding flush work.
  pub(crate) fn wait_if_stalled(&self) {
    self.stall_control.wait_if_stalled();
  }

  /// Returns the current stall flag, independently of how many threads are waiting.
  pub(crate) fn any_stalled_threads(&self) -> bool {
    self.stall_control.any_stalled_threads()
  }
  pub(crate) fn find_largest_non_pending_writer(
    &self,
    inner: Option<&Inner<D>>,
  ) -> Result<Option<Arc<DwptWrapper<D>>>> {
    let _inner = match inner {
      Some(inner) => inner,
      None => &*self.inner.lock(),
    };
    let mut max_ram_using_writer: Option<Arc<DwptWrapper<D>>> = None;
    // Allow a nonempty writer to win even if its committed byte count is still zero.
    let mut max_ram_so_far: i64 = -1;
    let mut count = 0;

    for next in self.per_thread_pool.iterator() {
      if !next.state.is_flush_pending() && next.state.get_num_docs_in_ram() > 0 {
        let next_ram = next.state.get_last_committed_bytes_used();

        if self.info_stream.is_enabled("FP") {
          self.info_stream.message(
            "FP",
            &format!(
              "thread state has {} bytes; docInRAM={}",
              next_ram,
              next.state.get_num_docs_in_ram()
            ),
          )?;
        }

        count += 1;
        if next_ram > max_ram_so_far {
          max_ram_so_far = next_ram;
          max_ram_using_writer = Some(next);
        }
      }
    }

    if self.info_stream.is_enabled("FP") {
      self.info_stream.message(
        "FP",
        &format!("{} in-use non-flushing threads states", count),
      )?;
    }

    Ok(max_ram_using_writer)
  }

  /// Attempts to check out the non-pending writer with the most committed bytes.
  /// Selection can race with removal. During a full flush only eligible queued work
  /// can be returned, so the result may be another writer or `None`.
  pub(crate) fn checkout_largest_non_pending_writer<L>(
    &self,
    config: &L,
  ) -> Result<Option<Arc<DwptWrapper<D>>>>
  where
    L: LiveIndexWriterConfig,
  {
    if let Some(largest_non_pending_writer) = self.find_largest_non_pending_writer(None)? {
      // Lock the chosen writer directly for checkout, bypassing the pool's free queue. It may
      // have left the pool since selection, so recheck registration.
      largest_non_pending_writer.lock();
      let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let per_thread = largest_non_pending_writer.dwpt.lock();
        if self.per_thread_pool.is_registered(&per_thread.state.id) {
          let mut inner = self.inner.lock();
          let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mark_pending = !per_thread.is_flush_pending();
            self.checkout(&mut inner, &per_thread, mark_pending, config)
          }));
          self.update_stall_state(&mut inner, config)?;
          unwrap_caught_result!(result)
        } else {
          Ok(None)
        }
      }));
      largest_non_pending_writer.unlock()?;
      return unwrap_caught_result!(result);
    }
    Ok(None)
  }

  #[cfg(test)]
  pub(crate) fn get_peak_active_bytes(&self) -> i64 {
    let inner = self.inner.lock();
    inner.peak_active_bytes
  }

  #[cfg(test)]
  pub(crate) fn get_peak_net_bytes(&self) -> i64 {
    let inner = self.inner.lock();
    inner.peak_net_bytes
  }

  #[cfg(test)]
  pub(crate) fn was_stalled(&self) -> bool {
    self.stall_control.was_stalled()
  }

  #[cfg(test)]
  pub(crate) fn has_blocked(&self) -> bool {
    self.stall_control.has_blocked()
  }
}
impl<D> Drop for DocumentsWriterFlushControl<D>
where
  D: Directory,
{
  fn drop(&mut self) {
    self.close()
  }
}
impl<D> fmt::Display for DocumentsWriterFlushControl<D>
where
  D: Directory,
{
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let inner = self.inner.lock();
    let active = inner.active_bytes;
    let flush = inner.flush_bytes;
    write!(
      f,
      "{} [activeBytes={active}, flushBytes={flush}]",
      std::any::type_name::<Self>()
    )
  }
}
