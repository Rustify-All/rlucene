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
use crate::core::index::composite_reader::CompositeReader;
use crate::core::index::composite_reader_context::{CompositeReaderContext, create};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::stored_fields::StoredFields;
use crate::core::index::term::Term;
use crate::core::index::term_vectors::TermVectors;
use crate::core::util::IOUtils;
use crate::core::util::accountable::Accountable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use parking_lot::{Mutex, ReentrantMutex};
use std::fmt::Display;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Weak};

/// A point-in-time view of an index. Changes made through an
/// [`IndexWriter`](crate::core::index::index_writer::IndexWriter) become visible
/// through a new reader. Open an on-disk commit with
/// [`directory_reader::open`](crate::core::index::directory_reader::open), or use
/// [`open_from_writer`](crate::core::index::directory_reader::open_from_writer)
/// for a near-real-time view of an in-process writer. To refresh, use
/// [`open_if_changed`](crate::core::index::directory_reader::open_if_changed)
/// so unchanged resources can be shared.
///
/// Search operates on two kinds of readers.
///
/// - A [`LeafReader`] provides direct access to terms, postings, doc values,
///   stored fields and term vectors.
/// - A [`CompositeReader`], such as a
///   [`DirectoryReader`](crate::core::index::directory_reader::DirectoryReader),
///   combines sub-readers. It can retrieve stored fields and term vectors
///   and aggregate statistics. Access postings through its leaves, reachable
///   via the reader context or [`CompositeReader::get_sequential_sub_readers`].
///
/// Document IDs are nonnegative and local to a reader. They may change when
/// an index is updated or merged. Do not persist them as document identifiers.
///
/// Multiple threads can call shared methods concurrently when the concrete
/// reader is `Sync`. Use a separate application lock for any additional
/// coordination, independent of reader internals.
pub trait IndexReader: Display {
  type TermVectors: TermVectors;

  /// Returns a [`TermVectors`] reader for the term vectors of this index.
  ///
  /// The reader is available even if no term vectors were indexed.
  /// Use each returned reader from a single thread.
  fn term_vectors(&self) -> Result<Self::TermVectors>;

  /// Returns one past the largest possible document ID, including slots for
  /// deleted documents. Use it to size arrays indexed by document ID.
  fn max_doc(&self) -> Result<i32>;

  /// Returns the number of live documents. Computing it can take `O(max_doc)`
  /// time. Implementations should cache the count if it is expensive.
  fn num_docs(&self) -> Result<i32>;

  /// Returns the number of deleted document slots. The default subtracts
  /// [`Self::num_docs`] from [`Self::max_doc`] and may take `O(max_doc)` time.
  fn num_deleted_docs(&self) -> Result<i32> {
    Ok(self.max_doc()? - self.num_docs()?)
  }

  /// Acquires an explicit reader reference. Pair each successful call with
  /// [`Self::dec_ref`] so the last release can close the reader. This count is
  /// separate from the number of `Arc` handles. A call to [`Self::close`]
  /// releases the initial reference at most once.
  fn inc_ref(&self) -> Result<()> {
    if !self.try_inc_ref() {
      self.ensure_open()?;
    }
    Ok(())
  }

  /// Releases one reader reference. The last release marks the reader closed,
  /// then attempts resource cleanup, listener notification and propagation to
  /// parents. A cleanup error does not restore the reference count.
  fn dec_ref(&self) -> Result<()> {
    // Check the count directly so a reader invalidated by a child can still
    // release its own resources.
    let base = self.index_base();
    let count = base.state.ref_count.load(Ordering::SeqCst);
    if count <= 0 {
      return Err(LuceneError::already_closed(
        "this IndexReader is closed".to_string(),
      ));
    }

    let rc = base.state.ref_count.fetch_sub(1, Ordering::SeqCst) - 1;
    if rc == 0 {
      base.state.closed.store(true, Ordering::SeqCst);
      IOUtils::close_with(0..3, |operation| match operation {
        0 => self.do_close(),
        1 => self.notify_reader_closed_listeners(),
        _ => self.report_close_to_parent_readers(),
      })?;
    } else if rc < 0 {
      return Err(LuceneError::illegal_state(format!(
        "too many decRef calls: refCount is {} after decrement",
        rc
      )));
    }

    Ok(())
  }

