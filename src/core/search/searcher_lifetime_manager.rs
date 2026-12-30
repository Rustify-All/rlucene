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
use crate::core::index::directory_reader::DirectoryReader;
use crate::core::index::index_reader::{
  IndexReader, IndexReaderContextKind, IndexReaderContextType,
};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::io_utils::IOUtils;
use parking_lot::{ReentrantMutex, RwLock};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

type SearcherMap<DR, SIM> = HashMap<i64, Arc<SearcherTracker<DR, SIM>>>;

type ManagedSearcher<
  DR,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> = IndexSearcher<IndexReaderContextType<Arc<DR>>, SIM>;

struct SearcherTracker<
  DR,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: Similarity,
  DR: DirectoryReader<DirectoryReader = DR> + 'static,
  DR::ContextKind: IndexReaderContextKind<Arc<DR>>,
  IndexReaderContextType<Arc<DR>>: 'static,
{
  searcher: Arc<ManagedSearcher<DR, SIM>>,
  record_time: Instant,
  version: i64,
}

impl<DR, SIM> SearcherTracker<DR, SIM>
where
  SIM: Similarity,
  DR: DirectoryReader<DirectoryReader = DR> + 'static,
  DR::ContextKind: IndexReaderContextKind<Arc<DR>>,
  IndexReaderContextType<Arc<DR>>: 'static,
{
  fn new(searcher: Arc<ManagedSearcher<DR, SIM>>) -> Result<Self> {
    let version = searcher.get_index_reader().get_version()?;
    searcher.get_index_reader().inc_ref()?;
    // Use a monotonic clock to reduce the risk from wall-clock shifts.
    let record_time = Instant::now();
    Ok(Self {
      searcher,
      record_time,
      version,
    })
  }

  fn close(&self) -> Result<()> {
    // Published trackers are removed and closed under the manager's operation lock. A tracker
    // rejected by record has never been published and is still exclusively owned by that call.
    self.searcher.get_index_reader().dec_ref()
  }
}

/// Retains [`IndexSearcher`] instances by reader version until [`Self::prune`] or
/// [`Self::close`] releases their reader references. Call `prune` periodically to
/// expire older searchers. Keeping more readers open costs file handles and RAM,
/// though readers reopened from a [`DirectoryReader`] usually share most segments.
///
/// This API is experimental.
pub struct SearcherLifetimeManager<
  DR,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: Similarity,
  DR: DirectoryReader<DirectoryReader = DR> + 'static,
  DR::ContextKind: IndexReaderContextKind<Arc<DR>>,
  IndexReaderContextType<Arc<DR>>: 'static,
{
  closed: AtomicBool,
  searchers: RwLock<SearcherMap<DR, SIM>>,
  operation_lock: ReentrantMutex<()>,
}

impl<DR, SIM> Default for SearcherLifetimeManager<DR, SIM>
where
  SIM: Similarity,
  DR: DirectoryReader<DirectoryReader = DR> + 'static,
  DR::ContextKind: IndexReaderContextKind<Arc<DR>>,
  IndexReaderContextType<Arc<DR>>: 'static,
{
  fn default() -> Self {
    Self::new()
  }
}

