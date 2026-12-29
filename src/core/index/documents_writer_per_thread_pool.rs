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
use crate::core::index::documents_writer_delete_queue::DocumentsWriterDeleteQueue;
use crate::core::index::documents_writer_per_thread::{DocumentsWriterPerThread, State};
use crate::core::index::field_infos::Builder;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::lockable_concurrent_approximate_priority_queue::{
  Lock, LockableConcurrentApproximatePriorityQueue,
};
use crate::core::store::directory::Directory;
use crate::core::util::accountable::Accountable;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use parking_lot::{Condvar, Mutex, MutexGuard};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// [`DocumentsWriterPerThreadPool`] controls [`DocumentsWriterPerThread`] instances and their thread assignments during indexing.
/// Each [`DocumentsWriterPerThread`] is obtained from the pool and exclusively used for indexing a single document or list of documents by the obtaining thread.
/// Each indexing thread must obtain such a [`DocumentsWriterPerThread`] to make progress. Depending on the [`DocumentsWriterPerThreadPool`] implementation, [`DocumentsWriterPerThread`]
/// assignments might differ from document to document.
///
/// Once a [`DocumentsWriterPerThread`] is selected for flush, it will be checked out of the thread pool and won’t be reused for indexing. See [`checkout`](DocumentsWriterPerThreadPool::checkout)
pub(crate) struct DocumentsWriterPerThreadPool<D>
where
  D: Directory,
{
  pub(crate) inner: Mutex<Inner<D>>,
  free_list: LockableConcurrentApproximatePriorityQueue<Arc<DwptWrapper<D>>>,
  pausing: Condvar,
  closed: AtomicBool,
}
pub(crate) struct Inner<D>
where
  D: Directory,
{
  pub(crate) dwpts: HashMap<Arc<str>, Arc<DwptWrapper<D>>>,
  taken_writer_permits: i32,
  // Rust has no Thread.State.WAITING; tests inspect this under inner's mutex after wait releases it.
  #[cfg(test)]
  pub(crate) waiting_new_writers: usize,
}