  /// Returns an already-closed error if the reference count is no longer positive
  /// or a registered child has invalidated this reader.
  fn ensure_open(&self) -> Result<()> {
    let base = self.index_base();
    if base.state.ref_count.load(Ordering::SeqCst) <= 0 {
      return Err(LuceneError::already_closed(
        "this IndexReader is closed".to_string(),
      ));
    }

    // The preceding sequentially consistent count load pairs with the zero-delta
    // update that publishes a child closure before we read this flag.
    if base.state.closed_by_child.load(Ordering::Relaxed) {
      return Err(LuceneError::already_closed(
        "this IndexReader cannot be used anymore as one of its child readers was closed"
          .to_string(),
      ));
    }

    Ok(())
  }

  type StoredFields: StoredFields;
  /// Returns a [`StoredFields`] reader for the stored fields of this index.
  ///
  /// The reader is available even if no stored fields were indexed.
  /// Use each returned reader from a single thread.
  fn stored_fields(&self) -> Result<Self::StoredFields>;

  /// Returns `true` if any documents have been deleted.
  ///
  /// Implementers should consider overriding this method if [`Self::max_doc`] or
  /// [`Self::num_docs`] are not constant-time operations.
  fn has_deletions(&self) -> Result<bool> {
    Ok(self.num_deleted_docs()? > 0)
  }

  /// Releases the initial reader reference once, serializing concurrent close
  /// calls. Other acquired references defer final cleanup until their matching
  /// [`Self::dec_ref`] calls. Stop using the reference released by this call.
  fn close(&self) -> Result<()> {
    let base = self.index_base();
    let _close_guard = base.state.close_lock.lock();
    if !base.state.closed.load(Ordering::SeqCst) {
      self.dec_ref()?;
      base.state.closed.store(true, Ordering::SeqCst);
    }
    Ok(())
  }

  /// Releases reader-specific resources on the final reference. The default
  /// implementation has no resources to release.
  fn do_close(&self) -> Result<()> {
    Ok(())
  }

  #[doc(hidden)]
  type ContextKind: IndexReaderContextKind<Self>
  where
    Self: Sized;

  /// Builds the root context for this reader handle after checking that it is open.
  /// A leaf creates its own [`LeafReaderContext`]. A composite reader creates a
  /// [`CompositeReaderContext`] with a flat list of leaf contexts, each carrying
  /// its document base and ordinal. [`IndexSearcher`](crate::core::search::index_searcher::IndexSearcher)
  /// uses these contexts to search one leaf at a time. Context identities belong
  /// to this tree even when readers share underlying resources.
  fn get_context(self) -> Result<IndexReaderContextType<Self>>
  where
    Self: Sized,
  {
    self.ensure_open()?;
    Self::ContextKind::create(self)
  }

  /// Registers a wrapping parent with this child. On final release the child
  /// invalidates its registered parents and their ancestors, leaving each parent
  /// responsible for releasing its own references. Weak links avoid keeping
  /// unused parent states alive.
  fn register_parent_reader(&self, reader: &IndexReaderBase) -> Result<()> {
    self.ensure_open()?;
    self.index_base().register_parent_reader(reader);
    Ok(())
  }

  /// Notifies registered listeners on the final release. Readers with no
  /// listeners can use the default no-op.
  fn notify_reader_closed_listeners(&self) -> Result<()> {
    Ok(())
  }

  fn report_close_to_parent_readers(&self) -> Result<()> {
    self.index_base().report_close_to_parent_readers();
    Ok(())
  }

  /// Cache helper type returned by [`Self::get_reader_cache_helper`].
  type ReaderCacheHelper: CacheHelper;