impl<DR, SIM> SearcherLifetimeManager<DR, SIM>
where
  SIM: Similarity,
  DR: DirectoryReader<DirectoryReader = DR> + 'static,
  DR::ContextKind: IndexReaderContextKind<Arc<DR>>,
  IndexReaderContextType<Arc<DR>>: 'static,
{
  pub fn new() -> Self {
    Self {
      closed: AtomicBool::new(false),
      // TODO: A set of trackers that supports lookup by version could replace this map.
      searchers: RwLock::new(HashMap::new()),
      operation_lock: ReentrantMutex::new(()),
    }
  }

  fn ensure_open(&self) -> Result<()> {
    if self.closed.load(Ordering::SeqCst) {
      return Err(LuceneError::already_closed(
        "this SearcherLifetimeManager instance is closed",
      ));
    }
    Ok(())
  }

  /// Records a searcher and returns its reader version as the token for
  /// [`Self::acquire`]. Recording the same searcher again leaves its timestamp
  /// unchanged. If the initial lookup finds the version already registered to
  /// a different searcher allocation, this call returns an argument error.
  pub fn record(&self, searcher: &Arc<ManagedSearcher<DR, SIM>>) -> Result<i64> {
    self.ensure_open()?;
    // TODO: Consider private IDs to isolate searcher tracking from reader version errors.
    let version = searcher.get_index_reader().get_version()?;
    if let Some(tracker) = self.searchers.read().get(&version) {
      if !Arc::ptr_eq(&tracker.searcher, searcher) {
        return Err(LuceneError::illegal_argument(format!(
          "the provided searcher has the same underlying reader version yet the searcher instance differs from before (new={:p} vs old={:p})",
          Arc::as_ptr(searcher),
          Arc::as_ptr(&tracker.searcher)
        )));
      }
    } else {
      let tracker = SearcherTracker::new(searcher.clone())?;
      let losing_tracker = {
        let mut searchers = self.searchers.write();
        match searchers.entry(version) {
          Entry::Occupied(entry) => Some((tracker, Arc::clone(entry.get()))),
          Entry::Vacant(entry) => {
            entry.insert(Arc::new(tracker));
            None
          },
        }
      };
      if let Some((tracker, _existing)) = losing_tracker {
        // Another thread won the race. Undo the reference increment from `SearcherTracker::new`.
        // Keep the existing tracker alive through this close, outside the map lock.
        tracker.close()?;
      }
    }
    Ok(version)
  }

  /// Returns a recorded searcher if the version is still present and its reader
  /// reference can be incremented. Returns `None` otherwise. A closed manager
  /// returns an error. Pair each successful acquisition with one [`Self::release`],
  /// including on error paths.
  pub fn acquire(&self, version: i64) -> Result<Option<Arc<ManagedSearcher<DR, SIM>>>> {
    self.ensure_open()?;
    let searcher = self
      .searchers
      .read()
      .get(&version)
      .map(|tracker| Arc::clone(&tracker.searcher));
    if let Some(searcher) = searcher
      && searcher.get_index_reader().try_inc_ref()
    {
      return Ok(Some(searcher));
    }
    Ok(None)
  }

  /// Releases a searcher previously obtained from [`acquire`](Self::acquire).
  ///
  /// It is safe to call this after [`close`](Self::close).
  pub fn release(&self, searcher: Arc<ManagedSearcher<DR, SIM>>) -> Result<()> {
    searcher.get_index_reader().dec_ref()
  }

  /// Calls the provided [`Pruner`] on entries in newest-to-oldest order.
  ///
  /// This should be called periodically, ideally from the same background thread that opens new
  /// searchers.
  pub fn prune<P>(&self, pruner: &P) -> Result<()>
  where
    P: Pruner<DR>,
  {
    let _operation_lock = self.operation_lock.lock();
    // Take a stable snapshot while holding the map's read lock.
    let mut trackers: Vec<_> = self.searchers.read().values().cloned().collect();
    // Newer searchers sort before older searchers.
    trackers.sort_unstable_by_key(|tracker| Reverse(tracker.record_time));
    let mut last_record_time = None;
    let now = Instant::now();
    for tracker in trackers {
      // The newest searcher is still current, so its age is zero. An older searcher ceased to be
      // current when the next newer one was recorded.
      let age_sec = last_record_time
        .map(|record_time| now.duration_since(record_time).as_secs_f64())
        .unwrap_or(0.0);
      if pruner.do_prune(age_sec, tracker.searcher.as_ref()) {
        self.searchers.write().remove(&tracker.version);
        tracker.close()?;
      }
      last_record_time = Some(tracker.record_time);
    }
    Ok(())
  }

  /// Closes this manager to future searching. Searches already in progress are unaffected and
  /// should still call [`release`](Self::release) when finished.
  ///
  /// No other thread should call [`record`](Self::record) while this method runs.
  pub fn close(&self) -> Result<()> {
    let _operation_lock = self.operation_lock.lock();
    self.closed.store(true, Ordering::SeqCst);
    // Take the whole map before closing its trackers. A second close must
    // not decrement their reader references again.
    let to_close = std::mem::take(&mut *self.searchers.write());

    IOUtils::close_with(to_close.values(), |tracker| tracker.close())?;

    // A concurrent record that got past ensure_open may have inserted a new
    // tracker after the map was taken. Report it if still present.
    if !self.searchers.read().is_empty() {
      return Err(LuceneError::illegal_state(
        "another thread called record while this SearcherLifetimeManager instance was being closed; not all searchers were closed",
      ));
    }
    Ok(())
  }
}

/// Decides whether a searcher should be removed by [`SearcherLifetimeManager::prune`].
pub trait Pruner<DR>
where
  DR: DirectoryReader<DirectoryReader = DR> + 'static,
  DR::ContextKind: IndexReaderContextKind<Arc<DR>>,
  IndexReaderContextType<Arc<DR>>: 'static,
{
  /// Returns `true` if this searcher should be removed.
  ///
  /// `age_sec` is how much time has passed since this searcher was the current live searcher.
  fn do_prune<SIM>(&self, age_sec: f64, searcher: &ManagedSearcher<DR, SIM>) -> bool
  where
    SIM: Similarity;
}

/// Prunes a searcher when the time since its immediate successor was recorded
/// strictly exceeds the limit in seconds. The newest searcher has age zero.
pub struct PruneByAge {
  max_age_sec: f64,
}

impl PruneByAge {
  pub fn new(max_age_sec: f64) -> Result<Self> {
    if max_age_sec < 0.0 {
      return Err(LuceneError::illegal_argument(format!(
        "maxAgeSec must be > 0 (got {max_age_sec})"
      )));
    }
    Ok(Self { max_age_sec })
  }
}

impl<DR> Pruner<DR> for PruneByAge
where
  DR: DirectoryReader<DirectoryReader = DR> + 'static,
  DR::ContextKind: IndexReaderContextKind<Arc<DR>>,
  IndexReaderContextType<Arc<DR>>: 'static,
{
  fn do_prune<SIM>(&self, age_sec: f64, _searcher: &ManagedSearcher<DR, SIM>) -> bool
  where
    SIM: Similarity,
  {
    age_sec > self.max_age_sec
  }
}

impl<DR, SIM> Closeable for SearcherLifetimeManager<DR, SIM>
where
  SIM: Similarity,
  DR: DirectoryReader<DirectoryReader = DR> + 'static,
  DR::ContextKind: IndexReaderContextKind<Arc<DR>>,
  IndexReaderContextType<Arc<DR>>: 'static,
{
  fn close(&mut self) -> Result<()> {
    SearcherLifetimeManager::close(self)
  }
}

impl<DR, SIM> CloseableRef for SearcherLifetimeManager<DR, SIM>
where
  SIM: Similarity,
  DR: DirectoryReader<DirectoryReader = DR> + 'static,
  DR::ContextKind: IndexReaderContextKind<Arc<DR>>,
  IndexReaderContextType<Arc<DR>>: 'static,
{
  fn close(&self) -> Result<()> {
    SearcherLifetimeManager::close(self)
  }
}