impl<D> DocumentsWriterPerThreadPool<D>
where
  D: Directory,
{
  pub fn new() -> Result<Self> {
    let inner = Mutex::new(Inner {
      dwpts: HashMap::new(),
      taken_writer_permits: 0,
      #[cfg(test)]
      waiting_new_writers: 0,
    });
    Ok(Self {
      inner,
      free_list: LockableConcurrentApproximatePriorityQueue::new()?,
      pausing: Condvar::new(),
      closed: AtomicBool::new(false),
    })
  }
  /// Returns the active number of [`DocumentsWriterPerThread`] instances.
  pub(crate) fn size(&self) -> usize {
    let inner = self.inner.lock();
    inner.dwpts.len()
  }

  pub(crate) fn lock_new_writers(&self) {
    // this is similar to a semaphore - we need to acquire all permits ie. taken_writer_permits must
    // be == 0
    // A call to `lock_new_writers` must be followed by `unlock_new_writers` or we will
    // deadlock at some
    // point
    let mut inner = self.inner.lock();
    debug_assert!(inner.taken_writer_permits >= 0);
    inner.taken_writer_permits += 1;
  }
  pub(crate) fn unlock_new_writers(&self) {
    let mut inner = self.inner.lock();
    debug_assert!(inner.taken_writer_permits > 0);
    inner.taken_writer_permits -= 1;

    if inner.taken_writer_permits == 0 {
      self.pausing.notify_all();
    }
  }
  pub(crate) fn new_dwpt(
    index_writer: &IndexWriter<D>,
    delete_queue: Arc<DocumentsWriterDeleteQueue>,
  ) -> Result<Arc<DwptWrapper<D>>> {
    let infos = Builder::new(index_writer.global_field_number_map.clone());
    let dwpt = DocumentsWriterPerThread::new(
      index_writer.get_index_major_version_created(),
      index_writer.new_segment_name(None),
      index_writer.directory_orig.clone(),
      index_writer.directory.clone(),
      index_writer.get_config()?,
      delete_queue,
      infos,
      index_writer.pending_num_docs.clone(),
      index_writer.enable_test_points,
    )?;
    Ok(Arc::new(DwptWrapper::new(dwpt)))
  }
  /// Returns a new already locked [`DocumentsWriterPerThread`]
  pub(crate) fn new_writer<F>(
    &self,
    writer: &IndexWriter<D>,
    delete_queue_supplier: F,
  ) -> Result<Arc<DwptWrapper<D>>>
  where
    F: FnOnce() -> Arc<DocumentsWriterDeleteQueue>,
  {
    let mut inner = self.inner.lock();
    debug_assert!(inner.taken_writer_permits >= 0);
    // Wait until all permits have been returned before creating another writer.
    while inner.taken_writer_permits > 0 {
      #[cfg(test)]
      {
        inner.waiting_new_writers += 1;
      }
      self.pausing.wait(&mut inner);
      #[cfg(test)]
      {
        inner.waiting_new_writers -= 1;
      }
    }
    // we must check if we are closed since this might happen while we are waiting for the writer
    // permit
    // and if we miss that we might release a new DWPT even though the pool is closed. Yet, that
    // wouldn't be the
    // end of the world it's violating the contract that we don't release any new DWPT after this
    // pool is closed
    self.ensure_open()?;
    let delete_queue = delete_queue_supplier();
    let dwpt = Self::new_dwpt(writer, delete_queue)?;
    // Lock the new writer before making it available to other threads.
    dwpt.lock();

    inner.dwpts.insert(Arc::clone(&dwpt.state.id), dwpt.clone());
    Ok(dwpt)
  }
  /// This method is used by `DocumentsWriter`/`FlushControl` to obtain a DWPT to do an indexing
  /// operation (add/updateDocument).
  pub(crate) fn get_and_lock<F>(
    &self,
    writer: &IndexWriter<D>,
    delete_queue_supplier: F,
  ) -> Result<Arc<DwptWrapper<D>>>
  where
    F: FnOnce() -> Arc<DocumentsWriterDeleteQueue>,
  {
    self.ensure_open()?;

    if let Some(dwpt) = self.free_list.lock_and_poll() {
      return Ok(dwpt);
    }
    // `new_writer` adds the DWPT to `dwpts`. It enters `free_list` only after
    // `DocumentsWriter` has indexed a
    // document into this DWPT and then gives it back to the pool by calling
    // `marks_as_free_and_unlock`.
    self.new_writer(writer, delete_queue_supplier)
  }

  fn ensure_open(&self) -> Result<()> {
    if self.closed.load(Ordering::SeqCst) {
      return Err(LuceneError::already_closed("DWPTPool is already closed"));
    }
    Ok(())
  }

  pub(crate) fn contains(&self, state_id: &str) -> bool {
    let inner = self.inner.lock();
    inner.dwpts.contains_key(state_id)
  }
  pub(crate) fn mark_as_free_and_unlock(&self, wrap_dwpt: Arc<DwptWrapper<D>>) -> Result<()> {
    let ram_bytes_used = expect_invariant!(
      wrap_dwpt.dwpt.lock().ram_bytes_used(),
      "DocumentsWriterPerThread RAM accounting mirrors Java Accountable and is infallible"
    );

    debug_assert!(
      !wrap_dwpt.state.is_flush_pending()
        && !wrap_dwpt.state.is_aborted()
        && !wrap_dwpt.state.is_queue_advanced(),
      "DWPT has pending flush: {}, aborted={}, queueAdvanced={}",
      wrap_dwpt.state.is_flush_pending(),
      wrap_dwpt.state.is_aborted(),
      wrap_dwpt.state.is_queue_advanced()
    );

    debug_assert!(
      self.contains(&wrap_dwpt.state.id),
      "Tried to add a DWPT back to the pool but the pool doesn't know about this DWPT"
    );
    // TODO: Consider balancing document, delete and DocValues update counts as well as RAM
    // usage to keep parallel flush workloads comparable.
    self.free_list.add_and_unlock(wrap_dwpt, ram_bytes_used)
  }
  pub(crate) fn iterator(&self) -> smallvec::SmallVec<Arc<DwptWrapper<D>>, 4> {
    let inner = self.inner.lock();
    // The pool is small. Copy its handles under lock and let callers iterate the snapshot
    // without holding the pool lock.
    let mut snapshot = smallvec::SmallVec::with_capacity(inner.dwpts.len());
    snapshot.extend(inner.dwpts.values().cloned());
    snapshot
  }

  /// Filters all `DocumentsWriterPerThread`s that the given predicate applies to and that can be checked out of the pool via [`checkout`](Self::checkout).
  /// All returned DWPTs are already locked, and [`is_registered`](Self::is_registered) will return `true` for each one.
  pub(crate) fn filter_and_lock<F1>(
    &self,
    predicate: F1,
  ) -> Result<smallvec::SmallVec<Arc<DwptWrapper<D>>, 4>>
  where
    F1: Fn(&Arc<DwptWrapper<D>>) -> bool,
  {
    let cloned_dwpt = self.iterator();
    let mut list = smallvec::SmallVec::new();
    for state in cloned_dwpt {
      if predicate(&state) {
        state.lock();
        if self.is_registered_with_state(&state.state.id, None) {
          list.push(state);
        } else {
          // Another thread checked this writer out between the snapshot and lock acquisition.
          state.state.unlock()?;
        }
      }
    }
    Ok(list)
  }
  /// Removes the given DWPT from the pool unless it has already been removed.
  ///
  /// # Returns
  ///
  /// `true` if the DWPT was removed; `false` otherwise.
  pub(crate) fn checkout(
    &self,
    per_thread: &MutexGuard<'_, DocumentsWriterPerThread<D>>,
  ) -> Option<Arc<DwptWrapper<D>>> {
    // Holding the writer lock prevents a concurrent checkout of the same writer.
    debug_assert!(per_thread.state.is_held_by_current_thread());
    let mut inner = self.inner.lock();
    match inner.dwpts.remove(&per_thread.state.id) {
      Some(v) => {
        self.free_list.remove(&per_thread.state.id);
        Some(v)
      },
      None => {
        debug_assert!(!self.free_list.contains(&per_thread.state.id));
        None
      },
    }
  }
  ///  Returns `true` if this DWPT is still part of the pool
  pub(crate) fn is_registered(&self, per_thread: &str) -> bool {
    let inner = self.inner.lock();
    self.is_registered_with_state(per_thread, Some(&inner))
  }
  fn is_registered_with_state(&self, per_thread: &str, state: Option<&Inner<D>>) -> bool {
    let state = match state {
      Some(s) => s,
      None => &*self.inner.lock(),
    };
    state.dwpts.contains_key(per_thread)
  }
}