  /// Returns a cache helper for this view of the index. Readers exposing different
  /// data or different sets of deleted documents must use different keys.
  /// Short-lived wrappers that change the view can return `Ok(None)` to opt out.
  /// This API is experimental.
  fn get_reader_cache_helper(&self) -> Result<Option<Self::ReaderCacheHelper>>;

  /// Returns the number of documents containing `term`, or zero for a missing
  /// term or field. Postings can still include deleted documents until a merge
  /// removes them. See [`TermsEnum::doc_freq`](crate::core::index::terms_enum::TermsEnum::doc_freq).
  fn doc_freq(&self, term: &Term) -> Result<i32>;

  /// Sums the indexed frequency of `term` over all matching documents. Postings
  /// for deleted documents can still contribute until merged away.
  fn total_term_freq(&self, term: &Term) -> Result<i64>;
  /// Sums [`TermsEnum::doc_freq`](crate::core::index::terms_enum::TermsEnum::doc_freq)
  /// across all terms in the field. Deleted documents can still contribute.
  /// See [`Terms::get_sum_doc_freq`](crate::core::index::terms::Terms::get_sum_doc_freq).
  fn get_sum_doc_freq(&self, field: &str) -> Result<i64>;
  /// Counts documents containing at least one term for this field. Deleted
  /// documents can still contribute. See
  /// [`Terms::get_doc_count`](crate::core::index::terms::Terms::get_doc_count).
  fn get_doc_count(&self, field: &str) -> Result<i32>;

  /// Sums [`TermsEnum::total_term_freq`](crate::core::index::terms_enum::TermsEnum::total_term_freq)
  /// across all terms in the field. Deleted documents can still contribute.
  /// See [`Terms::get_sum_total_term_freq`](crate::core::index::terms::Terms::get_sum_total_term_freq).
  fn get_sum_total_term_freq(&self, field: &str) -> Result<i64>;

  fn index_base(&self) -> &IndexReaderBase;

  /// Atomically increments a positive reference count. Pair every `true` result
  /// with [`Self::dec_ref`]. A `false` result means no reference was acquired and
  /// the reader must no longer be used. This operation checks only the count.
  /// [`Self::ensure_open`] also checks for invalidation by a child.
  fn try_inc_ref(&self) -> bool {
    let base = self.index_base();
    base
      .state
      .ref_count
      .try_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
        if count > 0 {
          Some(count.wrapping_add(1))
        } else {
          None
        }
      })
      .is_ok()
  }

  /// Returns the current explicit reader reference count.
  fn get_ref_count(&self) -> i32 {
    // Skip the open check so callers can observe the count reaching zero.
    let base = self.index_base();
    base.state.ref_count.load(Ordering::SeqCst)
  }
}

#[derive(Clone)]
pub struct IndexReaderBase {
  pub(super) state: Arc<IndexReaderState>,
}

pub(super) struct IndexReaderState {
  closed: AtomicBool,
  pub(super) closed_by_child: AtomicBool,
  pub(super) ref_count: AtomicI32,
  parent_readers: Mutex<Vec<Weak<IndexReaderState>>>,
  // Allow a close listener on this thread to reenter the close path.
  pub(super) close_lock: ReentrantMutex<()>,
}

impl IndexReaderBase {
  pub(crate) fn new() -> Self {
    Self {
      state: Arc::new(IndexReaderState {
        closed: AtomicBool::new(false),
        closed_by_child: AtomicBool::new(false),
        ref_count: AtomicI32::new(1),
        parent_readers: Mutex::new(Vec::new()),
        close_lock: ReentrantMutex::new(()),
      }),
    }
  }

  pub(crate) fn ptr_eq(&self, other: &Self) -> bool {
    Arc::ptr_eq(&self.state, &other.state)
  }

  fn register_parent_reader(&self, reader: &Self) {
    let reader = Arc::downgrade(&reader.state);
    let mut parent_readers = self.state.parent_readers.lock();
    parent_readers.retain(|parent| parent.strong_count() > 0);
    if !parent_readers.iter().any(|parent| parent.ptr_eq(&reader)) {
      parent_readers.push(reader);
    }
  }

  fn report_close_to_parent_readers(&self) {
    let mut parent_readers = self.state.parent_readers.lock();
    parent_readers.retain(|parent| parent.strong_count() > 0);
    for parent in parent_readers.iter().filter_map(Weak::upgrade) {
      parent.closed_by_child.store(true, Ordering::Relaxed);
      // Publish the relaxed flag store through a sequentially consistent
      // read-modify-write without changing the reference count.
      parent.ref_count.fetch_add(0, Ordering::SeqCst);
      // Invalidate ancestors without decrementing their reference counts.
      Self { state: parent }.report_close_to_parent_readers();
    }
  }
}

/// Utility hooks for building caches based on data contained in an index.
///
/// For example, a query-count cache can use a reader cache key to store the
/// number of documents that match a query per reader.
///
/// Experimental: this API follows the original Lucene experimental status.
pub trait CacheHelper {
  /// Returns the cache identity of this resource. Cloned keys compare equal
  /// and hash alike, independently of the address of the reader or helper.
  fn get_key(&self) -> CacheKey;

  /// Adds a [`ClosedListener`] that will be called when the resource guarded by
  /// [`Self::get_key`] is closed.
  fn add_closed_listener(&self, listener: Arc<dyn ClosedListener>) -> Result<()>;
}
#[derive(Clone)]
pub enum CacheHelperEnum2<A, B> {
  A(A),
  B(B),
}
impl<A, B> CacheHelper for CacheHelperEnum2<A, B>
where
  A: CacheHelper,
  B: CacheHelper,
{
  fn get_key(&self) -> CacheKey {
    match self {
      CacheHelperEnum2::A(a) => a.get_key(),
      CacheHelperEnum2::B(b) => b.get_key(),
    }
  }

  fn add_closed_listener(&self, listener: Arc<dyn ClosedListener>) -> Result<()> {
    match self {
      CacheHelperEnum2::A(a) => a.add_closed_listener(listener),
      CacheHelperEnum2::B(b) => b.add_closed_listener(listener),
    }
  }
}

/// A cache key identifying a resource that is being cached on.
pub type CacheKey = Identity;

/// A listener that is called when a resource gets closed.
///
/// Experimental: this API follows the original Lucene experimental status.
pub trait ClosedListener: Send + Sync {
  /// Invoked when the resource (segment core or index reader) that is being
  /// cached on is closed.
  fn on_close(&self, key: &CacheKey) -> Result<()>;
}

impl<F> ClosedListener for F
where
  F: Fn(&CacheKey) -> Result<()> + Send + Sync,
{
  fn on_close(&self, key: &CacheKey) -> Result<()> {
    self(key)
  }
}

pub(crate) type ClosedListenerList = Arc<Mutex<Option<Vec<Arc<dyn ClosedListener>>>>>;

// Share reader state across helper handles without retaining the reader itself.
pub(super) type ReaderClosedListenerList =
  Arc<(IndexReaderBase, Mutex<Option<Vec<Arc<dyn ClosedListener>>>>)>;

#[doc(hidden)]
pub trait IndexReaderContextKind<R>
where
  R: IndexReader,
{
  type Context: IndexReaderContext<IndexReader = R>;

  fn create(reader: R) -> Result<Self::Context>;
}

#[doc(hidden)]
pub struct LeafReaderContextKind;

impl<LR> IndexReaderContextKind<LR> for LeafReaderContextKind
where
  LR: LeafReader,
{
  type Context = LeafReaderContext<LR>;

  fn create(reader: LR) -> Result<Self::Context> {
    LeafReaderContext::from_top_lr(reader)
  }
}

#[doc(hidden)]
pub struct CompositeReaderContextKind;

impl<CR> IndexReaderContextKind<CR> for CompositeReaderContextKind
where
  CR: CompositeReader,
{
  type Context = CompositeReaderContext<CR>;

  fn create(reader: CR) -> Result<Self::Context> {
    create(reader)
  }
}

pub type IndexReaderContextType<IR> =
  <<IR as IndexReader>::ContextKind as IndexReaderContextKind<IR>>::Context;