impl<D> CloseableRef for DocumentsWriterPerThreadPool<D>
where
  D: Directory,
{
  fn close(&self) -> Result<()> {
    let _inner = self.inner.lock();
    self.closed.store(true, Ordering::SeqCst);
    Ok(())
  }
}

pub struct DwptWrapper<D>
where
  D: Directory,
{
  pub(crate) dwpt: Mutex<DocumentsWriterPerThread<D>>,
  pub(crate) state: Arc<State>,
}
impl<D> DwptWrapper<D>
where
  D: Directory,
{
  pub(crate) fn new(dwpt: DocumentsWriterPerThread<D>) -> Self {
    let state = dwpt.state.clone();
    Self {
      dwpt: Mutex::new(dwpt),
      state,
    }
  }
}

impl<D> Lock for Arc<DwptWrapper<D>>
where
  D: Directory,
{
  fn lock(&self) {
    self.state.lock()
  }

  fn try_lock(&self) -> bool {
    self.state.try_lock()
  }

  fn unlock(&self) -> Result<()> {
    self.state.unlock()
  }
}
impl<D> IdentityId for Arc<DwptWrapper<D>>
where
  D: Directory,
{
  fn id(&self) -> &str {
    &self.state.id
  }
}
impl<D> PartialEq for DwptWrapper<D>
where
  D: Directory,
{
  fn eq(&self, other: &Self) -> bool {
    self.state.id == other.state.id
  }
}