impl<'a, IR> IndexReader for &'a IR
where
  IR: IndexReader,
  IR::ContextKind: IndexReaderContextKind<&'a IR>,
{
  type ContextKind = IR::ContextKind;

  type TermVectors = IR::TermVectors;

  fn term_vectors(&self) -> Result<Self::TermVectors> {
    (**self).term_vectors()
  }

  fn max_doc(&self) -> Result<i32> {
    (**self).max_doc()
  }

  fn num_docs(&self) -> Result<i32> {
    (**self).num_docs()
  }

  fn num_deleted_docs(&self) -> Result<i32> {
    (**self).num_deleted_docs()
  }

  fn inc_ref(&self) -> Result<()> {
    (**self).inc_ref()
  }

  fn dec_ref(&self) -> Result<()> {
    (**self).dec_ref()
  }

  fn ensure_open(&self) -> Result<()> {
    (**self).ensure_open()
  }

  type StoredFields = IR::StoredFields;

  fn stored_fields(&self) -> Result<Self::StoredFields> {
    (**self).stored_fields()
  }

  fn has_deletions(&self) -> Result<bool> {
    (**self).has_deletions()
  }

  fn do_close(&self) -> Result<()> {
    (**self).do_close()
  }

  type ReaderCacheHelper = IR::ReaderCacheHelper;

  fn get_reader_cache_helper(&self) -> Result<Option<Self::ReaderCacheHelper>> {
    (**self).get_reader_cache_helper()
  }

  fn doc_freq(&self, term: &Term) -> Result<i32> {
    (**self).doc_freq(term)
  }

  fn total_term_freq(&self, term: &Term) -> Result<i64> {
    (**self).total_term_freq(term)
  }

  fn get_sum_doc_freq(&self, field: &str) -> Result<i64> {
    (**self).get_sum_doc_freq(field)
  }

  fn get_doc_count(&self, field: &str) -> Result<i32> {
    (**self).get_doc_count(field)
  }

  fn get_sum_total_term_freq(&self, field: &str) -> Result<i64> {
    (**self).get_sum_total_term_freq(field)
  }

  fn index_base(&self) -> &IndexReaderBase {
    (**self).index_base()
  }
}
impl<IR> IndexReader for Arc<IR>
where
  IR: IndexReader,
  IR::ContextKind: IndexReaderContextKind<Arc<IR>>,
{
  type ContextKind = IR::ContextKind;

  type TermVectors = IR::TermVectors;

  fn term_vectors(&self) -> Result<Self::TermVectors> {
    (**self).term_vectors()
  }

  fn max_doc(&self) -> Result<i32> {
    (**self).max_doc()
  }

  fn num_docs(&self) -> Result<i32> {
    (**self).num_docs()
  }

  fn num_deleted_docs(&self) -> Result<i32> {
    (**self).num_deleted_docs()
  }

  fn inc_ref(&self) -> Result<()> {
    (**self).inc_ref()
  }

  fn dec_ref(&self) -> Result<()> {
    (**self).dec_ref()
  }

  fn ensure_open(&self) -> Result<()> {
    (**self).ensure_open()
  }

  type StoredFields = IR::StoredFields;

  fn stored_fields(&self) -> Result<Self::StoredFields> {
    (**self).stored_fields()
  }

  fn has_deletions(&self) -> Result<bool> {
    (**self).has_deletions()
  }

  fn do_close(&self) -> Result<()> {
    (**self).do_close()
  }

  type ReaderCacheHelper = IR::ReaderCacheHelper;

  fn get_reader_cache_helper(&self) -> Result<Option<Self::ReaderCacheHelper>> {
    (**self).get_reader_cache_helper()
  }

  fn doc_freq(&self, term: &Term) -> Result<i32> {
    (**self).doc_freq(term)
  }

  fn total_term_freq(&self, term: &Term) -> Result<i64> {
    (**self).total_term_freq(term)
  }

  fn get_sum_doc_freq(&self, field: &str) -> Result<i64> {
    (**self).get_sum_doc_freq(field)
  }

  fn get_doc_count(&self, field: &str) -> Result<i32> {
    (**self).get_doc_count(field)
  }

  fn get_sum_total_term_freq(&self, field: &str) -> Result<i64> {
    (**self).get_sum_total_term_freq(field)
  }

  fn index_base(&self) -> &IndexReaderBase {
    (**self).index_base()
  }
}
impl<IR> IndexReader for Rc<IR>
where
  IR: IndexReader,
  IR::ContextKind: IndexReaderContextKind<Rc<IR>>,
{
  type ContextKind = IR::ContextKind;

  type TermVectors = IR::TermVectors;

  fn term_vectors(&self) -> Result<Self::TermVectors> {
    (**self).term_vectors()
  }

  fn max_doc(&self) -> Result<i32> {
    (**self).max_doc()
  }

  fn num_docs(&self) -> Result<i32> {
    (**self).num_docs()
  }

  fn num_deleted_docs(&self) -> Result<i32> {
    (**self).num_deleted_docs()
  }

  fn inc_ref(&self) -> Result<()> {
    (**self).inc_ref()
  }

  fn dec_ref(&self) -> Result<()> {
    (**self).dec_ref()
  }

  fn ensure_open(&self) -> Result<()> {
    (**self).ensure_open()
  }

  type StoredFields = IR::StoredFields;

  fn stored_fields(&self) -> Result<Self::StoredFields> {
    (**self).stored_fields()
  }

  fn has_deletions(&self) -> Result<bool> {
    (**self).has_deletions()
  }

  fn do_close(&self) -> Result<()> {
    (**self).do_close()
  }

  type ReaderCacheHelper = IR::ReaderCacheHelper;

  fn get_reader_cache_helper(&self) -> Result<Option<Self::ReaderCacheHelper>> {
    (**self).get_reader_cache_helper()
  }

  fn doc_freq(&self, term: &Term) -> Result<i32> {
    (**self).doc_freq(term)
  }

  fn total_term_freq(&self, term: &Term) -> Result<i64> {
    (**self).total_term_freq(term)
  }

  fn get_sum_doc_freq(&self, field: &str) -> Result<i64> {
    (**self).get_sum_doc_freq(field)
  }

  fn get_doc_count(&self, field: &str) -> Result<i32> {
    (**self).get_doc_count(field)
  }

  fn get_sum_total_term_freq(&self, field: &str) -> Result<i64> {
    (**self).get_sum_total_term_freq(field)
  }

  fn index_base(&self) -> &IndexReaderBase {
    (**self).index_base()
  }
}
/// A stable instance identity.
///
/// Cloning this token preserves identity. Independently constructed tokens
/// are distinct even when a token outlives the value it identifies.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Identity(u64);

impl Identity {
  pub fn new() -> Self {
    use std::cell::Cell;
    use std::sync::atomic::AtomicU64;

    const IDS_PER_RESERVATION: u64 = 1024;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // Each thread reserves a disjoint range of 1,024 values. If thread-local
    // storage is unavailable, reserve one value directly. Cloning an existing
    // identity never allocates a new value.
    std::thread_local! {
      static REMAINING: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
    }

    let reserve = |amount| {
      expect_invariant!(
        NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
          next.checked_add(amount)
        }),
        "process-local reader identities must fit in the u64 allocation space"
      )
    };
    let value = REMAINING
      .try_with(|range| {
        let (next, end) = range.get();
        let (next, end) = if next == end {
          let start = reserve(IDS_PER_RESERVATION);
          (start, start + IDS_PER_RESERVATION)
        } else {
          (next, end)
        };
        range.set((next + 1, end));
        next
      })
      .unwrap_or_else(|_| reserve(1));
    Self(value)
  }
}

impl std::fmt::Debug for Identity {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str("Identity(IdentityTag)")
  }
}

impl Default for Identity {
  fn default() -> Self {
    Self::new()
  }
}

impl Accountable for Identity {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(0)
  }
}
