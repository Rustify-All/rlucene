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
use crate::core::document::document::Document;
use crate::core::index::buffered_updates_stream::{
  ApplyDeletesResult, BufferedUpdatesStream, SegmentState,
};
use crate::core::index::documents_writer::{DocumentsWriter, FlushNotifications};
use crate::core::index::frozen_buffered_updates::FrozenBufferedUpdates;
use crate::core::index::index_file_deleter::{CheckpointFiles, IndexFileDeleter};
use crate::core::index::indexable_field_type::IndexableFieldType;
use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::index::merge_policy::{
  DefaultMergeSpecification, MergeContext, MergePolicy, MergeReaderSR, MergeStat, OneMergeSR,
};
use crate::core::index::merge_scheduler::{MergeScheduler, MergeSource};
use crate::core::index::merge_state::{DocMap, DocMapEnum2};
use crate::core::index::segment_info::{SegmentInfo, renamed_segment_file};
use crate::core::index::segment_infos::{SegmentInfos, get_last_commit_segments_file_name};
use crate::core::search::index_searcher::get_default_similarity;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::store::IO_CONTEXT_DEFAULT;
use crate::core::store::directory::Directory;
use crate::core::store::flush_info::FlushInfo;
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::counter::{Counter, new_counter};
use crate::core::util::error::lucene_error::{
  CaughtResult, CaughtResultExt, LuceneError, LuceneErrorKind, Result,
};
use crate::core::util::long_supplier::LongSupplier;
#[cfg(test)]
use crate::test_framework::core::util::failure_context::{
  ExecutionMethod, ExecutionOwner, ExecutionScope,
};
use parking_lot::{Condvar, Mutex, MutexGuard, ReentrantMutex};
use std::borrow::BorrowMut;
use std::cell::{Cell, RefCell};
use std::sync::{Arc, OnceLock, Weak};

pub trait IntoFallibleIterator {
  type Item;
  type IntoIter: Iterator<Item = Result<Self::Item>>;

  fn into_fallible_iter(self) -> Self::IntoIter;
}

pub struct InfallibleIterator<I>(I);

impl<I> Iterator for InfallibleIterator<I>
where
  I: Iterator,
{
  type Item = Result<I::Item>;

  fn next(&mut self) -> Option<Self::Item> {
    self.0.next().map(Ok)
  }

  fn size_hint(&self) -> (usize, Option<usize>) {
    self.0.size_hint()
  }
}

impl<T> IntoFallibleIterator for T
where
  T: IntoIterator,
{
  type Item = T::Item;
  type IntoIter = InfallibleIterator<T::IntoIter>;

  fn into_fallible_iter(self) -> Self::IntoIter {
    InfallibleIterator(self.into_iter())
  }
}

/// Field storage used by the two indexing passes.
#[doc(hidden)]
pub enum IndexingFields<'a, I> {
  Borrowed(&'a mut [Fields]),
  Iterable(I),
}

/// A document accepted by [`IndexWriter::add_document`].
///
/// Owned iterables, including fallible ones, yield `Fields`. Fixing this item
/// type preserves type inference for `field.into()`. Passing `&mut Document`
/// borrows the field slice instead.
pub trait IndexingDocument: IntoFallibleIterator<Item: BorrowMut<Fields>> {
  #[doc(hidden)]
  fn into_indexing_fields<'a>(self) -> IndexingFields<'a, Self::IntoIter>
  where
    Self: Sized + 'a,
  {
    IndexingFields::Iterable(self.into_fallible_iter())
  }

  #[doc(hidden)]
  fn take_field_buffer(_buffer: &mut Vec<Fields>) -> Vec<Self::Item> {
    Vec::new()
  }

  #[doc(hidden)]
  fn recycle_field_buffer(_buffer: &mut Vec<Fields>, _fields: Vec<Self::Item>) {}
}

impl<T> IndexingDocument for T
where
  T: IntoFallibleIterator<Item = Fields>,
{
  fn take_field_buffer(buffer: &mut Vec<Fields>) -> Vec<Fields> {
    std::mem::take(buffer)
  }

  fn recycle_field_buffer(buffer: &mut Vec<Fields>, fields: Vec<Fields>) {
    // Keep the cleared allocation only if the field slots fit in 64 KiB.
    // An unusually wide document should not permanently grow the writer buffer.
    if fields
      .capacity()
      .saturating_mul(std::mem::size_of::<Fields>())
      <= 64 * 1024
    {
      *buffer = fields;
    }
  }
}

impl IndexingDocument for &mut Document {
  fn into_indexing_fields<'a>(self) -> IndexingFields<'a, Self::IntoIter>
  where
    Self: 'a,
  {
    IndexingFields::Borrowed(self.into_iter().into_slice())
  }
}

/// Creates and maintains an index in a [`Directory`]. Choose how to open it with
/// [`IndexWriterConfig::set_open_mode`]. [`OpenMode::Create`] starts a fresh index
/// even while existing readers search their previous snapshots. [`OpenMode::Append`]
/// requires an existing index. [`OpenMode::CreateOrAppend`] creates one only if
/// none exists. Opening acquires the directory write lock. A second writer that
/// cannot obtain it fails with [`LuceneErrorKind::LockObtainFailed`].
///
/// Use [`Self::add_document`] to add documents, [`Self::delete_documents_with_terms`]
/// or [`Self::delete_documents_with_queries`] to delete matches, and
/// [`Self::update_document_with_term`] to replace matching documents with one new
/// document. Document writes use the shared BM25 default. The `with_similarity`
/// variants borrow a concrete [`Similarity`] for norm computation during the call.
///
/// Call [`Self::close`] when finished. By default this commits pending changes.
/// Disabling commit on close makes closing roll back uncommitted changes.
///
/// <a id="sequence_numbers"></a>
/// # Sequence numbers
///
/// Indexing operations return `i64` sequence numbers giving their effective order
/// within this writer. [`Self::commit`] returns the boundary of the committed
/// operations, or `-1` if there was nothing to commit. Sequence numbers are
/// transient and are never stored in the index.
///
/// <a id="flush"></a>
/// # Buffering and visibility
///
/// The writer buffers changes and periodically flushes segments to the directory.
/// [`IndexWriterConfig::set_ram_buffer_size_mb`] controls the RAM budget, which
/// defaults to [`DEFAULT_RAM_BUFFER_SIZE_MB`](crate::core::index::index_writer_config::DEFAULT_RAM_BUFFER_SIZE_MB)
/// MiB. A larger RAM buffer can improve indexing throughput.
/// [`IndexWriterConfig::set_max_buffered_docs`] sets a per-thread document limit.
/// Queued deletes contribute to RAM pressure. A global delete can request that
/// deletes be applied without selecting a per-thread writer to flush.
///
/// A flush can trigger merges. It does not publish a commit. Readers opened from
/// the directory see changes after commit. A near-real-time reader opened from
/// the writer can see uncommitted changes. An existing reader retains its snapshot.
///
/// # Commit retention
///
/// The [`IndexDeletionPolicy`](crate::core::index::index_deletion_policy::IndexDeletionPolicy)
/// chooses which commits to retain. The default
/// [`KeepOnlyLastCommitDeletionPolicy`](crate::core::index::keep_only_last_commit_deletion_policy::KeepOnlyLastCommitDeletionPolicy)
/// retains only the latest. A custom policy can preserve earlier snapshots or give
/// readers time to refresh. This matters on shared filesystems such as NFS where
/// local emulation of deletion on last close may not protect readers on another
/// host. Remote storage can also increase indexing latency.
///
/// <a id="mergePolicy"></a>
/// # Merges
///
/// When the segment set changes the writer can ask its [`MergePolicy`] for a
/// [`MergeSpecification`](crate::core::index::merge_policy::MergeSpecification).
/// The [`MergeScheduler`] decides how and when to run selected merges. The defaults
/// are [`TieredMergePolicy`](crate::core::index::tiered_merge_policy::TieredMergePolicy)
/// and [`ConcurrentMergeScheduler`](crate::core::index::concurrent_merge_scheduler::ConcurrentMergeScheduler),
/// which can run merges on background threads.
///
/// # Failures and thread safety
///
/// A fatal checkpoint failure can leave buffered documents, deletions or file
/// references inconsistent. The writer records the cause and attempts to close.
/// Operations requiring an open writer then fail with [`LuceneErrorKind::AlreadyClosed`].
///
/// Share a writer through `Arc` to call its shared methods concurrently. Use a
/// separate application lock for extra coordination to avoid deadlocks with
/// writer internals. Use explicit cancellation or timeouts for interruptible work.
///
/// # Checkpoints and commits
///
/// Each consistent change to the in-memory [`SegmentInfos`] after its files have
/// been written establishes a checkpoint. Publishing a new `segments_N` makes
/// that state an [`IndexCommit`]. The file deleter protects the latest non-commit
/// checkpoint separately from retained commits. Replacing that checkpoint can
/// release files that no other reference protects.
pub struct IndexWriter<D>
where
  D: Directory,
{
  /// Enables diagnostic test points at selected stages of writing.
  pub(crate) enable_test_points: bool,
  // Records the first fatal failure that forced the writer to shut down.
  tragedy: TragicException,
  // Original directory supplied by the caller.
  pub(crate) directory_orig: Arc<D>,
  // Writer view that validates the write lock for modifying operations.
  pub(crate) directory: Arc<IndexWriterDir<D>>,
  // Value of `change_count` at the last commit.
  last_commit_change_count: AtomicI64,
  pending_seq_no: AtomicI64,
  pending_commit_change_count: AtomicI64,
  pub(crate) global_field_number_map: FieldNumbersLock,
  pub(crate) doc_writer: DocumentsWriter<D, FlushNotificationsImpl>,
  event_queue: Arc<EventQueue>,
  write_doc_values_lock: Mutex<()>,

  pub(crate) closed: AtomicBool,
  closing: AtomicBool,

  self_ref: OnceLock<Weak<IndexWriter<D>>>,
  maybe_merge: AtomicBool,

  flush_count: AtomicI32,
  flush_deletes_count: AtomicI32,
  reader_pool: ReaderPool<D, LongSupplierImpl>,
  buffered_updates_stream: Arc<BufferedUpdatesStream>,
  buffered_updates_stream_lock: Mutex<()>,
  /// Counts completed merges. When applying deletes and updates, a change
  /// in this counter signals that a concurrent merge may have finished.
  merge_finished_gen: AtomicI64,
  pub(crate) config: IndexWriterConfig<D>,
  /// Documents already in the index plus reservations for pending additions.
  /// For example, adding another index reserves its document count before
  /// publishing any of its segments, to enforce the document limit.
  pub(crate) pending_num_docs: Arc<AtomicI64>,
  soft_deletes_enabled: bool,
  /// Receives merge diagnostics when enabled.
  info_stream: InfoStreamMT,
  pub(crate) inner: Mutex<Inner<D>>,
  pausing: Condvar,
  pub(crate) hooks: Option<IndexWriterHooksEnum>,
  // Acquire the commit lock before the writer's inner mutex when both are needed.
  commit_lock: ReentrantMutex<CommitInner<D>>,
  full_flush_lock: Mutex<()>,
}
pub type IndexWriterDir<D> = LockValidatingDirectoryWrapper<Arc<D>>;

pub struct Inner<D>
where
  D: Directory,
{
  // SegmentInfos can retain a removed entry in dropped_segment_commit_infos
  // while the reader pool still needs it.
  pub(crate) segment_infos: SegmentInfos<D>,
  deleter: IndexFileDeleter<D>,
  // Segment metadata restored by rollback, updated after a successful commit.
  rollback_segments: Vec<SegmentCommitInfo<D>>,
  // Tracks changes to compare with the snapshot taken at commit preparation.
  change_count: i64,
  pub(crate) commit_user_data: Option<HashMap<String, String>>,
  pending_merges: VecDeque<OneMergeSR<D>>,
  running_merges: HashSet<MergeStat>,
  merge_exceptions: Vec<MergeStat>,
  merge_gen: i64,
  // Tracks the segments that `force_merge` needs to merge.
  segments_to_merge: HashMap<String, Option<bool>>,
  merges: Merges,
  // IDs of segments currently participating in merges.
  merging_segments: HashSet<Arc<str>>,
  merge_max_num_segments: i32,
  running_add_indexes_merges: HashSet<[u8; StringHelper::ID_LENGTH]>,
  add_indexes_merge_sources: Vec<Weak<dyn AddIndexesMergeAbort<D>>>,
}

pub struct CommitInner<D>
where
  D: Directory,
{
  // Snapshot held between preparing a commit and finishing or rolling it back.
  pending_commit: RefCell<Option<SegmentInfos<D>>>,
  files_to_commit: RefCell<Option<Arc<Vec<String>>>>,
  /// Monotonic start time used to report the elapsed commit time in diagnostics.
  start_commit_time: Cell<Instant>,
}

pub type DefaultIndexWriter<D> = Arc<IndexWriter<D>>;
impl<D> IndexWriter<D>
where
  D: Directory,
{
  pub fn new(d: Arc<D>, conf: IndexWriterConfig<D>) -> Result<Arc<Self>>
  where
    D: 'static,
  {
    Self::with_hooks(d, conf, Some(EmptyIndexWriterHooks.into()))
  }
}

impl<D> IndexWriter<D>
where
  D: Directory,
{
  fn arc_self(&self) -> Option<Arc<Self>> {
    self.self_ref.get().and_then(Weak::upgrade)
  }

  fn new_merge_source(&self) -> Result<IndexWriterMergeSource<D>> {
    let writer = self.arc_self().ok_or_else(|| {
      LuceneError::illegal_state(
        "background merges require IndexWriter to be constructed as Arc<IndexWriter>",
      )
    })?;
    Ok(IndexWriterMergeSource::new(writer))
  }

  fn new_add_indexes_merge_source<CR>(&self) -> Result<Arc<AddIndexesMergeSource<D, CR>>>
  where
    CR: CodecReader,
  {
    let writer = self.arc_self().ok_or_else(|| {
      LuceneError::illegal_state(
        "background addIndexes merges require IndexWriter to be constructed as Arc<IndexWriter>",
      )
    })?;
    Ok(Arc::new(AddIndexesMergeSource::new(writer)))
  }

  fn into_arc(self) -> Arc<Self> {
    let writer = Arc::new(self);
    let _ = writer.self_ref.set(Arc::downgrade(&writer));
    writer
  }

  pub fn with_hooks(
    d: Arc<D>,
    conf: IndexWriterConfig<D>,
    sub: Option<IndexWriterHooksEnum>,
  ) -> Result<Arc<Self>>
  where
    D: 'static,
  {
    Self::with_index_commit_and_hook(d, conf, sub, IndexCommitWrapper::default())
  }

  pub fn with_index_commit<IC>(
    d: Arc<D>,
    conf: IndexWriterConfig<D>,
    index_commit: IndexCommitWrapper<'_, IC, D>,
  ) -> Result<Arc<Self>>
  where
    IC: IndexCommit<Directory = Arc<D>>,
    D: 'static,
  {
    Self::with_index_commit_and_hook(d, conf, Some(EmptyIndexWriterHooks.into()), index_commit)
  }

  pub fn with_index_commit_and_hook<IC>(
    d: Arc<D>,
    conf: IndexWriterConfig<D>,
    hooks: Option<IndexWriterHooksEnum>,
    index_commit_wrapper: IndexCommitWrapper<'_, IC, D>,
  ) -> Result<Arc<Self>>
  where
    IC: IndexCommit<Directory = Arc<D>>,
    D: 'static,
  {
    let enable_test_points = hooks
      .as_ref()
      .is_some_and(IndexWriterHooks::is_enable_test_points);
    let info_stream = conf.get_info_stream();
    let soft_deletes_enabled = conf.get_soft_deletes_field().is_some();

    // Acquire the write lock before inspecting the index. A directory that retries
    // lock acquisition may block here until its timeout expires.
    let write_lock = d.obtain_lock(WRITE_LOCK_NAME)?;
    let mut directory_for_cleanup = None;
    let mut success = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      let directory_orig = d.clone();
      let directory = Arc::new(LockValidatingDirectoryWrapper::new(d, write_lock));
      directory_for_cleanup = Some(directory.clone());

      let mode = conf.get_open_mode();
      let (index_exists, create) = match mode {
        OpenMode::Create => {
          let exists = directory_reader::index_exists(directory.as_ref())?;
          (exists, true)
        },
        OpenMode::Append => (true, false),
        OpenMode::CreateOrAppend => {
          // Create only when there is no existing index to append to.
          let exists = directory_reader::index_exists(directory.as_ref())?;
          (exists, !exists)
        },
      };

      // List files under the write lock. Reading segment metadata below can reject
      // an index whose format is too old.

      let files = directory.list_all()?;

      let mut change_count = 0;
      let mut segment_infos;
      let _did_message_state = AtomicBool::new(false);
      let rollback_segments;
      let reader = if create {
        // Creating a new index cannot start from an existing commit point.
        if index_commit_wrapper.commit.is_some() {
          return Err(LuceneError::illegal_argument(
            if *conf.get_open_mode() == OpenMode::Create {
              "cannot use IndexCommit with OpenMode.CREATE"
            } else {
              "cannot use IndexCommit when index has no commit"
            },
          ));
        }
        // Start with no segments. If readers still use an existing index, carry
        // its generation, version and counter forward so new files get fresh names.
        let mut sis: SegmentInfos<D> = SegmentInfos::new(conf.get_index_created_version_major())?;

        if index_exists {
          let previous = SegmentInfos::read_latest_commit(directory.clone())?;
          sis.update_generation_version_and_counter(&previous);
        }

        segment_infos = sis;
        rollback_segments = segment_infos.create_backup_segment_infos()?;

        // Even an empty replacement index must publish its own commit.
        changed(&mut change_count, &mut segment_infos);
        None
      } else if let Some(reader) = index_commit_wrapper.reader {
        if reader.segment_infos.get_index_created_version_major() < *MIN_SUPPORTED_MAJOR {
          // Check the supplied reader's creation version even when opening from an existing commit.
          return Err(LuceneError::illegal_argument(format!(
            "createdVersionMajor must be >= {}, got: {}",
            *MIN_SUPPORTED_MAJOR,
            reader.segment_infos.get_index_created_version_major()
          )));
        }
        // Use the supplied reader snapshot, which may include uncommitted changes.

        let commit = index_commit_wrapper.commit.as_ref().ok_or_else(|| {
          LuceneError::illegal_argument("IndexCommit must be provided when opening from reader")
        })?;
        if !reader
          .directory()
          .directory
          .is_same_identity(&*commit.get_directory())
        {
          return Err(LuceneError::illegal_argument(
            "IndexCommit's reader must have the same directory as the IndexCommit",
          ));
        }

        if !reader
          .directory()
          .directory
          .is_same_identity(&directory_orig)
        {
          return Err(LuceneError::illegal_argument(
            "IndexCommit's reader must have the same directory passed to IndexWriter",
          ));
        }

        // Opening from a reader currently requires a committed generation to start from.
        // TODO: Investigate how to support a reader opened before the first commit.
        if reader.segment_infos.get_last_generation() == 0 {
          return Err(LuceneError::illegal_argument(
            "index must already have an initial commit to open from reader",
          ));
        }

        // Clone the segment metadata so subsequent writes cannot alter the reader snapshot.
        segment_infos = reader.segment_infos.try_clone()?;

        let segments_file_name = segment_infos.get_segments_file_name().ok_or_else(|| {
          LuceneError::illegal_argument(
            "the provided reader is stale: it has no segments file associated with it",
          )
        })?;
        let mut last_commit =
          SegmentInfos::read_commit(directory_orig.clone(), &segments_file_name).map_err(|e| {
            if e.is_io_error() {
              let mut error = LuceneError::illegal_argument(format!(
                "the provided reader is stale: its prior commit file \"{}\" is missing from index",
                segments_file_name
              ));
              error.add_suppressed(e);
              error
            } else {
              e
            }
          })?;
        if let Some(writer) = &reader.writer {
          // Holding the write lock implies that the previous writer has released it.
          debug_assert!(writer.closed.load(Ordering::SeqCst));

          // The old writer may have written files since this reader opened. Advance
          // both the working metadata and the rollback base to avoid reusing their names.
          let inner = writer.inner.lock();
          segment_infos.update_generation_version_and_counter(&inner.segment_infos);
          last_commit.update_generation_version_and_counter(&inner.segment_infos);
        }

        rollback_segments = last_commit.create_backup_segment_infos()?;
        Some(reader)
      } else {
        // Read the latest commit before optionally selecting an older one.

        let last_segments_file = match get_last_commit_segments_file_name(&files)? {
          Some(f) => f,
          None => {
            return Err(LuceneError::index_not_found(format!(
              "no segments* file found in {}: files: {:?}",
              directory, files
            )));
          },
        };
        // Read the known commit directly. `SegmentInfos::read_latest_commit` retries
        // to handle concurrent commits, which the write lock prevents here.
        segment_infos = SegmentInfos::read_commit(directory_orig.clone(), &last_segments_file)?;
        if let Some(commit) = index_commit_wrapper.commit {
          if !commit.get_directory().is_same_identity(&*directory_orig) {
            return Err(LuceneError::illegal_argument(format!(
              "IndexCommit's directory doesn't match my directory, expected={}, got={}",
              directory_orig,
              *commit.get_directory()
            )));
          }

          let old_infos =
            SegmentInfos::read_commit(directory_orig.clone(), commit.get_segments_file_name())?;
          // Use the older commit's segments but keep the latest generation and version so files
          // still in use cannot be overwritten.
          segment_infos.replace(old_infos)?;
          changed(&mut change_count, &mut segment_infos);

          if info_stream.is_enabled("IW") {
            info_stream.message(
              "IW",
              &format!(
                "init: loaded commit \"{}\"",
                commit.get_segments_file_name()
              ),
            )?;
          }
        }
        rollback_segments = segment_infos.create_backup_segment_infos()?;
        None
      };

      let commit_user_data = segment_infos.get_user_data().clone();
      let pending_num_docs = Arc::new(AtomicI64::new(segment_infos.total_max_doc()? as i64));

      // Rebuild global field numbers from all selected segments, including any
      // uncommitted segments carried over from a near-real-time reader.
      let global_field_number_map = Self::get_field_number_map(&conf, &segment_infos)?;

      if !create && let Some(parent_field) = conf.get_parent_field() {
        let mut fields = global_field_number_map.get_field_names();
        if fields.len() > 0 && !fields.any(|field| field == parent_field) {
          return Err(LuceneError::illegal_argument(
            "can't add a parent field to an already existing index without a parent field",
          ));
        }
      }

      Self::validate_index_sort(&conf, &segment_infos)?;

      let buffered_updates_stream = Arc::new(BufferedUpdatesStream::new(info_stream.clone()));

      let event_queue = Arc::new(EventQueue::new());
      let global_field_number_map = Arc::new(Mutex::new(global_field_number_map));
      let doc_writer = DocumentsWriter::new(
        FlushNotificationsImpl::new(event_queue.clone()),
        pending_num_docs.clone(),
        &conf.base,
      )?;

      let has_reader = reader.is_some();
      let reader_pool = ReaderPool::new(
        directory.clone(),
        directory_orig.clone(),
        &segment_infos,
        info_stream.clone(),
        conf
          .get_soft_deletes_field()
          .map(|field| Arc::from(field.as_str())),
        LongSupplierImpl::new(buffered_updates_stream.clone()),
        reader,
        conf.get_index_created_version_major(),
      )?;

      if conf.get_reader_pooling() {
        reader_pool.enable_reader_pooling();
      }
      let deleter = IndexFileDeleter::new(
        files,
        directory_orig.clone(),
        directory.clone(),
        conf.get_index_deletion_policy(),
        &mut segment_infos,
        info_stream.clone(),
        index_exists,
        has_reader,
      )?;
      // For an existing index the deleter should already hold references for all
      // files in the selected state. This checks counts, not directory contents.
      debug_assert!(create || Self::files_exist(&segment_infos, &deleter)?);

      if deleter.starting_commit_deleted {
        // The policy retired the starting commit. Mark the state changed so a
        // commit on close can publish it again even without further writes.
        changed(&mut change_count, &mut segment_infos);
      }

      if has_reader {
        // Assume a reader snapshot can carry uncommitted changes.
        segment_infos.changed();
        changed(&mut change_count, &mut segment_infos);
      }

      let mut iw = Self {
        enable_test_points,
        tragedy: Arc::new(OnceLock::new()),
        directory_orig,
        directory,
        last_commit_change_count: AtomicI64::new(0),
        pending_seq_no: AtomicI64::new(0),
        pending_commit_change_count: AtomicI64::new(0),
        global_field_number_map,
        doc_writer,
        event_queue,
        write_doc_values_lock: Mutex::new(()),
        closed: AtomicBool::new(false),
        closing: AtomicBool::new(false),
        self_ref: OnceLock::new(),
        maybe_merge: AtomicBool::new(false),
        flush_count: AtomicI32::new(0),
        flush_deletes_count: AtomicI32::new(0),
        reader_pool,
        buffered_updates_stream,
        buffered_updates_stream_lock: Mutex::new(()),
        merge_finished_gen: AtomicI64::new(0),
        config: conf,
        pending_num_docs,
        soft_deletes_enabled,
        info_stream: info_stream.clone(),
        inner: Mutex::new(Inner {
          segment_infos,
          deleter,
          rollback_segments,
          change_count,
          commit_user_data: Some(commit_user_data),
          pending_merges: VecDeque::new(),
          running_merges: Default::default(),
          merge_exceptions: Vec::new(),
          merge_gen: 0,
          segments_to_merge: HashMap::new(),
          merges: Merges::new(),
          merging_segments: HashSet::new(),
          merge_max_num_segments: 0,
          running_add_indexes_merges: HashSet::new(),
          add_indexes_merge_sources: Vec::new(),
        }),
        pausing: Condvar::new(),
        hooks,
        commit_lock: ReentrantMutex::new(CommitInner {
          pending_commit: RefCell::new(None),
          files_to_commit: RefCell::new(None),
          start_commit_time: Cell::new(Instant::now()),
        }),
        full_flush_lock: Mutex::new(()),
      };
      iw.config
        .base
        .merge_scheduler
        .initialize(info_stream.clone(), iw.directory.as_ref())?;
      success = true;
      Ok(iw)
    }));
    if !success && info_stream.is_enabled("IW") {
      info_stream.message("IW", "init: encountered an error; releasing write lock")?;
    }
    if !success && let Some(directory) = directory_for_cleanup.as_ref() {
      IOUtils::close_while_handling_exception(&directory.write_lock);
    }
    unwrap_caught_result!(result).map(Self::into_arc)
  }

  pub(crate) fn get_index_major_version_created(&self) -> i32 {
    self
      .inner
      .lock()
      .segment_infos
      .get_index_created_version_major()
  }

  /// If a sort is configured, require it to be a prefix of every existing segment
  /// sort. An unsorted segment fails this check. Without a configured sort there
  /// is no check here.
  fn validate_index_sort(
    config: &IndexWriterConfig<D>,
    segment_infos: &SegmentInfos<D>,
  ) -> Result<()> {
    if let Some(index_sort) = config.base.index_sort.as_ref() {
      for info in segment_infos.iter() {
        let segment_index_sort = info.info.index_sort.as_ref();

        if segment_index_sort
          .as_ref()
          .is_none_or(|segment_sort| !is_congruent_sort(index_sort, segment_sort))
        {
          let segment_index_sort = match segment_index_sort {
            Some(segment_sort) => segment_sort.to_string(),
            None => "null".to_string(),
          };
          return Err(LuceneError::illegal_argument(format!(
            "cannot change previous indexSort={} (from segment={}) to new indexSort={}",
            segment_index_sort, info, index_sort
          )));
        }
      }
    }
    Ok(())
  }

  /// Builds a fresh field-number map with the configured soft-delete and parent
  /// roles, registering every field from the supplied segments.
  fn get_field_number_map(
    config: &IndexWriterConfig<D>,
    segment_infos: &SegmentInfos<D>,
  ) -> Result<FieldNumbers> {
    let mut map = FieldNumbers::new(config.get_soft_deletes_field(), config.get_parent_field())?;
    for info in segment_infos.iter() {
      let fis = read_field_infos(info)?;
      for fi in fis.iter() {
        map.add_or_get(fi)?;
      }
    }

    Ok(map)
  }
  /// Borrows the live settings after checking the writer is open. Changes made
  /// through live setters affect this writer.
  pub fn get_config(&self) -> Result<&impl LiveIndexWriterConfig<Directory = D>> {
    self.do_ensure_open(false)?;
    Ok(&self.config.base)
  }
  /// With commit on close enabled, reject an unfinished prepared commit before
  /// claiming shutdown. Flush, wait for merges and commit, then use rollback
  /// cleanup to release resources on either success or failure.
  fn shut_down(&self) -> Result<()>
  where
    D: 'static,
  {
    if self.commit_lock.lock().pending_commit.borrow().is_some() {
      return Err(LuceneError::illegal_state(
        "cannot close: prepareCommit was already called with no corresponding call to commit",
      ));
    }
    // Only one thread may flush and commit the writer on shutdown.
    if self.should_close(true) {
      let mut result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
        if self.info_stream.is_enabled("IW") {
          self.info_stream.message("IW", "now flush at close")?;
        }
        self.flush_with_apply_merge_deletes(true, true)?;
        self.wait_for_merges()?;
        self.commit_internal(&*self.config.get_merge_policy())?;
        Ok(())
      }));
      if !matches!(&result, Ok(Ok(()))) {
        let rollback_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
          // Roll back on failure so the writer releases the index even if closing the commit
          // failed.
          self.rollback_internal(None)
        }));
        result.add_suppressed(
          rollback_result,
          "panic while rolling back after shutdown failure",
        );
        return unwrap_caught_result!(result);
      }
      // The commit succeeded. Use the rollback path to close the writer and release the lock.
      self.rollback_internal(None)?;
    }
    Ok(())
  }
  /// Closes the writer and releases its write lock. Stop concurrent changes before
  /// calling this method. Reuse a writer when possible because closing can be costly.
  ///
  /// With [`LiveIndexWriterConfig::get_commit_on_close`] enabled, close flushes
  /// changes, waits for merges and commits. An outstanding prepared commit causes
  /// [`LuceneErrorKind::IllegalState`] before shutdown starts. Finish the commit or
  /// roll back explicitly. If flushing, merging or committing fails, the writer
  /// attempts rollback and changes may be lost. See [`Self::commit`] for storage
  /// write-cache considerations.
  ///
  /// With commit on close disabled, close rolls back uncommitted changes.
  pub fn close(&self) -> Result<()>
  where
    D: 'static,
  {
    #[cfg(test)]
    let _execution_scope =
      ExecutionScope::enter(ExecutionOwner::IndexWriter, ExecutionMethod::Close);
    if self.config.get_commit_on_close() {
      self.shut_down()?;
    } else {
      self.rollback()?;
    }
    Ok(())
  }

  // Claim the close operation unless the writer is already closed. If another thread
  // is closing it, wait and retry only when wait_for_close is set.
  fn should_close(&self, wait_for_close: bool) -> bool {
    let mut inner = self.inner.lock();
    loop {
      if !self.closed.load(Ordering::SeqCst) {
        if !self.closing.load(Ordering::SeqCst) {
          // Claim shutdown while holding the inner mutex.
          self.closing.store(true, Ordering::SeqCst);
          return true;
        } else if !wait_for_close {
          return false;
        } else {
          // Wait for the other closer and recheck both flags after waking.
          self.do_wait(&mut inner);
        }
      } else {
        return false;
      }
    }
  }

  /// Returns a shared handle to the original directory supplied by the caller.
  pub fn get_directory(&self) -> Arc<D> {
    self.directory_orig.clone()
  }
  /// Queues a single delete operation matching any supplied term. The iterator
  /// is collected before the batch is submitted, so all its terms share one
  /// sequence number. Returns that number after processing any required events.
  ///
  /// # Errors
  ///
  /// Propagates writer state, index corruption and I/O errors.
  pub fn delete_documents_with_terms<I>(&self, terms: I) -> Result<i64>
  where
    D: 'static,
    I: IntoIterator<Item = Term>,
  {
    #[cfg(test)]
    let _execution_scope =
      ExecutionScope::enter(ExecutionOwner::IndexWriter, ExecutionMethod::Operation);
    self.do_ensure_open(true)?;
    let terms = terms.into_iter().collect();
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
      let seq =
        self.maybe_process_events(self.doc_writer.delete_terms(&self.config.base, terms)?)?;
      Ok(seq)
    }));

    if res.is_err() {
      self.tragic_event(&res, "deleteDocuments(Term..)", None)?;
    }
    unwrap_caught_result!(res)
  }
  /// Deletes documents matching any supplied query as a single operation. Use
  /// [`queries!`](crate::queries!) to combine concrete query types. A match-all
  /// query routes the entire batch through [`Self::delete_all`]. Otherwise the
  /// queries are queued together. Returns the sequence number of the operation.
  ///
  /// # Errors
  ///
  /// Propagates writer state, index corruption and I/O errors.
  pub fn delete_documents_with_queries<I>(&self, queries: I) -> Result<i64>
  where
    D: 'static,
    I: IntoIterator<Item = Query>,
  {
    self.do_ensure_open(true)?;
    let queries: Vec<Query> = queries.into_iter().collect();

    // Any match-all clause makes the whole batch equivalent to delete_all (LUCENE-6379).
    for query in &queries {
      if matches!(query, Query::MatchAllDocs(_)) {
        return self.delete_all();
      }
    }

    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
      let seq0 = self.doc_writer.delete_queries(&self.config.base, queries)?;
      let seq = self.maybe_process_events(seq0)?;
      Ok(seq)
    }));

    if res.is_err() {
      self.tragic_event(&res, "deleteDocuments(Query..)", None)?;
    }
    unwrap_caught_result!(res)
  }

  /// Adds a document with the default similarity and returns its sequence number.
  /// An indexing failure can leave the document absent. A partially completed merge
  /// can leave a non-compound segment even when compound files are enabled.
  ///
  /// Indexing may [flush](Self::flush) buffered documents and trigger merges chosen
  /// by the [`MergePolicy`]. Allow temporary disk space for the segments being
  /// merged. Open readers can keep old segments alive, increasing that requirement.
  /// See [`Self::force_merge`] for space estimates.
  ///
  /// Pass an owned document to consume its fields or `&mut Document` to retain it.
  /// Indexing still resets, consumes and closes token streams. An explicit stream
  /// must support reset after close to be reused. Reader values are taken from
  /// their fields and must be replaced before indexing again. A failure does not
  /// restore the previous state of fields or streams.
  ///
  /// # Errors
  ///
  /// A term longer than [`MAX_TERM_LENGTH`] bytes causes
  /// [`LuceneErrorKind::IllegalArgument`]. Index corruption and I/O errors are
  /// also propagated.
  pub fn add_document<DF>(&self, doc: DF) -> Result<i64>
  where
    DF: IndexingDocument,
    D: 'static,
  {
    self.add_document_with_similarity(doc, get_default_similarity().as_ref())
  }

  /// Like [`Self::add_document`], using the supplied similarity to encode norms.
  ///
  /// The similarity is borrowed only for this operation. Use a compatible norm
  /// encoding for all documents of a field and for the search similarity.
  pub fn add_document_with_similarity<DF, S>(&self, doc: DF, similarity: &S) -> Result<i64>
  where
    S: Similarity,
    DF: IndexingDocument,
    D: 'static,
  {
    self.update_documents(None, [doc], similarity)
  }

  /// Adds a block of documents atomically and returns its sequence number. The
  /// documents receive consecutive IDs during indexing. A reader sees the whole
  /// addition or none of it.
  ///
  /// A multi-document addition marks the segment as containing blocks. That flag
  /// alone does not identify individual boundaries. With a configured parent field,
  /// the writer marks the last document in each block. Indexes created with major
  /// version 10 or later require a parent field to combine index sorting with
  /// multi-document blocks.
  ///
  /// Keep application markers needed by grouping and block joins intact. Deleting
  /// a marker can break those operations. To extend a block, reindex it as a unit.
  /// Merges can renumber documents and discard deleted children. External splitting
  /// or reordering tools must respect block boundaries to preserve joins.
  ///
  /// See [`Self::add_document`] for failure behavior, flushing, merge space and
  /// indexing errors. Errors from iterating the block are also propagated.
  pub fn add_documents<DI>(&self, docs: DI) -> Result<i64>
  where
    DI: IntoFallibleIterator<Item: IndexingDocument>,
    D: 'static,
  {
    self.add_documents_with_similarity(docs, get_default_similarity().as_ref())
  }

  /// Like [`Self::add_documents`], using the supplied similarity to encode norms.
  ///
  /// The similarity is borrowed only for this operation. Use a compatible norm
  /// encoding for all documents of a field and for the search similarity.
  pub fn add_documents_with_similarity<DI, S>(&self, docs: DI, similarity: &S) -> Result<i64>
  where
    S: Similarity,
    DI: IntoFallibleIterator<Item: IndexingDocument>,
    D: 'static,
  {
    self.update_documents(None, docs, similarity)
  }
  /// Adds one document and, when `del_term` is present, deletes earlier documents
  /// matching it in the same atomic operation. Passing `None` skips the delete.
  /// Returns the operation sequence number. See [`Self::add_document`] for indexing
  /// errors and field reuse.
  pub fn update_document_with_term<T, DF>(&self, del_term: T, docs: DF) -> Result<i64>
  where
    T: Into<Option<Term>>,
    DF: IndexingDocument,
    D: 'static,
  {
    self.update_document_with_term_and_similarity(del_term, docs, get_default_similarity().as_ref())
  }

  /// Like [`Self::update_document_with_term`], using the supplied similarity to encode norms.
  ///
  /// The similarity is borrowed only for this operation. Use a compatible norm
  /// encoding for all documents of a field and for the search similarity.
  pub fn update_document_with_term_and_similarity<T, DF, S>(
    &self,
    del_term: T,
    docs: DF,
    similarity: &S,
  ) -> Result<i64>
  where
    S: Similarity,
    T: Into<Option<Term>>,
    DF: IndexingDocument,
    D: 'static,
  {
    let del_node = del_term
      .into()
      .map(|t| Arc::new(DocumentsWriterDeleteQueue::new_node_with_term(t)));

    self.update_documents(del_node, [docs], similarity)
  }
  /// Atomically adds a block and deletes earlier documents matching `del_term`
  /// when supplied. Passing `None` adds the block without a delete. Returns one
  /// sequence number for the operation. See [`Self::add_documents`] for document
  /// ordering and errors. This API is experimental.
  pub fn update_documents_with_term<T, DI>(&self, del_term: T, docs: DI) -> Result<i64>
  where
    T: Into<Option<Term>>,
    DI: IntoFallibleIterator<Item: IndexingDocument>,
    D: 'static,
  {
    self.update_documents_with_term_and_similarity(
      del_term,
      docs,
      get_default_similarity().as_ref(),
    )
  }

  /// Like [`Self::update_documents_with_term`], using the supplied similarity to encode norms.
  ///
  /// The similarity is borrowed only for this operation. Use a compatible norm
  /// encoding for all documents of a field and for the search similarity.
  pub fn update_documents_with_term_and_similarity<T, DI, S>(
    &self,
    del_term: T,
    docs: DI,
    similarity: &S,
  ) -> Result<i64>
  where
    S: Similarity,
    T: Into<Option<Term>>,
    DI: IntoFallibleIterator<Item: IndexingDocument>,
    D: 'static,
  {
    let del_node = del_term
      .into()
      .map(|t| Arc::new(DocumentsWriterDeleteQueue::new_node_with_term(t)));

    self.update_documents(del_node, docs, similarity)
  }
  /// Like [`Self::update_documents_with_term`], using an optional query to select
  /// earlier documents for deletion. The replacement is a block of documents.
  pub fn update_documents_with_query<T, DI>(&self, del_query: T, docs: DI) -> Result<i64>
  where
    T: Into<Option<Query>>,
    DI: IntoFallibleIterator<Item: IndexingDocument>,
    D: 'static,
  {
    self.update_documents_with_query_and_similarity(
      del_query,
      docs,
      get_default_similarity().as_ref(),
    )
  }

  /// Like [`Self::update_documents_with_query`], using the supplied similarity to encode norms.
  ///
  /// The similarity is borrowed only for this operation. Use a compatible norm
  /// encoding for all documents of a field and for the search similarity.
  pub fn update_documents_with_query_and_similarity<T, DI, S>(
    &self,
    del_query: T,
    docs: DI,
    similarity: &S,
  ) -> Result<i64>
  where
    S: Similarity,
    T: Into<Option<Query>>,
    DI: IntoFallibleIterator<Item: IndexingDocument>,
    D: 'static,
  {
    let del_node = del_query
      .into()
      .map(|q| Arc::new(DocumentsWriterDeleteQueue::new_node_with_query(q)));

    self.update_documents(del_node, docs, similarity)
  }

  /// Indexes a document block and queues the optional delete or doc values update
  /// against preceding documents. Processes pending events before returning the
  /// sequence number assigned to the operation.
  fn update_documents<DI, S>(
    &self,
    del_node: Option<Arc<Node>>,
    docs: DI,
    similarity: &S,
  ) -> Result<i64>
  where
    S: Similarity,
    DI: IntoFallibleIterator<Item: IndexingDocument>,
    D: 'static,
  {
    #[cfg(test)]
    let _execution_scope =
      ExecutionScope::enter(ExecutionOwner::IndexWriter, ExecutionMethod::Operation);
    self.do_ensure_open(true)?;
    let mut success = false;
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
      let body_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
          let seq0 = self
            .doc_writer
            .update_documents(docs, del_node, self, similarity)?;
          self.maybe_process_events(seq0)
        }));
      if body_result.is_err() {
        self.tragic_event(&body_result, "updateDocuments", None)?;
      }
      let seq_no = unwrap_caught_result!(body_result)?;
      success = true;
      Ok(seq_no)
    }));

    if !success {
      if self.info_stream.is_enabled("IW") {
        self
          .info_stream
          .message("IW", "encountered an error while updating a document")?;
      }
      self.maybe_close_on_tragic_event(None)?;
    }
    unwrap_caught_result!(res)
  }
  /// Atomically adds a block and applies the supplied doc values updates to older
  /// documents matching `term`. This can mark previous versions as obsolete while
  /// retaining them in the index. The writer does not hard-delete them. Readers
  /// observe the new block and the updates together.
  ///
  /// Supply at least one update. See [`Self::update_doc_values`] for supported
  /// fields and [`Self::add_documents`] for block ordering and indexing errors.
  /// Returns the sequence number of the combined operation.
  pub fn soft_update_documents<T, DF, Updates>(
    &self,
    term: T,
    docs: DF,
    soft_deletes: Updates,
  ) -> Result<i64>
  where
    T: Into<Arc<Term>>,
    DF: IntoFallibleIterator<Item: IndexingDocument>,
    D: 'static,
    Updates: IntoIterator<Item = Fields>,
  {
    self.soft_update_documents_with_similarity(
      term,
      docs,
      soft_deletes,
      get_default_similarity().as_ref(),
    )
  }

  /// Like [`Self::soft_update_documents`], using the supplied similarity to encode norms.
  ///
  /// The similarity is borrowed only for this operation. Use a compatible norm
  /// encoding for all documents of a field and for the search similarity.
  pub fn soft_update_documents_with_similarity<T, DF, Updates, S>(
    &self,
    term: T,
    docs: DF,
    soft_deletes: Updates,
    similarity: &S,
  ) -> Result<i64>
  where
    S: Similarity,
    T: Into<Arc<Term>>,
    DF: IntoFallibleIterator<Item: IndexingDocument>,
    D: 'static,
    Updates: IntoIterator<Item = Fields>,
  {
    let soft_deletes: smallvec::SmallVec<Fields, 1> = soft_deletes.into_iter().collect();
    if soft_deletes.is_empty() {
      return Err(LuceneError::illegal_argument(
        "at least one soft delete must be present",
      ));
    }

    let updates = self.build_doc_values_update(Some(term), soft_deletes)?;
    let node = DocumentsWriterDeleteQueue::new_node_with_doc_values(updates);
    self.update_documents(Some(Arc::new(node)), docs, similarity)
  }
  /// Tries to delete one document by its ID in a reader snapshot. Use a
  /// near-real-time reader from [`open_from_writer`](crate::core::index::directory_reader::open_from_writer)
  /// on this writer. The document must belong to the supplied snapshot.
  ///
  /// Returns a sequence number if the segment is still live and has a pooled
  /// entry, including when the document was already deleted. Returns `-1` when
  /// either lookup fails, for example after a merge. To reach later additions or
  /// retry without a snapshot ID, delete by term or query.
  pub fn try_delete_document<IR>(&self, reader: IR, doc_id: i32) -> Result<i64>
  where
    IR: IndexReader,
    IndexReaderContextType<IR>: IndexReaderContext<LeafReader = DefaultLeafReader<D>>,
  {
    let mut inner = self.inner.lock();
    self.try_modify_document(reader, doc_id, &DocModifierImpl1, &mut inner)
  }

  /// Tries to update doc values for one document identified by its ID in a
  /// near-real-time reader from [`open_from_writer`](crate::core::index::directory_reader::open_from_writer).
  /// An absent field value clears that field on this document. The modifier does
  /// not filter out soft-deleted documents, so clearing the soft-delete marker
  /// can restore a version that is still present.
  ///
  /// Returns the sequence number on success or `-1` if the segment is no longer
  /// live or lacks a pooled entry. Resolve the ID again in a fresh reader before
  /// retrying. To target documents added after the snapshot, use
  /// [`Self::update_doc_values`] with a term.
  pub fn try_update_doc_value<IR, Updates>(
    &self,
    reader: IR,
    doc_id: i32,
    fields: Updates,
  ) -> Result<i64>
  where
    IR: IndexReader,
    IndexReaderContextType<IR>: IndexReaderContext<LeafReader = DefaultLeafReader<D>>,
    Updates: IntoIterator<Item = Fields>,
  {
    let fields: smallvec::SmallVec<Fields, 1> = fields.into_iter().collect();
    let mut inner = self.inner.lock();
    let dv_updates = self.build_doc_values_update(None::<Arc<Term>>, fields)?;
    let modifier = DocModifierImpl2 { dv_updates };
    self.try_modify_document(reader, doc_id, &modifier, &mut inner)
  }

  fn try_modify_document<DM, IR>(
    &self,
    reader: IR,
    doc_id: i32,
    to_apply: &DM,
    inner: &mut Inner<D>,
  ) -> Result<i64>
  where
    DM: DocModifier,
    IR: IndexReader,
    IndexReaderContextType<IR>: IndexReaderContext<LeafReader = DefaultLeafReader<D>>,
  {
    use crate::core::index::reader_util::ReaderUtil;

    let context = reader.get_context()?;
    let leaves = context.leaves()?;
    // Locate the leaf in this context and subtract its document base. A standalone
    // leaf has base zero. A composite context can have a nonzero leaf base.
    let sub_index = ReaderUtil::sub_index_with_leaves(doc_id, leaves);
    let leaf_ctx = &leaves[sub_index];
    let leaf_reader = leaf_ctx.reader();
    let leaf_doc_id = doc_id - leaf_ctx.doc_base as i32;
    debug_assert!(leaf_doc_id >= 0);
    debug_assert!(leaf_doc_id < leaf_reader.max_doc()?);

    let info_id = leaf_reader.get_original_segment_info_id();
    // Scan the live segment list by ID. This is linear in the usually small segment count.
    // The segment may already have been merged away since the reader opened.
    if let Some(info) = inner.segment_infos.index_of_live(info_id) {
      let rld_opt = self.get_pooled_instance(info, false)?;
      if let Some(rld) = rld_opt {
        let _guard = self.buffered_updates_stream_lock.lock();
        // Keep the modifier and sequence assignment under the update stream lock.
        // Both modifiers operate on the rebased document ID.
        to_apply.run(leaf_doc_id, info_id, &rld, self, inner)?;
        return Ok(self.doc_writer.get_next_sequence_number());
      }
    }
    Ok(-1)
  }

  /// Drops a fully deleted segment unless a registered merge owns it.
  pub(crate) fn drop_deleted_segment(&self, seg_id: &str, inner: &mut Inner<D>) -> Result<()> {
    // Leave a merging segment in the reader pool for merge cleanup.
    if inner.merging_segments.contains(seg_id) {
      // Do not release this segment's document reservation here.
      return Ok(());
    }

    // Retain the SegmentInfo before either collection can remove its last entry.
    // This also covers a segment that has already moved from the live list to the retained map
    // while ReaderPool still holds it.
    let segment_info = inner
      .segment_infos
      .index_of(seg_id)
      .map(|sci| Arc::clone(&sci.info));
    // Removal from either the live list or the pool can release the reservation.
    // Combine the results so repeated calls never subtract the same documents twice.
    let mut drop_pending_docs = inner.segment_infos.remove_with_id(seg_id);
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      // Dropping the reader can fail after the segment was removed. Adjust the pending
      // document count outside this block so it is updated before propagating an error.
      let dropped_reader = self.reader_pool.drop(seg_id, &mut inner.segment_infos)?;
      drop_pending_docs |= dropped_reader;
      Ok(())
    }));

    if drop_pending_docs {
      let segment_info = segment_info.ok_or_else(|| {
        LuceneError::illegal_state(format!(
          "segment info is missing while dropping fully deleted segment {seg_id}"
        ))
      })?;
      self.adjust_pending_num_docs(-i64::from(segment_info.max_doc()?));
    }
    unwrap_caught_result!(res)
  }
  /// Atomically adds one document and applies doc values updates to older documents
  /// matching `term`. This can mark previous versions as soft-deleted while keeping
  /// them in the index. The new document is outside the update limit even when it
  /// also matches the term.
  ///
  /// Supply at least one update. Returns one sequence number for the operation.
  /// See [`Self::update_doc_values`] and [`Self::add_document`] for field constraints
  /// and indexing errors.
  pub fn soft_update_document<T, DF, Updates>(
    &self,
    term: T,
    docs: DF,
    soft_deletes: Updates,
  ) -> Result<i64>
  where
    T: Into<Arc<Term>>,
    DF: IndexingDocument,
    D: 'static,
    Updates: IntoIterator<Item = Fields>,
  {
    self.soft_update_document_with_similarity(
      term,
      docs,
      soft_deletes,
      get_default_similarity().as_ref(),
    )
  }

  /// Like [`Self::soft_update_document`], using the supplied similarity to encode norms.
  ///
  /// The similarity is borrowed only for this operation. Use a compatible norm
  /// encoding for all documents of a field and for the search similarity.
  pub fn soft_update_document_with_similarity<T, DF, Updates, S>(
    &self,
    term: T,
    docs: DF,
    soft_deletes: Updates,
    similarity: &S,
  ) -> Result<i64>
  where
    S: Similarity,
    T: Into<Arc<Term>>,
    DF: IndexingDocument,
    D: 'static,
    Updates: IntoIterator<Item = Fields>,
  {
    let soft_deletes: smallvec::SmallVec<Fields, 1> = soft_deletes.into_iter().collect();
    if soft_deletes.is_empty() {
      return Err(LuceneError::illegal_argument(
        "at least one soft delete must be present",
      ));
    }

    let updates = self.build_doc_values_update(Some(term), soft_deletes)?;
    let node = DocumentsWriterDeleteQueue::new_node_with_doc_values(updates);
    self.update_documents(Some(Arc::new(node)), [docs], similarity)
  }

  /// Sets the numeric doc value of `field` to `value` for every document matching
  /// `term`. Returns the operation sequence number.
  ///
  /// # Errors
  ///
  /// The field must already exist, have numeric doc values only and be absent from
  /// the index sort. Writer state, index corruption and I/O errors are propagated.
  pub fn update_numeric_doc_value<T, F>(&self, term: T, field: F, value: i64) -> Result<i64>
  where
    T: Into<Arc<Term>>,
    F: Into<String>,
    D: 'static,
  {
    #[cfg(test)]
    let _execution_scope =
      ExecutionScope::enter(ExecutionOwner::IndexWriter, ExecutionMethod::Operation);
    let field = field.into();
    self.do_ensure_open(true)?;

    self
      .global_field_number_map
      .lock()
      .verify_or_create_dv_only_field(&field, &DocValuesType::Numeric, true)?;

    if self.config.get_index_sort_fields().contains(&field) {
      return Err(LuceneError::illegal_argument(format!(
        "cannot update docvalues field involved in the index sort, field={}, sort={}",
        field,
        match self.config.get_index_sort() {
          Some(s) => s.to_string(),
          None => "<None>".to_string(),
        }
      )));
    }

    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      let dv_update = DocValuesUpdate::new(
        DocValuesType::Numeric,
        term,
        field,
        MAX_INT,
        DocValuesUpdateEnum::Numeric(NumericDocValuesUpdate::new(Some(value))),
      );
      let seq = self
        .doc_writer
        .update_doc_values(&self.config.base, vec![dv_update])?;
      self.maybe_process_events(seq)
    }));

    if res.is_err() {
      self.tragic_event(&res, "updateNumericDocValue", None)?;
    }
    unwrap_caught_result!(res)
  }

  /// Replaces the binary doc value of `field` with the supplied bytes for all
  /// documents matching `term`. Returns the operation sequence number.
  ///
  /// # Errors
  ///
  /// The field must already exist with binary doc values only. Writer state,
  /// index corruption and I/O errors are propagated.
  pub fn update_binary_doc_value<T, F, B>(&self, term: T, field: F, value: B) -> Result<i64>
  where
    T: Into<Arc<Term>>,
    F: Into<String>,
    D: 'static,
    B: Into<BytesRef<Vec<u8>>>,
  {
    let value = value.into();
    #[cfg(test)]
    let _execution_scope =
      ExecutionScope::enter(ExecutionOwner::IndexWriter, ExecutionMethod::Operation);
    let field = field.into();
    self.do_ensure_open(true)?;

    self
      .global_field_number_map
      .lock()
      .verify_or_create_dv_only_field(&field, &DocValuesType::Binary, true)?;

    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      let dv_update = DocValuesUpdate::new(
        DocValuesType::Binary,
        term,
        field,
        MAX_INT,
        DocValuesUpdateEnum::Binary(BinaryDocValuesUpdate::new(Some(value))),
      );
      let seq = self
        .doc_writer
        .update_doc_values(&self.config.base, vec![dv_update])?;
      self.maybe_process_events(seq)
    }));

    if res.is_err() {
      self.tragic_event(&res, "updateBinaryDocValue", None)?;
    }
    unwrap_caught_result!(res)
  }

  /// Queues `updates` as a single operation for documents matching `term`. Each
  /// field applies the same value to every match. A missing value clears the field.
  /// Returns the operation sequence number.
  ///
  /// # Errors
  ///
  /// The batch accepts numeric (`i64`) and binary doc values. It can register a new
  /// field. Existing fields must have only doc values of the requested type.
  /// Index sort fields cannot be updated. Writer state, index corruption and I/O
  /// errors are propagated.
  pub fn update_doc_values<T, Updates>(&self, term: T, updates: Updates) -> Result<i64>
  where
    T: Into<Arc<Term>>,
    D: 'static,
    Updates: IntoIterator<Item = Fields>,
  {
    self.do_ensure_open(true)?;
    let dv_updates = self.build_doc_values_update(Some(term), updates)?;

    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      let seq = self
        .doc_writer
        .update_doc_values(&self.config.base, dv_updates)?;
      self.maybe_process_events(seq)
    }));

    if res.is_err() {
      self.tragic_event(&res, "updateDocValues", None)?;
    }
    unwrap_caught_result!(res)
  }

  fn build_doc_values_update<T, Updates>(
    &self,
    term: Option<T>,
    updates: Updates,
  ) -> Result<Vec<DocValuesUpdate>>
  where
    T: Into<Arc<Term>>,
    Updates: IntoIterator<Item = Fields>,
  {
    let term = term.map(Into::into);
    let updates = updates.into_iter();
    let mut dv_updates = Vec::with_capacity(updates.size_hint().0);

    for mut f in updates {
      let name = f.name();
      let field_type = f.field_type();
      let dv_type = *field_type.doc_values_type();
      if dv_type == DocValuesType::None {
        return Err(LuceneError::illegal_argument(format!(
          "can only update NUMERIC or BINARY fields! field={}",
          name
        )));
      }
      // Register an unknown field or check its existing doc values schema. This
      // step precedes the sort-field check and conversion of the supplied value.
      self
        .global_field_number_map
        .lock()
        .verify_or_create_dv_only_field(name, &dv_type, false)?;

      if self.config.get_index_sort_fields().contains(name) {
        return Err(LuceneError::illegal_argument(format!(
          "cannot update docvalues field involved in the index sort, field={}, sort={}",
          name,
          match self.config.get_index_sort() {
            Some(s) => s.to_string(),
            None => "<None>".to_string(),
          }
        )));
      }

      let sub_update = match dv_type {
        DocValuesType::Numeric => {
          let value = match f.numeric_value()? {
            Some(Number::I64(value)) => Some(value),
            Some(value) => {
              return Err(LuceneError::illegal_argument(format!(
                "numeric docvalues update for field={} requires an i64 value, got {:?}",
                name, value
              )));
            },
            None => None,
          };
          DocValuesUpdateEnum::Numeric(NumericDocValuesUpdate::new(value))
        },
        DocValuesType::Binary => {
          let bytes = f.take_binary_value()?;
          DocValuesUpdateEnum::Binary(BinaryDocValuesUpdate::new(bytes))
        },
        _ => {
          return Err(LuceneError::illegal_argument(format!(
            "can only update NUMERIC or BINARY fields: field={}, type={:?}",
            name, dv_type
          )));
        },
      };

      let name = match f {
        Fields::NumericDocValues(field) => field.parent_field.name.into_owned(),
        Fields::BinaryDocValues(field) => field.parent_field.name.into_owned(),
        field => field.name().to_owned(),
      };
      let update_term = if dv_updates.is_empty() {
        None
      } else {
        term.clone()
      };
      dv_updates.push(DocValuesUpdate::new_with_optional_term(
        dv_type,
        update_term,
        name,
        MAX_INT,
        sub_update,
      ));
    }
    if let Some(first) = dv_updates.first_mut() {
      first.term = term;
    }
    Ok(dv_updates)
  }

  /// Returns an owned snapshot of names registered in the global field-number map.
  pub fn get_field_names(&self) -> HashSet<String> {
    // Copy names while holding the map lock so the result can outlive the guard.
    self
      .global_field_number_map
      .lock()
      .get_field_names()
      .map(str::to_owned)
      .collect()
  }

  #[cfg(test)]
  pub fn get_segment_count(&self) -> usize {
    let inner = self.inner.lock();
    inner.segment_infos.size()
  }

  #[cfg(test)]
  pub fn get_num_buffered_documents(&self) -> i32 {
    self.doc_writer.get_num_docs()
  }
  // Exposes the buffered term-delete count to tests.
  #[cfg(test)]
  pub fn get_buffered_delete_terms_size(&self) -> Result<i32> {
    self.doc_writer.get_buffered_delete_terms_size()
  }
  /// Returns whether the writer has buffered changes that may include deletions,
  /// pending reader-pool deletions or segments reporting deletions. A positive
  /// result need not mean a document was deleted. Unmatched term or query deletes
  /// and buffered doc values updates can also make this true.
  pub fn has_deletions(&self) -> Result<bool> {
    let inner = self.inner.lock();
    self.ensure_open()?;
    if self.buffered_updates_stream.any() || self.doc_writer.any_deletions() || {
      self.reader_pool.any_deletions(&inner.segment_infos)?
    } {
      return Ok(true);
    }

    for info in inner.segment_infos.iter() {
      if info.has_deletions() {
        return Ok(true);
      }
    }

    Ok(false)
  }

  #[cfg(test)]
  pub(crate) fn max_doc(&self, i: i32) -> i32 {
    let inner = self.inner.lock();
    if i >= 0 && (i as usize) < inner.segment_infos.size() {
      inner
        .segment_infos
        .info(i as usize)
        .expect("segment info not found")
        .info
        .max_doc()
        .expect("max doc failed")
    } else {
      -1
    }
  }

  #[cfg(test)]
  pub fn get_flush_count(&self) -> i32 {
    self.flush_count.load(Ordering::SeqCst)
  }

  #[cfg(test)]
  pub fn get_flush_deletes_count(&self) -> i32 {
    self.flush_deletes_count.load(Ordering::SeqCst)
  }
  #[cfg(test)]
  pub fn flush_count(&self) -> i32 {
    self.flush_count.load(Ordering::SeqCst)
  }

  #[cfg(test)]
  pub fn flush_deletes_count(&self) -> i32 {
    self.flush_deletes_count.load(Ordering::SeqCst)
  }

  /// Performs the expensive part of a merge outside the writer's inner mutex,
  /// reacquiring it for shared state and publication.
  fn merge_middle<P>(&self, merge: &mut OneMergeSR<D>, merge_policy: &P) -> Result<i32>
  where
    P: MergePolicy<D> + ?Sized,
  {
    let mut max_doc = -1;
    self.test_point("mergeMiddleStart")?;
    merge.check_aborted()?;

    let merge_directory = self
      .config
      .get_merge_scheduler()
      .wrap_for_merge(self.directory.clone())?;

    let context = IOContext::with_merge(merge.get_store_merge_info())?;

    let dir_wrapper = TrackingDirectoryWrapper::new(&merge_directory);
    // Close the merge readers on every exit until commit_merge takes over that responsibility.
    let mut success = false;
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i32> {
      merge.init_merge_readers(|sci_id: &Arc<str>| -> Result<MergeReaderSR<D>> {
        let rld = {
          let inner = self.inner.lock();
          let sci = inner.segment_infos.index_of(sci_id).ok_or_else(|| {
            LuceneError::illegal_state(format!("segment info with id={} not found", sci_id))
          })?;
          let rld_opt = self.get_pooled_instance(sci, true)?;
          match rld_opt {
            Some(v) => v,
            None => {
              return Err(LuceneError::illegal_state(
                "failed to get pooled instance for merge",
              ));
            },
          }
        };
        rld.set_is_merging();
        let reader = {
          let mut inner = self.inner.lock();
          let Inner {
            segment_infos,
            deleter,
            ..
          } = &mut *inner;
          let sci = segment_infos.index_of(sci_id).ok_or_else(|| {
            LuceneError::illegal_state(format!("segment info with id={} not found", sci_id))
          })?;
          rld.get_reader_for_merge(&context, sci, |reader| {
            deleter.inc_ref_files(reader.reader.get_segment_info().files_for_read()?.iter())
          })?
        };

        Ok(reader)
      })?;
      // Let the merge policy wrap each input and validate the resulting reader.
      let mut merge_readers = Vec::new();
      let soft_delete_count = new_counter(false);
      {
        let merge_reader = merge.get_merge_reader();
        merge_readers.reserve(merge_reader.len());
        for merge_reader in merge_reader.iter() {
          let reader = &merge_reader.reader;
          #[cfg(test)]
          let wrapped_reader = merge.wrap_for_merge_for_test(reader.clone())?;
          #[cfg(not(test))]
          let wrapped_reader = merge.wrap_for_merge(reader.clone())?;
          #[cfg(test)]
          let is_wrapped = wrapped_reader.is_wrapped();
          #[cfg(not(test))]
          let is_wrapped = !Arc::ptr_eq(reader, &wrapped_reader);
          self.validate_merge_reader(&wrapped_reader)?;
          let mut live_docs_wrapped_reader = None;
          if self.soft_deletes_enabled {
            // Only a wrapper can expose soft-deleted documents for retention.
            if is_wrapped {
              let hard_live_docs = merge_reader.hard_live_docs.as_ref();
              // When hard deletes are present, distinguish them from retained soft deletes.
              if let Some(hard_live_docs) = hard_live_docs {
                let wrapped_live_docs = wrapped_reader.get_live_docs()?;
                let hard_delete_counter = new_counter(false);
                self.count_soft_deletes(
                  &wrapped_reader,
                  wrapped_live_docs.as_ref(),
                  Some(hard_live_docs),
                  &soft_delete_count,
                  &hard_delete_counter,
                )?;
                let hard_delete_count: i32 = hard_delete_counter.get().try_convert()?;
                // Intersect the wrapper's live documents with the hard-live mask and
                // subtract any hard-deleted documents the wrapper had exposed.
                if hard_delete_count > 0 {
                  let hard_live_docs = hard_live_docs.clone();
                  let live_docs = match wrapped_live_docs {
                    Some(wrapped_live_docs) => {
                      FilterCodecReaderBits::mixed(hard_live_docs, wrapped_live_docs)
                    },
                    None => FilterCodecReaderBits::Single(hard_live_docs),
                  };
                  let num_docs = wrapped_reader.num_docs()? - hard_delete_count;
                  live_docs_wrapped_reader = Some((live_docs, num_docs));
                }
              } else {
                let carry_over_soft_deletes = reader.get_segment_info().get_soft_del_count()
                  - wrapped_reader.num_deleted_docs()?;
                debug_assert!(
                  carry_over_soft_deletes >= 0,
                  "carry-over soft-deletes must be positive"
                );
                debug_assert!(
                  self.assert_soft_deletes_count(&wrapped_reader, carry_over_soft_deletes)?
                );
                soft_delete_count.add_and_get(i64::from(carry_over_soft_deletes));
              }
            }
          }
          let wrapped_reader = match live_docs_wrapped_reader {
            Some((live_docs, num_docs)) => {
              wrap_live_docs(wrapped_reader, Some(live_docs), num_docs)
            },
            None => CodecReaderImpl::new(wrapped_reader),
          };
          merge_readers.push(wrapped_reader);
        }
      }

      // An explicit index sort takes precedence over optional merge reordering.
      let has_index_sort = self.config.get_index_sort().is_some();
      // Disable reordering if any input contains blocks and any input lacks a
      // parent field. These conditions need not occur in the same segment.
      let has_blocks_but_no_parent_field = {
        let mut any_block = false;
        let mut any_parent_missing = false;

        for r in &merge_readers {
          if r.get_metadata()?.get_has_blocks() {
            any_block = true;
          }

          if r.get_field_infos()?.get_parent_field().is_none() {
            any_parent_missing = true;
          }

          if any_block && any_parent_missing {
            break;
          }
        }
        any_block && any_parent_missing
      };

      let mut reorder_doc_maps = Vec::new();
      let new_merge_readers;
      if !has_index_sort && !has_blocks_but_no_parent_field {
        // Build a combined reader view so the merge hook can choose a document
        // permutation before the segment merger writes any files.
        let merged_view = wrap(merge_readers.clone())?;

        #[cfg(test)]
        let doc_map_opt = merge.reorder_for_test(&merged_view, self.directory.as_ref())?;
        #[cfg(not(test))]
        let doc_map_opt = merge.reorder(&merged_view, self.directory.as_ref())?;

        if let Some(doc_map) = doc_map_opt {
          reorder_doc_maps.reserve(merge_readers.len());
          let mut doc_base = 0;
          for reader in &merge_readers {
            let current_doc_base = doc_base;
            let max_doc = reader.max_doc()?;

            let dm = DocMapImpl1::new(doc_map.clone(), max_doc, current_doc_base);

            reorder_doc_maps.push(dm);
            doc_base += max_doc;
          }

          // Wrapping all inputs as one reordered reader can disable bulk merge paths.
          // Only pay that cost when the hook returns a permutation.
          let v = vec![ReorderedMergeCodecReader::B(wrap_with_doc_map(
            merged_view,
            doc_map,
            None,
          )?)];
          new_merge_readers = v
        } else {
          let mut v = Vec::with_capacity(merge_readers.len());
          for cr in merge_readers.into_iter() {
            v.push(ReorderedMergeCodecReader::A(cr));
          }
          new_merge_readers = v;
        }
      } else {
        let mut v = Vec::with_capacity(merge_readers.len());
        for cr in merge_readers.into_iter() {
          v.push(ReorderedMergeCodecReader::A(cr));
        }
        new_merge_readers = v;
      }

      let intra_merge_task_executor = self
        .config
        .get_merge_scheduler()
        .get_intra_merge_executor(merge)?;

      let doc_maps = {
        merge.check_aborted()?;
        let sci = merge
          .info
          .as_mut()
          .ok_or_else(|| LuceneError::illegal_state("merge segment info is missing"))?;
        let soft_delete_count = soft_delete_count.get().try_convert()?;
        sci.set_soft_del_count_without_check(soft_delete_count);
        let del_count = sci.get_del_count();
        let segment_info = Arc::get_mut(&mut sci.info)
          .ok_or_else(|| LuceneError::illegal_state("Arc not unique"))?;
        let mut merger = SegmentMerger::new(
          &new_merge_readers,
          segment_info,
          self.info_stream.clone(),
          &dir_wrapper,
          self.global_field_number_map.clone(),
          &context,
          intra_merge_task_executor,
        )?;
        validate_soft_del_count(
          del_count,
          merger.merge_state.segment_info.max_doc()?,
          soft_delete_count,
        )?;

        let doc_maps = if reorder_doc_maps.is_empty() {
          let mut v = Vec::with_capacity(merger.merge_state.doc_maps.len());
          for index in 0..merger.merge_state.doc_maps.len() {
            v.push(DocMapEnum2::A(merger.merge_state.doc_map(index)))
          }
          v
        } else {
          // The reordered composite reader presents one input to MergeState. Compose its single
          // compaction map with each original segment's reordering map.
          debug_assert!(merger.merge_state.doc_maps.len() == 1);
          let compaction_doc_map = merger.merge_state.doc_map(0);
          let len = reorder_doc_maps.len();
          let mut v = Vec::with_capacity(len);
          for rdm in reorder_doc_maps.into_iter() {
            v.push(DocMapEnum2::B(DocMapIMpl2::new(
              compaction_doc_map.clone(),
              rdm,
            )));
          }
          v
        };
        merge.stat.set_merge_start_time(Instant::now())?;
        // Merge the surviving documents into the output segment.
        if merger.should_merge()? {
          merger.merge()?;
        }
        merger
          .merge_state
          .segment_info
          .replace_files(dir_wrapper.take_created_files())?;
        if !merger.should_merge()? {
          // A merge with no surviving documents still has to remove the inputs from the index.
          debug_assert!(merger.merge_state.segment_info.max_doc()? == 0);
          success = self.commit_merge(merge, &doc_maps)?;
          return Ok(0);
        }
        doc_maps
      };

      let sci = merge
        .info
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("merge segment info is missing"))?;
      max_doc = sci.info.max_doc()?;
      #[cfg(test)]
      merge.stat.set_max_doc(max_doc);
      debug_assert!(max_doc > 0);

      // Decide on the compound layout before opening the merged reader so it reads
      // the correct set of files.
      let use_compound_file;
      {
        // Protect the segment list while the policy decides whether to use a compound file.
        let inner = self.inner.lock();
        use_compound_file = merge_policy.use_compound_file(&inner.segment_infos, sci, self)?;
      }
      if use_compound_file {
        success = false;
        let mut files_to_remove = None;

        // Track compound output through the lock-validating writer directory.
        // This bypasses the merge scheduler's throttled directory wrapper.
        let mut tracking_cfs_dir = TrackingDirectoryWrapper::new(self.directory.as_ref());

        // Limit the unique borrow of the output metadata to compound file creation.
        let cfs_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
          let sci = merge
            .info
            .as_mut()
            .ok_or_else(|| LuceneError::illegal_state("merge segment info is missing"))?;
          let segment_info = Arc::get_mut(&mut sci.info)
            .ok_or_else(|| LuceneError::illegal_state("Arc not unique"))?;

          let delete_new_files = IOConsumerImpl1::new(self);
          files_to_remove = Some(create_compound_file(
            &self.info_stream,
            &mut tracking_cfs_dir,
            segment_info,
            &context,
            delete_new_files,
          )?);

          success = true;
          Ok(())
        }));
        let mut cfs_aborted = false;
        let catch_result = match cfs_res {
          Ok(Ok(())) => Ok(Ok(())),
          cfs_res => {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
              let mut inner = self.inner.lock();
              if merge.is_aborted() {
                // Rollback may abort a merge during compound file creation. Still run
                // the cleanup below before returning.
                if self.info_stream.is_enabled("IW") {
                  self.info_stream.message(
                    "IW",
                    "encountered a merge-abort error while creating a compound file",
                  )?;
                }
                cfs_aborted = true;
                Ok(())
              } else {
                self.handle_merge_exception(cfs_res, merge, Some(&mut inner))
              }
            }))
          },
        };
        let finally_result = (|| -> Result<()> {
          if !success {
            if self.info_stream.is_enabled("IW") {
              self.info_stream.message(
                "IW",
                "encountered an error while creating a compound file during merge",
              )?;
            }
            // Discard the unreferenced files recorded for this failed merge output.
            let files = merge
              .info
              .as_ref()
              .ok_or_else(|| LuceneError::illegal_state("merge segment info is missing"))?
              .files_for_read()?;
            self.delete_new_files(files.iter(), None)?;
          }
          Ok(())
        })();
        IOUtils::finally_caught_result(catch_result, Ok(finally_result))?;
        if cfs_aborted {
          return Ok(0);
        }

        // Close the per-segment readers during cleanup if `delete_new_files` or
        // `commit_merge` fails.
        success = false;
        {
          let inner = self.inner.lock();
          // The original non-compound files have no checkpoint references yet.
          // They can be removed once the compound file has been built.
          let files_to_remove = files_to_remove.ok_or_else(|| {
            LuceneError::illegal_state("old merge files were not returned by CFS creation")
          })?;
          self.delete_new_files(files_to_remove.iter(), Some(&inner))?;
          if merge.is_aborted() {
            if self.info_stream.is_enabled("IW") {
              self
                .info_stream
                .message("IW", "abort merge after building CFS")?;
            }
            // The merge was aborted after conversion. Discard the compound output too.
            let files = merge
              .info
              .as_ref()
              .ok_or_else(|| LuceneError::illegal_state("merge segment info is missing"))?
              .files_for_read()?;
            self.delete_new_files(files.iter(), Some(&inner))?;
            return Ok(0);
          }
        }

        {
          let sci = merge
            .info
            .as_mut()
            .ok_or_else(|| LuceneError::illegal_state("merge segment info is missing"))?;
          let segment_info = Arc::get_mut(&mut sci.info)
            .ok_or_else(|| LuceneError::illegal_state("Arc not unique"))?;
          segment_info.set_use_compound_file(true);
        }
      } else {
        // Close the per-segment readers during cleanup if `commit_merge` fails.
        success = false;
      }
      // Reapply the hook after deciding the compound layout and before writing .si.
      let sci = merge
        .info
        .take()
        .ok_or_else(|| LuceneError::illegal_state("merge segment info is missing"))?;
      merge.set_merge_info(sci);

      // Write .si after optional compound conversion so it stays outside the
      // compound file and records the final layout in either case.
      let mut success2 = false;
      let sci = merge
        .info
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("merge segment info is missing"))?;
      {
        let write_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
          let segment_info = Arc::get_mut(&mut sci.info)
            .ok_or_else(|| LuceneError::illegal_state("Arc not unique"))?;

          // This write fixes the merged segment metadata on disk. Later changes to the
          // in-memory SegmentInfo would be lost on reopen.
          // TODO: Consider freezing the metadata once the segment info file has been written.
          self.config.get_codec().segment_info_format().write(
            self.directory.as_ref(),
            segment_info,
            &context,
          )?;

          success2 = true;
          Ok(())
        }));

        if !success2 {
          // Remove unreferenced output files if writing segment metadata failed.
          let files = sci.files_for_read()?;
          self.delete_new_files(files.iter(), None)?;
        }
        unwrap_caught_result!(write_res)?;
      }

      let merged_segment_warmer = self.config.get_merged_segment_warmer();
      if self.reader_pool.is_reader_pooling_enabled()
        && let Some(merged_segment_warmer) = merged_segment_warmer
      {
        let info = merge
          .info
          .as_ref()
          .ok_or_else(|| LuceneError::illegal_state("merge info is None"))?;
        let rld = self.get_pooled_instance(info, true)?.ok_or_else(|| {
          LuceneError::illegal_state("failed to get pooled instance for merged segment warmer")
        })?;
        let sr = {
          let mut inner = rld.inner.lock();
          readers_and_updates::get_reader(
            IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?,
            info,
            &mut inner,
            rld.index_created_version_major,
          )?
        };
        let warm_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
          merged_segment_warmer.warm(&sr)
        }));

        let finally_result = {
          let mut inner = self.inner.lock();
          match rld.release(sr.as_ref(), None) {
            Ok(()) => self.release(rld.as_ref(), &mut inner),
            Err(e) => Err(e),
          }
        };

        IOUtils::finally_caught_result(warm_result, Ok(finally_result))?;
      }

      if !self.commit_merge(merge, &doc_maps)? {
        // `commit_merge` returns `false` if the merge was aborted.
        return Ok(0);
      }
      success = true;
      Ok(0)
    }));
    // A successful commit already closed the readers.
    if !success {
      self.close_merge_readers(merge, true, false, None)?;
    }
    unwrap_caught_result!(res)?;
    Ok(max_doc)
  }
  fn add_merge_exception<CR>(&self, merge: &OneMerge<D, CR>, inner: Option<&mut Inner<D>>)
  where
    CR: CodecReader,
  {
    let inner = match inner {
      Some(inner) => inner,
      None => &mut *self.inner.lock(),
    };
    debug_assert!(merge.stat.has_exception());
    if !inner.merge_exceptions.contains(&merge.stat) && inner.merge_gen == merge.stat.merge_gen {
      inner.merge_exceptions.push(merge.stat.clone());
    }
  }

  pub(crate) fn new_segment_name(&self, inner: Option<&mut Inner<D>>) -> Arc<str> {
    // Reuse the caller's guard when available. Locking the writer mutex again would deadlock.
    let inner = match inner {
      Some(i) => i,
      None => &mut *self.inner.lock(),
    };

    // Persist the advanced counter on the next commit, including a commit on
    // close. Reusing a name after reopening could collide with files from a
    // concurrent merge.
    inner.change_count += 1;
    inner.segment_infos.changed();

    let counter = inner.segment_infos.counter;
    inner.segment_infos.counter += 1;
    let mut digits = [0; 14];
    let suffix = base36(counter, &mut digits).as_bytes();
    let mut name = [b'_'; 15];
    name[1..1 + suffix.len()].copy_from_slice(suffix);
    Arc::from(expect_invariant!(
      std::str::from_utf8(&name[..1 + suffix.len()]),
      "segment names are ASCII"
    ))
  }
  /// Asks the [`MergePolicy`] to reduce the selected segments to at most
  /// `max_num_segments` and waits for forced merges. The target must be positive.
  /// After flushing, the writer captures the current segments and marks pending
  /// and running merges for this request. Segments flushed later by concurrent
  /// writers are outside that selection and can require another call.
  ///
  /// This is expensive, especially for small targets. It is most useful on an
  /// index that is no longer changing. As a planning estimate, allow extra disk
  /// space of twice the index size without compound files or three times with
  /// them. For a 10 MB index these estimates are 20 MB and 30 MB of extra space.
  /// Actual use depends on the [`Codec`], deletions and retained readers. Reopening
  /// readers during the merge can pin intermediate segments and exceed these
  /// estimates. Expunging deletes can shrink the final index. A subsequent
  /// [`Self::commit`] lets the deletion policy release obsolete commits.
  ///
  /// # Errors
  ///
  /// A bad target, corruption, I/O failures and background merge failures can
  /// cause an error. Completed merges can remain in place even when later ones
  /// fail. A failed compound conversion can leave non-compound files for cleanup.
  /// The merge publishes a replacement for its inputs only after producing a
  /// usable output, or when all their documents can be dropped.
  pub fn force_merge(&self, max_num_segments: i32) -> Result<()>
  where
    D: 'static,
  {
    self.force_merge_with_wait(max_num_segments, true)
  }

  /// Flushes buffered documents and applies deletes, then waits for merges selected
  /// by the [`MergePolicy`] to reclaim deleted documents. The default
  /// [`TieredMergePolicy`](crate::core::index::tiered_merge_policy::TieredMergePolicy)
  /// considers segments with more than 10% reclaimable deletions that are not
  /// already merging. Other segments can retain deleted documents. Check
  /// [`IndexReader::num_deleted_docs`] before requesting this expensive operation.
  pub fn force_merge_deletes(&self) -> Result<()>
  where
    D: 'static,
  {
    self.force_merge_deletes_with_wait(true)
  }

  /// Like [`Self::force_merge_deletes`], with an option to wait for the merges
  /// registered by this request. With `do_wait` false a concurrent scheduler may
  /// continue in the background. A synchronous scheduler can still block.
  pub fn force_merge_deletes_with_wait(&self, do_wait: bool) -> Result<()>
  where
    D: 'static,
  {
    self.ensure_open()?;
    self.flush_with_apply_merge_deletes(true, true)?;

    if self.info_stream.is_enabled("IW") {
      self.info_stream.message(
        "IW",
        &format!("forceMergeDeletes: index now {}", self.seg_string(None)?),
      )?;
    }

    let merge_policy = self.config.get_merge_policy();
    let caching_merge_context = CachingMergeContext::new(self);
    let requested_merges = {
      let mut inner = self.inner.lock();
      let spec = merge_policy.find_forced_deletes_merges(
        &inner.segment_infos,
        Some(&inner),
        &caching_merge_context,
      )?;

      match spec {
        Some(spec) => {
          let merge_count = spec.merges.len();
          let mut merge_stats = Vec::new();
          for merge in spec.merges {
            match self.register_merge(merge, &mut inner)? {
              RegisterMergeResult::Registered(merge_stat) if do_wait => {
                if merge_stats.is_empty() {
                  merge_stats.reserve_exact(merge_count);
                }
                merge_stats.push(merge_stat);
              },
              _ => {},
            }
          }
          do_wait.then_some(merge_stats)
        },
        None => None,
      }
    };

    let merge_source = self.new_merge_source()?;
    self
      .config
      .get_merge_scheduler()
      .merge(merge_source, MergeTrigger::Explicit)?;

    if let Some(requested_merges) = requested_merges.filter(|_| do_wait) {
      let mut inner = self.inner.lock();
      loop {
        if let Some(t) = self.tragedy.get() {
          let mut error = LuceneError::illegal_state(
            "this writer hit an unrecoverable error; cannot complete forceMergeDeletes",
          );
          error.add_suppressed(t.clone());
          return Err(error);
        }

        // Check the requested merges individually so unrelated background merges do not prolong
        // this wait.
        let mut running = false;
        for merge_stat in &requested_merges {
          if inner
            .pending_merges
            .iter()
            .any(|merge| merge.stat == *merge_stat)
            || inner.running_merges.contains(merge_stat)
          {
            running = true;
          }

          if let Some(merge_error) = merge_stat
            .get_exception()
            .and_then(|result| result.caught_failure("panic from a background merge"))
          {
            let mut error = LuceneError::from(std::io::Error::other(format!(
              "background merge hit exception: {}",
              Self::segment_ids_to_string(&merge_stat.segments)
            )));
            error.add_suppressed(merge_error);
            return Err(error);
          }
        }

        if running {
          self.do_wait(&mut inner);
        } else {
          break;
        }
      }
    }

    // With a concurrent scheduler and do_wait disabled, deletion merges may still be running.
    Ok(())
  }
  /// Like [`Self::force_merge`], with an option to wait for forced merges. With
  /// `do_wait` false a concurrent scheduler may continue in the background.
  /// The initial flush and merge selection still run in the calling thread.
  pub fn force_merge_with_wait(&self, max_num_segments: i32, do_wait: bool) -> Result<()>
  where
    D: 'static,
  {
    self.ensure_open()?;

    if max_num_segments < 1 {
      return Err(LuceneError::illegal_argument(format!(
        "maxNumSegments must be >= 1; got {}",
        max_num_segments
      )));
    }

    if self.info_stream.is_enabled("IW") {
      self.info_stream.message(
        "IW",
        &format!("forceMerge: index now {}", self.seg_string(None)?),
      )?;
      self.info_stream.message("IW", "now flush at forceMerge")?;
    }

    self.flush_with_apply_merge_deletes(true, true)?;

    {
      let mut inner = self.inner.lock();

      self.reset_merge_exceptions(&mut inner);
      inner.segments_to_merge.clear();
      let segments_to_merge_capacity = {
        let Inner {
          segment_infos,
          pending_merges,
          running_merges,
          ..
        } = &*inner;
        segment_infos.size() + pending_merges.len() + running_merges.len()
      };
      inner.segments_to_merge.reserve(segments_to_merge_capacity);
      {
        let Inner {
          segment_infos,
          segments_to_merge,
          ..
        } = &mut *inner;
        for info in segment_infos.iter() {
          segments_to_merge.insert(info.info.get_id_key().to_string(), Some(true));
        }
      }

      inner.merge_max_num_segments = max_num_segments;

      // Include merges already queued or running in the forced merge request.
      let Inner {
        pending_merges,
        segments_to_merge,
        running_merges,
        ..
      } = &mut *inner;
      for merge in pending_merges.iter_mut() {
        merge.stat.set_max_num_segments(max_num_segments);
        if let Some(info_id) = merge.stat.info_id() {
          // Registration can precede output initialization. Track the output only
          // when merge initialization has assigned its segment ID.
          segments_to_merge.insert(info_id.to_string(), Some(true));
        }
      }

      for merge in running_merges.iter() {
        merge.set_max_num_segments(max_num_segments);
        if let Some(info_id) = merge.info_id() {
          // A running merge may lack an ID until `merge_init_` sets its segment info.
          segments_to_merge.insert(info_id.to_string(), Some(true));
        }
      }
    }

    self.maybe_merge_with_max_num_segments(
      &*self.config.get_merge_policy(),
      MergeTrigger::Explicit,
      max_num_segments,
    )?;

    if do_wait {
      let mut inner = self.inner.lock();
      loop {
        if let Some(t) = self.tragedy.get() {
          let mut error = LuceneError::illegal_state(
            "this writer hit an unrecoverable error; cannot complete forceMerge",
          );
          error.add_suppressed(t.clone());
          return Err(error);
        }

        if !inner.merge_exceptions.is_empty() {
          // Surface failures from background merges with a segment-count target.
          for merge in &inner.merge_exceptions {
            if merge.max_num_segments() != UNBOUNDED_MAX_MERGE_SEGMENTS {
              let mut error = LuceneError::from(std::io::Error::other(format!(
                "background merge returned an error: {}",
                Self::segment_ids_to_string(&merge.segments)
              )));
              if let Some(merge_error) = merge
                .get_exception()
                .and_then(|result| result.caught_failure("panic from a background merge"))
              {
                error.add_suppressed(merge_error);
              }
              return Err(error);
            }
          }
        }

        // Wait for pending and running merges with a segment-count target.
        if self.max_num_segments_merges_pending(&inner) {
          self.test_point("forceMergeBeforeWait")?;
          self.do_wait(&mut inner);
        } else {
          break;
        }
      }

      // Report closure during the wait so the caller cannot assume completion.
      self.ensure_open()?;
    }
    // Without waiting, a concurrent scheduler can finish the merges after this call.
    Ok(())
  }

  /// Returns whether any queued or running merge has a segment-count target.
  pub(crate) fn max_num_segments_merges_pending(&self, inner: &Inner<D>) -> bool {
    for merge in inner.pending_merges.iter() {
      if merge.stat.max_num_segments() != UNBOUNDED_MAX_MERGE_SEGMENTS {
        return true;
      }
    }

    for merge in inner.running_merges.iter() {
      if merge.max_num_segments() != UNBOUNDED_MAX_MERGE_SEGMENTS {
        return true;
      }
    }

    false
  }
  /// Asks the current [`MergePolicy`] for merges with [`MergeTrigger::Explicit`]
  /// and hands work to the scheduler when a specification is returned. The writer
  /// can select further merges on completion. This call does not wait for all
  /// background work to finish. It is usually only needed after policy changes.
  pub fn maybe_merge(&self) -> Result<()>
  where
    D: 'static,
  {
    self.maybe_merge_with_max_num_segments(
      &*self.config.get_merge_policy(),
      MergeTrigger::Explicit,
      UNBOUNDED_MAX_MERGE_SEGMENTS,
    )
  }

  fn maybe_merge_with_max_num_segments<P>(
    &self,
    merge_policy: &P,
    trigger: MergeTrigger,
    max_num_segments: i32,
  ) -> Result<()>
  where
    P: MergePolicy<D> + ?Sized,
    D: 'static,
  {
    self.do_ensure_open(false)?;
    if self
      .update_pending_merges(merge_policy, trigger, max_num_segments, None)?
      .is_some()
    {
      self.execute_merge(trigger)?;
    }
    Ok(())
  }

  pub(crate) fn execute_merge(&self, trigger: MergeTrigger) -> Result<()>
  where
    D: 'static,
  {
    let merge_source = self.new_merge_source()?;
    self
      .config
      .get_merge_scheduler()
      .merge(merge_source, trigger)
  }
  fn update_pending_merges<P>(
    &self,
    merge_policy: &P,
    trigger: MergeTrigger,
    max_num_segments: i32,
    inner: Option<&mut Inner<D>>,
  ) -> Result<Option<UpdatePendingMergesResult<D>>>
  where
    P: MergePolicy<D> + ?Sized,
  {
    // Log the configuration here in case the info stream was enabled after opening the writer.
    let inner = match inner {
      Some(i) => i,
      None => &mut *self.inner.lock(),
    };

    debug_assert!(max_num_segments == UNBOUNDED_MAX_MERGE_SEGMENTS || max_num_segments > 0);

    if !inner.merges.are_enabled() {
      return Ok(None);
    }

    // Do not register more merges after a fatal writer failure.
    if self.tragedy.get().is_some() {
      return Ok(None);
    }

    let caching_merge_context = CachingMergeContext::new(self);
    let mut spec_opt: Option<DefaultMergeSpecification<D>>;

    if max_num_segments != UNBOUNDED_MAX_MERGE_SEGMENTS {
      debug_assert!(
        matches!(
          trigger,
          MergeTrigger::Explicit | MergeTrigger::MergeFinished
        ),
        "Expected EXPLICT or MERGE_FINISHED as trigger even with maxNumSegments set but was: {:?}",
        trigger
      );

      spec_opt = merge_policy.find_forced_merges(
        &inner.segment_infos,
        max_num_segments.try_convert()?,
        &inner.segments_to_merge,
        Some(inner),
        &caching_merge_context,
      )?;

      if let Some(ref mut spec) = spec_opt {
        for m in &mut spec.merges {
          m.stat.set_max_num_segments(max_num_segments);
        }
      }
    } else {
      spec_opt = match trigger {
        MergeTrigger::GetReader | MergeTrigger::Commit => merge_policy.find_full_flush_merges(
          trigger,
          &inner.segment_infos,
          Some(inner),
          &caching_merge_context,
        )?,
        MergeTrigger::AddIndexes => {
          return Err(LuceneError::illegal_state(
            "Merges with ADD_INDEXES trigger should be called from within the addIndexes() API flow",
          ));
        },
        _ => merge_policy.find_merges(
          trigger,
          &inner.segment_infos,
          Some(inner),
          &caching_merge_context,
        )?,
      };
    }

    match spec_opt {
      Some(spec) => {
        let merge_count = spec.merges.len();
        let mut registered_merges = Vec::new();
        let mut rejected_merges = Vec::new();
        for m in spec.merges.into_iter() {
          match self.register_merge(m, inner)? {
            RegisterMergeResult::Registered(merge_stat) => {
              if registered_merges.is_empty() {
                registered_merges.reserve_exact(merge_count);
              }
              registered_merges.push(merge_stat);
            },
            RegisterMergeResult::Rejected(merge) => {
              rejected_merges.push(*merge);
            },
          }
        }
        Ok(Some(UpdatePendingMergesResult {
          registered_merges,
          rejected_merges,
        }))
      },
      _ => Ok(None),
    }
  }
  /// Takes the next queued merge for the scheduler, returning `Ok(None)` for an
  /// empty queue. A fatal writer failure prevents further selection.
  fn get_next_merge(&self) -> Result<Option<OneMergeSR<D>>> {
    let mut inner = self.inner.lock();

    if let Some(t) = self.tragedy.get() {
      let mut error =
        LuceneError::illegal_state("this writer hit an unrecoverable error; cannot merge");
      error.add_suppressed(t.clone());
      return Err(error);
    }
    match inner.pending_merges.pop_front() {
      Some(merge) => {
        // Move the selected merge from the pending queue to the running set.
        inner.running_merges.insert(merge.stat.clone());
        Ok(Some(merge))
      },
      None => Ok(None),
    }
  }

  /// Returns whether the pending queue contains work. Running merges alone do
  /// not count. A fatal writer failure is reported as an error.
  pub fn has_pending_merges(&self) -> Result<bool> {
    let inner = self.inner.lock();

    if let Some(t) = self.tragedy.get() {
      let mut error =
        LuceneError::illegal_state("this writer hit an unrecoverable error; cannot merge");
      error.add_suppressed(t.clone());
      return Err(error);
    }

    Ok(!inner.pending_merges.is_empty())
  }

  fn rollback_internal(&self, commit_lock: Option<&CommitInner<D>>) -> Result<()>
  where
    D: 'static,
  {
    #[cfg(test)]
    let _execution_scope = ExecutionScope::enter(
      ExecutionOwner::IndexWriter,
      ExecutionMethod::RollbackInternal,
    );
    // Serialize rollback with commit so the writer cannot close files while
    // another thread is syncing them.
    match commit_lock {
      Some(commit_lock) => self.rollback_internal_no_commit(commit_lock)?,
      None => {
        let commit_lock = self.commit_lock.lock();
        self.rollback_internal_no_commit(&commit_lock)?;
      },
    }

    debug_assert!({
      let pending_num_docs = self.pending_num_docs.load(Ordering::SeqCst);
      let total_max_doc = self.inner.lock().segment_infos.total_max_doc()? as i64;
      pending_num_docs == total_max_doc
    });
    Ok(())
  }

  fn rollback_internal_no_commit(&self, commit_lock: &CommitInner<D>) -> Result<()>
  where
    D: 'static,
  {
    #[cfg(test)]
    let _execution_scope = ExecutionScope::enter(
      ExecutionOwner::IndexWriter,
      ExecutionMethod::RollbackInternalNoCommit,
    );
    if self.info_stream.is_enabled("IW") {
      self.info_stream.message("IW", "rollback")?;
    }

    let cleanup_and_notify = || -> Result<()> {
      self.closed.store(true, Ordering::SeqCst);
      self.closing.store(false, Ordering::SeqCst);
      // Wake concurrent closers after publishing the final closed state.
      self.pausing.notify_all();
      Ok(())
    };

    let mut throwable = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      {
        let mut inner = self.inner.lock();
        // Disable merge registration and abort existing merges under the writer
        // lock. Rollback closes the writer, so merges remain disabled.
        self.abort_merges(&mut inner)?;
        debug_assert!(
          inner.merging_segments.is_empty(),
          "we aborted all merges but still have merging segments: {:?}",
          inner.merging_segments
        );
      }

      if self.info_stream.is_enabled("IW") {
        self
          .info_stream
          .message("IW", "rollback: done finish merges")?;
      }

      // Close the scheduler outside the writer lock so merge threads can finish.
      // Any final changes made during scheduler shutdown must also be rolled back.
      self.config.get_merge_scheduler().close()?;

      self.doc_writer.close()?;
      // Block new indexing first. Wait for in-flight flushes and drain their tickets
      // before closing the event queue, without holding the writer lock.
      self.doc_writer.abort(self.get_config()?)?;
      self.doc_writer.flush_control.wait_for_flush();
      self.publish_flushed_segments(true)?;
      self.event_queue.close(self)?;

      let mut inner = self.inner.lock();

      let mut pending_commit = commit_lock.pending_commit.borrow_mut();
      if let Some(pending_commit_ref) = pending_commit.as_mut() {
        let dec_result = {
          pending_commit_ref.rollback_commit(self.directory.as_ref());
          std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let files = commit_lock.files_to_commit.borrow_mut().take();
            match files {
              Some(files) => inner.deleter.dec_ref(files.iter()),
              None => inner.deleter.dec_ref_from_segment(pending_commit_ref),
            }
          }))
        };
        *pending_commit = None;
        self.pausing.notify_all();
        unwrap_caught_result!(dec_result)?;
      }

      let total_max_doc = inner.segment_infos.total_max_doc()?;
      // Restore the rollback segment list. On a normal rollback the checkpoint
      // and refresh below release files belonging only to discarded segments.
      let rollback_segments = std::mem::take(&mut inner.rollback_segments);
      inner
        .segment_infos
        .rollback_segment_infos(rollback_segments)?;
      let rollback_max_doc = inner.segment_infos.total_max_doc()?;
      // Subtract the difference between the current and restored segment totals.
      // Assigning the restored total directly could hide an earlier accounting error.
      self.adjust_pending_num_docs(-((total_max_doc - rollback_max_doc) as i64));

      if self.info_stream.is_enabled("IW") {
        self.info_stream.message(
          "IW",
          &format!(
            "rollback: infos={}",
            self.seg_string_from_infos(inner.segment_infos.iter())?
          ),
        )?;
      }

      self.test_point("rollback before checkpoint")?;
      // Skip checkpoint, refresh and deleter close after a fatal failure. The
      // deleter can reject operations once the writer is in this state.
      if self.tragedy.get().is_none() {
        let (deleter, segment_infos) = {
          let v = &mut *inner;
          (&mut v.deleter, &v.segment_infos)
        };
        deleter.checkpoint(
          segment_infos,
          false,
          self.config.get_index_deletion_policy(),
        )?;
        inner.deleter.refresh()?;
        inner.deleter.close()?;
      }

      self
        .last_commit_change_count
        .store(inner.change_count, Ordering::SeqCst);
      // Close pooled readers against the restored segment list.
      self.reader_pool.close(&mut inner.segment_infos)?;
      // Mark the writer closed while still holding the lock used for `deleter.refresh()`.
      // Otherwise another thread could flush between unlocking and the later cleanup.
      self.closed.store(true, Ordering::SeqCst);

      IOUtils::close_with(0..2, |operation| match operation {
        0 => IOUtils::close(self.writer_lock()),
        _ => cleanup_and_notify(),
      })?;
      Ok(())
    }));

    if matches!(&throwable, Ok(Ok(()))) {
      return Ok(());
    }

    let cleanup_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      IOUtils::close_while_handling_exception_with(0..2, |operation| match operation {
        // A merge thread may need the writer lock to exit. Close the scheduler first.
        0 => self.config.get_merge_scheduler().close(),
        _ => {
          let mut inner = self.inner.lock();

          let mut pending_commit = commit_lock.pending_commit.borrow_mut();
          if let Some(pending_commit_ref) = pending_commit.as_mut() {
            // Even if rollback failed, release the pending commit and its file references.
            let pending_result =
              std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
                pending_commit_ref.rollback_commit(self.directory.as_ref());
                let files = commit_lock.files_to_commit.borrow_mut().take();
                match files {
                  Some(files) => inner.deleter.dec_ref(files.iter()),
                  None => inner.deleter.dec_ref_from_segment(pending_commit_ref),
                }
              }));
            *pending_commit = None;
            throwable.add_suppressed(pending_result, "panic while rolling back pending commit");
          }

          // Keep closing independent resources so a failure cannot leak the reader pool or write lock.
          IOUtils::close_while_handling_exception_with(0..4, |operation| match operation {
            0 => self.reader_pool.close(&mut inner.segment_infos),
            1 => inner.deleter.close(),
            2 => IOUtils::close(self.writer_lock()),
            _ => cleanup_and_notify(),
          });
          Ok(())
        },
      });
      Ok(())
    }));
    throwable.add_suppressed(cleanup_result, "panic while cleaning up rollback");

    if throwable.is_err() {
      let tragic_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        self.tragic_event(&throwable, "rollbackInternal", Some(commit_lock))
      }));
      throwable.add_suppressed(tragic_result, "panic while handling tragic rollback event");
    }

    unwrap_caught_result!(throwable)
  }
  fn writer_lock(&self) -> &D::Lock {
    &self.directory.write_lock
  }
  /// Discards buffered documents, removes all segments from the current writer
  /// state and resets the global field-number map. This also resets schema
  /// constraints such as norm settings and doc values types. A batch containing
  /// a match-all query in [`Self::delete_documents_with_queries`] takes this same
  /// path. Ordinary term and query deletes leave segment metadata in place.
  ///
  /// [`Self::rollback`] can undo this operation before commit. A new near-real-time
  /// reader can see the empty state before [`Self::commit`] publishes it to readers
  /// opened from the directory. Already open readers retain their snapshots.
  ///
  /// Aborts outstanding merges. Concurrent forced merges or reader imports can
  /// report [`MergeAbortedError`](crate::core::util::error::MergeAbortedError).
  /// Returns the operation sequence number.
  pub fn delete_all(&self) -> Result<i64>
  where
    D: 'static,
  {
    self.ensure_open()?;

    // Exclude commits and near-real-time reopens during the reset. Hold the
    // per-thread locks returned by lock_and_abort_all until buffered work,
    // segments and global field numbers have been cleared.
    let mut success = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
      let _full_flush_guard = self.full_flush_lock.lock();
      let mut finalizer = self.doc_writer.lock_and_abort_all(&self.config.base)?;
      let operation_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
          self.process_events(false)?;

          let mut inner = self.inner.lock();

          // Abort queued and running merges before dropping their input segments.
          let abort_result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
              self.abort_merges(&mut inner)?;
              debug_assert!(
                !inner.merges.are_enabled(),
                "merges should be disabled - who enabled them?"
              );
              debug_assert!(
                inner.merging_segments.is_empty(),
                "found merging segments but merges are disabled: {:?}",
                inner.merging_segments
              );
              Ok(())
            }));

          // abort_merges disables merging. Re-enable it even on failure so the
          // writer can accept subsequent work after delete_all.
          inner.merges.enable(self)?;
          unwrap_caught_result!(abort_result)?;

          self.adjust_pending_num_docs(-(inner.segment_infos.total_max_doc()? as i64));

          // Remove all segments.
          inner.segment_infos.clear();

          // Checkpoint the empty list to release the previous files and delete those now
          // unreferenced. Avoid a directory refresh that could remove files opened by
          // concurrent indexing. Normal cleanup can remove stale files incrementally.
          let (deleter, segment_infos) = {
            let v = &mut *inner;
            (&mut v.deleter, &v.segment_infos)
          };
          deleter.checkpoint(
            segment_infos,
            false,
            self.config.get_index_deletion_policy(),
          )?;

          // Drop all pooled readers and pending per-segment changes.
          self.reader_pool.drop_all(&mut inner.segment_infos)?;

          // Record the empty state and allow new fields to establish a fresh schema.
          inner.change_count += 1;
          inner.segment_infos.changed();
          self.global_field_number_map.lock().clear();
          success = true;
          Ok(self.doc_writer.get_next_sequence_number())
        }));
      let body_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
          if !success && self.info_stream.is_enabled("IW") {
            self
              .info_stream
              .message("IW", "encountered an error during delete_all")?;
          }
          unwrap_caught_result!(operation_result)
        }));
      let close_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| finalizer.close()));
      IOUtils::use_or_suppress_caught_result(body_result, close_result)
    }));

    if result.is_err() {
      self.tragic_event(&result, "deleteAll", None)?;
    }
    unwrap_caught_result!(result)
  }
  /// Disables merge registration, aborts pending work and waits for running
  /// merges to stop. Aborting a long merge can discard substantial work.
  fn abort_merges(&self, inner: &mut MutexGuard<'_, Inner<D>>) -> Result<()> {
    inner.merges.disable();

    // Detach the pending queue while aborting its entries and releasing their registrations.
    let mut pending_merges = std::mem::take(&mut inner.pending_merges);
    let abort_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      IOUtils::close_with(pending_merges.make_contiguous().iter_mut(), |merge| {
        if self.info_stream.is_enabled("IW") {
          self.info_stream.message(
            "IW",
            &format!(
              "now abort pending merge {}",
              Self::segment_ids_to_string(&merge.stat.segments)
            ),
          )?;
        }
        self.abort_one_merge(merge, inner)?;
        self.merge_finish(&merge.stat, Some(inner));
        Ok(())
      })
    }));
    if !matches!(&abort_result, Ok(Ok(()))) {
      // Clear pending merges only after every abort succeeds. Restore the detached
      // queue on either an error or panic so cleanup can be retried.
      inner.pending_merges = pending_merges;
    }
    unwrap_caught_result!(abort_result)?;

    // Keep weak references to all live typed AddIndexesMergeSource instances and abort
    // each while holding the same writer lock used for registration.
    let add_indexes_merge_sources = std::mem::take(&mut inner.add_indexes_merge_sources);
    let abort_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      IOUtils::close_with(&add_indexes_merge_sources, |source| {
        if let Some(source) = source.upgrade() {
          source.abort_pending_merges(inner)
        } else {
          Ok(())
        }
      })
    }));
    if !matches!(&abort_result, Ok(Ok(()))) {
      // Keep failed sources reachable by the next writer-wide abort.
      inner.add_indexes_merge_sources = add_indexes_merge_sources;
    }
    unwrap_caught_result!(abort_result)?;

    for merge_stat in &inner.running_merges {
      if self.info_stream.is_enabled("IW") {
        self.info_stream.message(
          "IW",
          &format!(
            "now abort running merge {}",
            Self::segment_ids_to_string(&merge_stat.segments)
          ),
        )?;
      }
      merge_stat.set_aborted();
    }

    // Wait for both ordinary and reader-import merges. Running tasks observe
    // the abort flag at their own cancellation points.
    while !inner.running_merges.is_empty() || !inner.running_add_indexes_merges.is_empty() {
      if self.info_stream.is_enabled("IW") {
        self.info_stream.message(
          "IW",
          &format!(
            "now wait for {} running merge/s to abort; currently running addIndexes: {}",
            inner.running_merges.len(),
            inner.running_add_indexes_merges.len()
          ),
        )?;
      }
      self.do_wait(inner);
    }

    self.pausing.notify_all();
    if self.info_stream.is_enabled("IW") {
      self
        .info_stream
        .message("IW", "all running merges have aborted")?;
    }
    Ok(())
  }

  fn segment_ids_to_string(ids: &[Arc<str>]) -> String {
    let capacity = ids
      .iter()
      .map(|id| id.len())
      .sum::<usize>()
      .saturating_add(ids.len().saturating_sub(1));
    let mut result = String::with_capacity(capacity);
    for (index, id) in ids.iter().enumerate() {
      if index > 0 {
        result.push(' ');
      }
      result.push_str(id);
    }
    result
  }
  /// Gives the scheduler a final opportunity to start work, then waits until the
  /// ordinary pending queue and running set are both empty.
  pub(crate) fn wait_for_merges(&self) -> Result<()>
  where
    D: 'static,
  {
    // Give the scheduler a last chance to pick up pending merges before we wait.
    let merge_source = self.new_merge_source()?;
    self
      .config
      .get_merge_scheduler()
      .merge(merge_source, MergeTrigger::Closing)?;
    let mut inner = self.inner.lock();
    self.do_ensure_open(false)?;
    if self.info_stream.is_enabled("IW") {
      self.info_stream.message("IW", "waitForMerges")?;
    }
    while !inner.pending_merges.is_empty() || !inner.running_merges.is_empty() {
      self.do_wait(&mut inner);
    }
    debug_assert!(
      inner.merging_segments.is_empty(),
      "mergingSegments should be empty here"
    );
    if self.info_stream.is_enabled("IW") {
      self.info_stream.message("IW", "waitForMerges done")?;
    }

    Ok(())
  }

  /// Revisits the deletion policy and releases references for newly retired commits.
  /// For example, after releasing a snapshot held by
  /// [`SnapshotDeletionPolicy`](crate::core::index::snapshot_deletion_policy::SnapshotDeletionPolicy),
  /// files can be reclaimed if no other references protect them.
  pub fn delete_unused_files(&self) -> Result<()>
  where
    D: 'static,
  {
    let mut inner = self.inner.lock();
    self.do_ensure_open(false)?;
    inner
      .deleter
      .revisit_policy(self.config.get_index_deletion_policy())
  }

  /// Records a change to the segment list once all referenced files exist
  /// in the index directory and updates the file deleter's references.
  fn checkpoint(&self, inner: &mut Inner<D>) -> Result<()> {
    changed(&mut inner.change_count, &mut inner.segment_infos);
    let (deleter, segment_infos) = {
      let v = &mut *inner;
      (&mut v.deleter, &v.segment_infos)
    };
    deleter.checkpoint(
      segment_infos,
      false,
      self.config.get_index_deletion_policy(),
    )?;
    Ok(())
  }
  /// Updates the non-commit file references and advances `change_count` so the
  /// next commit includes the change. The `SegmentInfos` version stays unchanged.
  fn check_point_no_sis(&self, inner: &mut Inner<D>) -> Result<()> {
    inner.change_count += 1;
    let (deleter, segment_infos) = {
      let v = &mut *inner;
      (&mut v.deleter, &v.segment_infos)
    };
    deleter.checkpoint(
      segment_infos,
      false,
      self.config.get_index_deletion_policy(),
    )?;
    Ok(())
  }

  /// Assigns the packet a generation in the update stream and queues an
  /// event to apply it after the flush queue's purge lock is released.
  /// When this method takes the writer lock itself, it also retains a
  /// reference for logging outside the lock.
  fn publish_frozen_updates(
    &self,
    packet: FrozenBufferedUpdates,
    inner: Option<&Inner<D>>,
  ) -> Result<(i64, Option<Arc<FrozenBufferedUpdates>>)> {
    let _guard = match inner {
      Some(i) => i,
      None => &self.inner.lock(),
    };
    debug_assert!(packet.any());
    let (next_gen, packet) = self.buffered_updates_stream.push(packet)?;
    // Retain an extra handle for logging only if we acquired the writer lock here.
    // Defer application until the caller has released the flush queue purge lock.
    let for_log = inner.is_none().then(|| Arc::clone(&packet));
    self.event_queue.add(Event::ApplyUpdatesPacket(packet))?;
    Ok((next_gen, for_log))
  }
  /// Publishes global updates first, then assigns the flushed segment a generation
  /// with its private updates, if any. The writer lock protects publication and
  /// the checkpoint. Packet application is deferred to the event queue.
  fn publish_flushed_segment(
    &self,
    mut new_segment: SegmentCommitInfo<D>,
    field_infos: Arc<FieldInfos>,
    packet: Option<FrozenBufferedUpdates>,
    global_packet: Option<FrozenBufferedUpdates>,
    sort_map: Option<Arc<DocMapImpl>>,
  ) -> Result<()> {
    let mut inner = self.inner.lock();
    let mut published = false;
    let max_doc = new_segment.info.max_doc()?;
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      // Acquire the writer lock before entering the buffered updates stream.
      self.do_ensure_open(false)?;

      if self.info_stream.is_enabled("IW") {
        self
          .info_stream
          .message("IW", &format!("publishFlushedSegment {}", new_segment))?;
      }

      if let Some(gp) = global_packet
        && gp.any()
      {
        let _ = self.publish_frozen_updates(gp, Some(&inner))?;
      }
      // Publish the segment and its private updates under the writer lock, taking the
      // buffered updates lock second so a merge cannot prune the packet prematurely.
      let packet_any = match packet {
        Some(ref p) => p.any(),
        None => false,
      };
      let next_gen = if packet_any {
        self
          .publish_frozen_updates(
            packet.ok_or_else(|| LuceneError::illegal_state("delete packet is missing"))?,
            Some(&inner),
          )?
          .0
      } else {
        // Without a private packet the segment still needs a generation boundary.
        let v = self.buffered_updates_stream.get_next_gen();
        // No packet needs to be applied for this generation.
        self.buffered_updates_stream.finished_segment(v)?;
        v
      };

      if self.info_stream.is_enabled("IW") {
        let segs = self.seg_string_from_info(&new_segment)?;
        self.info_stream.message(
          "IW",
          &format!("publish sets newSegment delGen={} seg={}", next_gen, segs),
        )?;
      }
      new_segment.set_buffered_deletes_gen(next_gen)?;
      let new_segment_id = Arc::clone(&new_segment.info.id_key);
      inner.segment_infos.add(new_segment)?;
      published = true;
      self.checkpoint(&mut *inner)?;
      let new_segment = inner
        .segment_infos
        .index_of(&new_segment_id)
        .ok_or_else(|| LuceneError::illegal_state("newly published segment is missing"))?;
      if packet_any && let Some(sort_map) = sort_map {
        // Retain the mapping in the reader pool so pending private updates can test
        // limits against original IDs. Only a sorted segment with pending private
        // updates pays for this work under the writer lock.
        let _ = self.get_pooled_instance_with_sort_map(new_segment, true, sort_map)?;
      }
      // A document can carry a soft-delete marker from the outset, for example
      // as a tombstone. The original doc values generation signals that we must
      // check the segment here. Later updates perform their own check.
      let has_initial_soft_deleted = {
        if let Some(name) = self.config.get_soft_deletes_field() {
          if let Some(fi) = field_infos.field_info_by_name(name)? {
            fi.get_doc_values_gen() == -1 && *fi.get_doc_values_type() != DocValuesType::None
          } else {
            false
          }
        } else {
          false
        }
      };
      let is_fully_hard_deleted = new_segment.get_del_count() == new_segment.info.max_doc()?;
      // An initial soft-delete field does not prove that any documents were
      // removed. Resolve the live count through the pooled reader and consult
      // the merge policy before dropping a fully deleted segment.
      if has_initial_soft_deleted || is_fully_hard_deleted {
        let rld = self.get_pooled_instance(new_segment, true)?;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
          let rld = rld
            .as_ref()
            .ok_or_else(|| LuceneError::illegal_state("failed to open newly flushed segment"))?;
          let new_segment = inner
            .segment_infos
            .index_of(&new_segment_id)
            .ok_or_else(|| LuceneError::illegal_state("newly published segment is missing"))?;
          let is_fully_deleted = self.is_fully_deleted(rld, new_segment, &inner)?;
          if is_fully_deleted {
            self.drop_deleted_segment(&new_segment_id, &mut *inner)?;
            self.checkpoint(&mut *inner)?;
          }
          Ok(())
        }));
        if let Some(rld) = rld.as_ref() {
          self.release(rld, &mut *inner)?;
        }
        unwrap_caught_result!(result)?;
      }
      Ok(())
    }));

    if !published {
      self.adjust_pending_num_docs(-(max_doc as i64));
    }
    self.flush_count.fetch_add(1, Ordering::SeqCst);
    if let Some(ref s) = self.hooks {
      s.do_after_flush()?
    }

    unwrap_caught_result!(res)
  }
  fn reset_merge_exceptions(&self, inner: &mut MutexGuard<'_, Inner<D>>) {
    inner.merge_exceptions.clear();
    inner.merge_gen += 1;
  }

  pub(crate) fn no_dup_dirs<SD>(&self, dirs: &[Arc<SD>]) -> Result<()>
  where
    SD: Directory,
  {
    let mut small_seen = [None; 4];
    let mut seen_dir_ids =
      (dirs.len() > small_seen.len()).then(|| HashSet::with_capacity(dirs.len()));
    let self_dir_id = self.directory_orig.identity();
    for (index, dir) in dirs.iter().enumerate() {
      let dir_id = dir.identity();
      if dir_id == self_dir_id {
        return Err(LuceneError::illegal_argument(
          "Cannot add directory to itself",
        ));
      }
      let duplicate = if let Some(seen) = &mut seen_dir_ids {
        !seen.insert(dir_id)
      } else {
        let duplicate = small_seen[..index].contains(&Some(dir_id));
        small_seen[index] = Some(dir_id);
        duplicate
      };
      if duplicate {
        return Err(LuceneError::illegal_argument(format!(
          "Directory {} appears more than once",
          dir
        )));
      }
    }

    Ok(())
  }
  /// Acquires write locks on every incoming directory. Close the returned
  /// locks on all exit paths. A partial acquisition closes the locks already held.
  fn acquire_write_locks<SD>(&self, dirs: &[Arc<SD>]) -> Result<smallvec::SmallVec<SD::Lock, 1>>
  where
    SD: Directory,
  {
    let mut locks = smallvec::SmallVec::with_capacity(dirs.len());
    for dir in dirs {
      let mut success = false;
      let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
        locks.push(dir.obtain_lock(WRITE_LOCK_NAME)?);
        success = true;
        Ok(())
      }));
      if !success {
        // Release all previously acquired locks while preserving the acquisition error.
        IOUtils::close_while_handling_exception_with(&locks, CloseableRef::close);
      }
      unwrap_caught_result!(result)?;
    }
    Ok(locks)
  }
  /// Copies the latest committed segments from each source directory under fresh
  /// segment names without rewriting their postings. The inputs must be distinct
  /// from each other and from the destination. The writer locks the sources,
  /// flushes its buffered changes and checks creation versions, sort compatibility
  /// and field schemas.
  ///
  /// The document limit includes deleted slots in copied segments. Check the total
  /// before copying and reserve it again under the writer lock before publishing
  /// all copies together. A copy or reservation failure triggers cleanup of
  /// unpublished files. Allow space for the copies and any subsequent merges.
  ///
  /// Returns the sequence number after releasing the source locks and requesting
  /// any further merges. Use [`Self::commit`] to publish the change to directory
  /// readers. A failure after the checkpoint can leave the addition in writer state.
  pub fn add_indexes_from_directory<SD>(&self, dirs: &[Arc<SD>]) -> Result<i64>
  where
    D: 'static,
    SD: Directory + 'static,
  {
    self.ensure_open()?;
    self.no_dup_dirs(dirs)?;

    let locks = self.acquire_write_locks(dirs)?;
    let index_sort = self.config.get_index_sort();
    let mut success_top = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
      if self.info_stream.is_enabled("IW") {
        self
          .info_stream
          .message("IW", "flush at addIndexes(Directory...)")?;
      }
      self.flush_with_apply_merge_deletes(false, true)?;

      // Accumulate in i64 so a sum beyond the document ID range is detectable.
      let mut total_max_doc = 0_i64;
      let mut commits = smallvec::SmallVec::<SegmentInfos<SD>, 1>::with_capacity(dirs.len());
      let index_created_version_major = self.get_index_major_version_created();

      for dir in dirs {
        if self.info_stream.is_enabled("IW") {
          self
            .info_stream
            .message("IW", &format!("addIndexes: process directory {}", dir))?;
        }
        // Read each directory's latest commit before validating its segments.
        let sis = SegmentInfos::read_latest_commit(dir.clone())?;
        if index_created_version_major != sis.get_index_created_version_major() {
          return Err(LuceneError::illegal_argument(format!(
            "Cannot use add_indexes(Directory...) with indexes that have been created by a different Lucene version. The current index was generated by Lucene {} while one of the directories contains an index that was generated with Lucene {}",
            index_created_version_major,
            sis.get_index_created_version_major()
          )));
        }
        total_max_doc += i64::from(sis.total_max_doc()?);
        commits.push(sis);
      }

      // Preflight the document limit before copying. Concurrent writes can still
      // consume space before the actual reservation.
      self.test_reserve_docs(total_max_doc)?;

      let segment_count = commits.iter().map(SegmentInfos::size).sum();
      let mut infos: Vec<SegmentCommitInfo<D>> = Vec::with_capacity(segment_count);
      let mut success = false;
      let copy_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
        for sis in &commits {
          for info in sis.iter() {
            debug_assert!(
              !infos.iter().any(|new_info| std::ptr::eq(
                (new_info as *const SegmentCommitInfo<D>).cast::<()>(),
                (info as *const SegmentCommitInfo<SD>).cast::<()>(),
              )),
              "dup info dir={} name={}",
              info.info.dir,
              info.info.name
            );

            let segment_index_sort = info.info.index_sort_ref();
            if let Some(index_sort) = index_sort
              && segment_index_sort
                .map(|sort| !is_congruent_sort(index_sort, sort))
                .unwrap_or(true)
            {
              return Err(LuceneError::illegal_argument(format!(
                "cannot change index sort from {} to {}",
                segment_index_sort
                  .map(ToString::to_string)
                  .unwrap_or_else(|| "null".to_string()),
                index_sort
              )));
            }

            let new_seg_name = self.new_segment_name(None);
            if self.info_stream.is_enabled("IW") {
              self.info_stream.message(
                "IW",
                &format!(
                  "addIndexes: process segment origName={} newName={} info={}",
                  info.info.name, new_seg_name, info
                ),
              )?;
            }

            let context =
              IOContext::with_flush(FlushInfo::new(info.info.max_doc()?, info.size_in_bytes()?))?;

            let fis = read_field_infos(info)?;
            for fi in fis.iter() {
              // Reject incompatible schema changes before copying this segment.
              self.global_field_number_map.lock().add_or_get(fi)?;
            }
            infos.push(self.copy_segment_as_is(info, new_seg_name, &context)?);
          }
        }
        success = true;
        Ok(())
      }));

      if !success {
        for sipc in &infos {
          // Remove the files of segments already copied before the failure.
          self.delete_new_files(sipc.files_for_read()?.iter(), None)?;
        }
      }
      unwrap_caught_result!(copy_result)?;

      let seq_no = {
        let mut inner = self.inner.lock();
        success = false;
        let publish_result =
          std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
            self.ensure_open()?;
            // Reserve document IDs under the writer lock just before publishing the new segments.
            self.reserve_docs(total_max_doc)?;
            let seq_no = self.doc_writer.get_next_sequence_number();
            success = true;
            Ok(seq_no)
          }));
        if !success {
          for sipc in &infos {
            // The copies are complete but unpublished, so their files can be removed.
            self.delete_new_files(sipc.files_for_read()?.iter(), Some(&inner))?;
          }
        }
        let seq_no = unwrap_caught_result!(publish_result)?;
        inner.segment_infos.add_all(infos)?;
        self.checkpoint(&mut inner)?;
        seq_no
      };
      success_top = true;
      Ok(seq_no)
    }));

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
      if result.is_err() {
        self.tragic_event(&result, "addIndexes(Directory...)", None)?;
      }
      unwrap_caught_result!(result)
    }));
    if success_top {
      IOUtils::close_with(&locks, CloseableRef::close)?;
    } else {
      IOUtils::close_while_handling_exception_with(&locks, CloseableRef::close);
    }
    let seq_no = unwrap_caught_result!(result)?;
    self.maybe_merge()?;
    Ok(seq_no)
  }

  pub(crate) fn validate_merge_reader<CR>(&self, leaf: &CR) -> Result<()>
  where
    CR: CodecReader,
  {
    let segment_meta = leaf.get_metadata()?;
    let index_created_version_major = self
      .inner
      .lock()
      .segment_infos
      .get_index_created_version_major();

    if index_created_version_major != segment_meta.get_created_version_major() {
      return Err(LuceneError::illegal_argument(format!(
        "Cannot merge a segment that has been created with major version {} \
             into this index which has been created by major version {}",
        segment_meta.get_created_version_major(),
        index_created_version_major
      )));
    }

    if index_created_version_major >= 7 && segment_meta.get_min_version().is_none() {
      return Err(LuceneError::illegal_state(format!(
        "Indexes created on or after Lucene 7 must record the created version major, \
             but {} hides it",
        leaf
      )));
    }

    let leaf_index_sort = segment_meta.get_sort();
    if let Some(index_sort) = self.config.get_index_sort()
      && leaf_index_sort
        .as_ref()
        .map(|s| !is_congruent_sort(index_sort, s))
        .unwrap_or(true)
    {
      let old_sort = leaf_index_sort
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_else(|| "None".to_string());
      return Err(LuceneError::illegal_argument(format!(
        "cannot change index sort from {} to {}",
        old_sort, index_sort
      )));
    }

    Ok(())
  }

  /// Consumes the supplied codec reader handles and groups them with
  /// [`MergePolicy::find_merges_readers`]. The default puts all readers in a single
  /// merge. Other policies can split the work. The writer wraps inputs in `Arc`
  /// and does not explicitly close the supplied readers.
  ///
  /// Validates the readers and checks the document limit before starting work.
  /// Waits for the scheduled merges and publishes their nonempty outputs together
  /// only after all have succeeded. Allow temporary space for those outputs,
  /// including any compound conversion. A policy that selects no merges still
  /// returns a sequence number without adding segments.
  ///
  /// # Errors
  ///
  /// Reports incompatible metadata, schema or sort settings, exceeding [`MAX_DOCS`],
  /// merge cancellation or failure, index corruption and I/O errors.
  pub fn add_indexes_from_codec_readers<CR, Readers>(&self, readers: Readers) -> Result<i64>
  where
    D: 'static,
    CR: CodecReader + 'static,
    OneMerge<D, Arc<CR>>: Send + 'static,
    Readers: IntoIterator<Item = CR>,
  {
    self.ensure_open()?;
    let readers: Vec<_> = readers.into_iter().map(Arc::new).collect();
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
      // Use a wide count so overflow of the document ID range cannot go unnoticed.
      let mut num_docs = 0_i64;
      for leaf in &readers {
        self.validate_merge_reader(leaf)?;
        let field_infos = leaf.get_field_infos()?;
        {
          let global_field_number_map = self.global_field_number_map.lock();
          for fi in field_infos.iter() {
            global_field_number_map.verify_field_info(fi)?;
          }
        }
        num_docs += i64::from(leaf.num_docs()?);
      }
      self.test_reserve_docs(num_docs)?;

      {
        let inner = self.inner.lock();
        self.ensure_open()?;
        if !inner.merges.are_enabled() {
          return Err(LuceneError::already_closed(
            "this IndexWriter is closed. Cannot execute add_indexes(CodecReaders...) API",
          ));
        }
      }
      let merge_policy = self.config.get_merge_policy();
      let (mut merges, merge_stats) = match merge_policy.find_merges_readers(readers)? {
        Some(spec) if !spec.merges.is_empty() => {
          let merge_source = self.new_add_indexes_merge_source()?;
          let mut merge_stats = Vec::with_capacity(spec.merges.len());
          {
            let mut inner = self.inner.lock();
            inner
              .add_indexes_merge_sources
              .retain(|source| source.strong_count() > 0);
            let abort_source: Arc<dyn AddIndexesMergeAbort<D>> = merge_source.clone();
            inner
              .add_indexes_merge_sources
              .push(Arc::downgrade(&abort_source));
            for om in spec.merges {
              merge_stats.push(om.stat.clone());
              merge_source.register_merge(om, &mut inner);
            }
          }
          let schedule_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self
              .config
              .get_merge_scheduler()
              .merge(merge_source.clone(), MergeTrigger::AddIndexes)
          }));
          let abort_result = {
            let mut inner = self.inner.lock();
            if !matches!(&schedule_result, Ok(Ok(()))) || !inner.merges.are_enabled() {
              merge_source.abort_pending_merges(&mut inner)
            } else {
              Ok(())
            }
          };
          let run_result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
              IOUtils::use_or_suppress_caught_result(schedule_result, Ok(abort_result))?;
              MergeStat::await_all(&merge_stats);
              Ok(())
            }));
          let merges = merge_source.take_processed_merges();
          if !matches!(&run_result, Ok(Ok(()))) {
            for merge in &merges {
              if let Some(merge_info) = merge.info.as_ref() {
                self.delete_new_files(merge_info.files_for_read()?.iter(), None)?;
              }
            }
          }
          unwrap_caught_result!(run_result)?;
          (merges, merge_stats)
        },
        None => {
          if self.info_stream.is_enabled("IW") {
            self.info_stream.message(
              "addIndexes(CodecReaders...)",
              "received None mergeSpecification from MergePolicy. No indexes to add, returning..",
            )?;
          }
          return Ok(self.doc_writer.get_next_sequence_number());
        },
        Some(_) => {
          if self.info_stream.is_enabled("IW") {
            self.info_stream.message(
              "addIndexes(CodecReaders...)",
              "received empty mergeSpecification from MergePolicy. No indexes to add, returning..",
            )?;
          }
          return Ok(self.doc_writer.get_next_sequence_number());
        },
      };

      let merge_success = merge_stats
        .iter()
        .all(|merge| merge.has_completed_successfully().unwrap_or(false));

      if !merge_success {
        for merge in &merges {
          if let Some(merge_info) = merge.info.as_ref() {
            self.delete_new_files(merge_info.files_for_read()?.iter(), None)?;
          }
        }
      }

      if merge_success {
        let merge_count = merges.len();
        let mut infos = Vec::new();
        let mut total_docs = 0_i64;
        for merge in &mut merges {
          total_docs += i64::from(merge.total_max_doc);
          if let Some(merge_info) = merge.info.take() {
            if infos.is_empty() {
              infos.reserve_exact(merge_count);
            }
            infos.push(merge_info);
          }
        }

        let seq_no = {
          let mut inner = self.inner.lock();
          if !infos.is_empty() {
            let mut register_segment_success = false;
            let register_segment_result =
              std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
                self.ensure_open()?;
                // Reserve the incoming document count just before registering the segments.
                self.reserve_docs(total_docs)?;
                register_segment_success = true;
                Ok(())
              }));
            if !register_segment_success {
              for sipc in &infos {
                // The open check or reservation failed before registration. Remove the
                // unpublished merge outputs.
                self.delete_new_files(sipc.files_for_read()?.iter(), Some(&inner))?;
              }
            }
            unwrap_caught_result!(register_segment_result)?;
            inner.segment_infos.add_all(infos)?;
            self.checkpoint(&mut inner)?;
          }
          self.doc_writer.get_next_sequence_number()
        };
        Ok(seq_no)
      } else {
        if self.info_stream.is_enabled("IW") {
          self.info_stream.message(
            "addIndexes(CodecReaders...)",
            "failed to successfully merge all provided readers.",
          )?;
        }
        for merge in &merges {
          if merge.is_aborted() {
            return Err(LuceneError::merge_abort("merge was aborted."));
          }
          if let Some(result) = merge.get_exception() {
            return IOUtils::rethrow_always(result);
          }
        }
        // A failed merge without a recorded exception must still fail the entire import.
        Err(LuceneError::illegal_state(
          "failed to successfully merge all provided readers in addIndexes(CodecReader...)",
        ))
      }
    }));
    if res.is_err() {
      self.tragic_event(&res, "addIndexes(CodecReader...)", None)?;
    }
    let seq_no = unwrap_caught_result!(res)?;
    self.maybe_merge()?;
    Ok(seq_no)
  }

  /// Executes one group of readers selected by [`Self::add_indexes_from_codec_readers`].
  /// An empty result produces no segment. Otherwise the merge receives the output
  /// [`SegmentInfo`] and its file set for later publication with the other groups.
  /// Propagates cancellation, validation and I/O errors.
  fn add_indexes_reader_merge<CR>(&self, merge: &mut OneMerge<D, CR>) -> Result<()>
  where
    CR: CodecReader + Clone,
    D: 'static,
  {
    merge.merge_init();
    merge.check_aborted()?;

    // Count live documents in i64 before narrowing the total for the merge context.
    let mut num_docs = 0_i64;
    if self.info_stream.is_enabled("IW") {
      self
        .info_stream
        .message("IW", "flush at addIndexes(CodecReader...)")?;
    }
    self.flush_with_apply_merge_deletes(false, true)?;

    let merged_name = self.new_segment_name(None);
    let merge_directory = self
      .config
      .get_merge_scheduler()
      .wrap_for_merge(self.directory.clone())?;

    let mut num_soft_deleted = 0;
    let mut has_blocks = false;
    {
      let merge_reader = merge.get_merge_reader();
      for reader in merge_reader.iter() {
        let leaf = &reader.reader;
        num_docs += i64::from(leaf.num_docs()?);
        let v = leaf.get_context()?;
        let contexts = v.leaves()?;
        for context in contexts {
          has_blocks |= context.reader().get_metadata()?.has_blocks
        }

        if self.soft_deletes_enabled {
          let field = self.config.get_soft_deletes_field().ok_or_else(|| {
            LuceneError::illegal_state(
              "soft_deletes_enabled is true but soft_deletes_field is not configured",
            )
          })?;

          let mut soft_deleted_docs = get_doc_values_doc_id_set_iterator(field, leaf)?;

          num_soft_deleted +=
            count_soft_deletes(soft_deleted_docs.as_mut(), reader.hard_live_docs.as_ref())?;
        }
      }
    }
    // Check the live document total now. The caller reserves capacity for all
    // successful outputs together immediately before publication.
    self.test_reserve_docs(num_docs)?;

    let context = IOContext::with_merge(MergeInfo::new(
      num_docs.try_convert()?,
      -1,
      false,
      UNBOUNDED_MAX_MERGE_SEGMENTS,
    ))?;

    let tracking_dir = TrackingDirectoryWrapper::new(&merge_directory);
    // Leave the minimum version unset until SegmentMerger examines the input readers.
    let mut seg_info = SegmentInfo::new(
      self.directory_orig.clone(),
      Some((*LATEST).clone()),
      None,
      merged_name,
      -1,
      false,
      has_blocks,
      Some(self.config.get_codec().clone()),
      HashMap::new(),
      StringHelper::random_id(),
      HashMap::new(),
      self.config.get_index_sort().cloned(),
    )?;
    let readers = {
      let merge_reader = merge.get_merge_reader();
      let mut readers = Vec::with_capacity(merge_reader.len());
      for mr in merge_reader.iter() {
        let wrapped_reader = merge.wrap_for_merge(mr.reader.clone())?;
        readers.push(wrapped_reader);
      }
      readers
    };
    // Leave ordering to the configured index sort when present.
    let has_index_sort = self.config.get_index_sort().is_some();
    // For inputs containing document blocks, allow a custom permutation only
    // if all the wrapped readers expose a parent field.
    let mut has_blocks_in_readers = false;
    for reader in &readers {
      if reader.get_metadata()?.get_has_blocks() {
        has_blocks_in_readers = true;
        break;
      }
    }
    let mut has_blocks_but_no_parent_field = false;
    if has_blocks_in_readers {
      for reader in &readers {
        if reader.get_field_infos()?.get_parent_field().is_none() {
          has_blocks_but_no_parent_field = true;
          break;
        }
      }
    }
    let new_merge_readers;
    if !has_index_sort && !has_blocks_but_no_parent_field && !readers.is_empty() {
      let merged_reader = wrap(readers.clone())?;
      let doc_map_opt = merge.reorder(&merged_reader, self.directory.as_ref())?;
      if let Some(doc_map) = doc_map_opt {
        new_merge_readers = vec![ReorderedMergeCodecReader::B(wrap_with_doc_map(
          merged_reader,
          doc_map,
          None,
        )?)];
      } else {
        let mut v = Vec::with_capacity(readers.len());
        for reader in readers {
          v.push(ReorderedMergeCodecReader::A(reader));
        }
        new_merge_readers = v;
      }
    } else {
      let mut v = Vec::with_capacity(readers.len());
      for reader in readers {
        v.push(ReorderedMergeCodecReader::A(reader));
      }
      new_merge_readers = v;
    }

    let intra_merge_task_executor = self
      .config
      .get_merge_scheduler()
      .get_intra_merge_executor(merge)?;

    let mut merger = SegmentMerger::new(
      &new_merge_readers,
      &mut seg_info,
      self.info_stream.clone(),
      &tracking_dir,
      self.global_field_number_map.clone(),
      &context,
      intra_merge_task_executor,
    )?;

    if !merger.should_merge()? {
      return Ok(());
    }
    merge.check_aborted()?;
    {
      let mut inner = self.inner.lock();
      inner.running_add_indexes_merges.insert(merger.id);
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      merge.stat.set_merge_start_time(Instant::now())?;
      // Write this group as one segment. Rollback waits for the registered merger
      // ID to be removed, including when the write fails.
      merger.merge()?;
      Ok(())
    }));
    {
      let mut inner = self.inner.lock();
      inner.running_add_indexes_merges.remove(&merger.id);
      self.pausing.notify_all();
    }
    unwrap_caught_result!(result)?;

    merge.set_merge_info(SegmentCommitInfo::new(
      seg_info,
      0,
      num_soft_deleted,
      -1,
      -1,
      -1,
      Some(StringHelper::random_id()),
    ));
    let sci = merge
      .get_merge_info_mut()
      .ok_or_else(|| LuceneError::illegal_state("merge info is none"))?;
    Arc::get_mut(&mut sci.info)
      .ok_or_else(|| LuceneError::illegal_state("Arc not unique"))?
      .replace_files(tracking_dir.take_created_files())?;
    set_diagnostics_impl(
      Arc::get_mut(&mut sci.info).ok_or_else(|| LuceneError::illegal_state("Arc not unique"))?,
      SOURCE_ADDINDEXES_READERS,
      [],
    );

    let use_compound_file = {
      let inner = self.inner.lock();
      merge.check_aborted()?;
      let sci = merge
        .info
        .as_ref()
        .ok_or_else(|| LuceneError::illegal_state("merge info is none"))?;
      self
        .config
        .get_merge_policy()
        .use_compound_file(&inner.segment_infos, sci, self)?
    };

    if use_compound_file {
      let sci = merge
        .get_merge_info_mut()
        .ok_or_else(|| LuceneError::illegal_state("merge info is none"))?;
      let info =
        Arc::get_mut(&mut sci.info).ok_or_else(|| LuceneError::illegal_state("Arc not unique"))?;
      // Track the compound files separately on the scheduler-provided merge
      // directory so a partial conversion can be cleaned up.
      let mut tracking_cfs_dir = TrackingDirectoryWrapper::new(&merge_directory);
      let files_to_delete = create_compound_file(
        &self.info_stream,
        &mut tracking_cfs_dir,
        info,
        &context,
        IOConsumerImpl1::new(self),
      )?;
      // The segment now lists the compound files. Delete the original files returned by the
      // conversion.
      self.delete_new_files(files_to_delete.iter(), None)?;
      info.set_use_compound_file(true);
    }

    let sci = merge
      .info
      .take()
      .ok_or_else(|| LuceneError::illegal_state("merge info is none"))?;
    merge.set_merge_info(sci);
    let info = merge
      .get_merge_info_mut()
      .ok_or_else(|| LuceneError::illegal_state("merge info is none"))?;
    let info =
      Arc::get_mut(&mut info.info).ok_or_else(|| LuceneError::illegal_state("Arc not unique"))?;
    // Write .si after compound-file creation so it stays outside the compound
    // file and records the final compound-file flag.
    self
      .config
      .get_codec()
      .segment_info_format()
      .write(&tracking_dir, info, &context)?;
    // Collect files here. The writer registers all segments from this add_indexes call together.
    info.add_files(tracking_dir.take_created_files())?;

    Ok(())
  }
  /// Copies a segment without decoding it, replacing the source segment name in
  /// file names and metadata. On failure, clean up the successfully copied prefix.
  fn copy_segment_as_is<SD>(
    &self,
    info: &SegmentCommitInfo<SD>,
    seg_name: Arc<str>,
    context: &IOContext,
  ) -> Result<SegmentCommitInfo<D>>
  where
    SD: Directory,
  {
    // Preserve the source segment's metadata under its new name in the destination directory.
    let mut new_info = SegmentInfo::new(
      self.directory_orig.clone(),
      info.info.get_version_ref().cloned(),
      info.info.get_min_version(),
      seg_name,
      info.info.max_doc()?,
      info.info.get_use_compound_file(),
      info.info.get_has_blocks(),
      Some(info.info.get_codec()?.clone()),
      info.info.get_diagnostics().clone(),
      *info.info.get_id(),
      info.info.get_attributes()?.clone(),
      info.info.get_index_sort(),
    )?;

    new_info.set_imported_files(info.info.files()?)?;

    let mut new_info_per_commit = SegmentCommitInfo::new(
      new_info,
      info.get_del_count(),
      info.get_soft_del_count(),
      info.get_del_gen(),
      info.get_field_infos_gen(),
      info.get_doc_values_gen(),
      info.get_id().copied(),
    );
    new_info_per_commit.set_imported_field_infos_files(info.get_field_infos_files());
    new_info_per_commit.set_doc_values_updates_files(std::borrow::Cow::Borrowed(
      info.get_doc_values_updates_files(),
    ));
    let seg_name = new_info_per_commit.info.name.as_ref();
    let files = info.files_for_read()?;
    let mut new_filename = seg_name.to_owned();
    let mut copied_count = 0;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      for file in files.iter() {
        new_filename.truncate(seg_name.len());
        new_filename.push_str(IndexFileNames::strip_segment_name(file));
        self
          .directory
          .copy_from(info.info.dir.as_ref(), file, &new_filename, context)?;
        copied_count += 1;
      }
      Ok(())
    }));
    if !matches!(&result, Ok(Ok(()))) {
      // Only the successfully copied prefix is known to exist under the new segment name.
      let copied_files: HashSet<_> = files
        .iter()
        .take(copied_count)
        .map(|file| renamed_segment_file(seg_name, file))
        .collect();
      self.delete_new_files(copied_files.iter(), None)?;
    }
    unwrap_caught_result!(result)?;
    #[cfg(debug_assertions)]
    {
      let copied_files: HashSet<_> = files
        .iter()
        .map(|file| renamed_segment_file(seg_name, file))
        .collect();
      debug_assert_eq!(
        copied_files,
        new_info_per_commit.files()?,
        "copiedFiles={copied_files:?} vs newInfoPerCommit.files()={:?}",
        new_info_per_commit.files()?
      );
    }

    Ok(new_info_per_commit)
  }

  /// Returns the bytes charged to writers pending or undergoing a flush.
  pub fn get_flushing_bytes(&self) -> Result<i64> {
    self.ensure_open()?;
    Ok(self.doc_writer.get_flushing_bytes())
  }

  /// Tries to flush a per-thread buffer on the calling thread, first taking pending
  /// work and otherwise selecting the largest eligible active writer. This can
  /// offload flushing from an indexing thread without marking all buffers pending
  /// as [`Self::flush`] does. See [`Self::ram_bytes_used`] for memory usage.
  ///
  /// Returns `false` if no buffer was available. A `true` result means a flush ran
  /// and events were processed. More than one buffer can be flushed, for example
  /// during a concurrent full flush.
  pub fn flush_next_buffer(&self) -> Result<bool>
  where
    D: 'static,
  {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<bool> {
      let body_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<bool> {
          if self.doc_writer.flush_one_dwpt(self)? {
            self.process_events(true)?;
            // A per-thread writer was flushed and its events were processed.
            Ok(true)
          } else {
            Ok(false)
          }
        }));
      if body_result.is_err() {
        self.tragic_event(&body_result, "flushNextBuffer", None)?;
      }
      unwrap_caught_result!(body_result)
    }));

    self.maybe_close_on_tragic_event(None)?;
    unwrap_caught_result!(result)
  }

  fn prepare_commit_internal(&self, commit_lock: Option<&CommitInner<D>>) -> Result<i64>
  where
    D: 'static,
  {
    let commit_guard = if commit_lock.is_none() {
      Some(self.commit_lock.lock())
    } else {
      None
    };
    let commit_lock = match commit_lock {
      Some(lock) => lock,
      None => commit_guard
        .as_deref()
        .ok_or_else(|| LuceneError::illegal_state("commit lock is missing"))?,
    };
    commit_lock.start_commit_time.set(Instant::now());

    self.do_ensure_open(false)?;
    if self.info_stream.is_enabled("IW") {
      self.info_stream.message("IW", "prepareCommit: flush")?;
      self.info_stream.message(
        "IW",
        &format!("  index before flush {}", self.seg_string(None)?),
      )?;
    }

    if let Some(t) = self.tragedy.get() {
      let mut error =
        LuceneError::illegal_state("this writer hit an unrecoverable error; cannot commit");
      error.add_suppressed(t.clone());
      return Err(error);
    }

    if commit_lock.pending_commit.borrow().is_some() {
      return Err(LuceneError::illegal_state(
        "prepareCommit was already called with no corresponding call to commit",
      ));
    }

    if let Some(ref s) = self.hooks {
      s.do_before_flush()?
    }
    self.test_point("startDoFlush")?;

    // Carry the snapshot, its protected files and the sequence boundary across
    // full flush, optional merges and commit preparation.
    let mut to_commit: Option<Arc<Mutex<SegmentInfos<D>>>> = None;
    let mut any_changes = false;
    let mut protected_files = None;
    let mut seq_no: i64 = 0;
    let mut point_in_time_merges: Option<UpdatePendingMergesResult<D>> = None;
    let stop_adding_merged_segments = Arc::new(AtomicBool::new(false));
    let max_commit_merge_wait_millis = self.config.get_max_full_flush_merge_wait_millis();
    // Follow the full-flush path, then clone the segment list and protect its
    // files while the writer is still locked.
    let tragic_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      let flush_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
          let _guard = self.full_flush_lock.lock();
          let mut flush_success = false;
          let mut success = false;
          let body_res =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
              seq_no = self.doc_writer.flush_all_threads(self, &self.config.base)?;
              if seq_no < 0 {
                any_changes = true;
                seq_no = -seq_no;
              }
              if !any_changes {
                // Segment publication increments the flush count. Count an empty full
                // flush here when the sequence number did not signal flushed documents.
                self.flush_count.fetch_add(1, Ordering::SeqCst);
              }

              self.publish_flushed_segments(true)?;
              // Leave merge triggering disabled while processing events here to avoid deadlock.
              self.process_events(false)?;

              flush_success = true;

              self.apply_all_deletes_and_updates()?;

              {
                let mut inner = self.inner.lock();
                self.write_reader_pool(true, &mut *inner)?;
                if inner.change_count != self.last_commit_change_count.load(Ordering::SeqCst) {
                  // When changes require a new commit, advance the version now so a
                  // near-real-time reopen can observe the change. Publication of segments_N
                  // comes later, after preparation.
                  inner.change_count += 1;
                  inner.segment_infos.changed();
                }
                if let Some(commit_ud) = &inner.commit_user_data
                  && inner.segment_infos.get_user_data() != commit_ud
                {
                  let v = commit_ud.clone();
                  inner.segment_infos.set_user_data(Some(v), false);
                }
                // Clone the segment infos while holding the full-flush and writer locks
                // so a commit cannot capture a partial update, such as the delete
                // without the corresponding add.
                let commit_infos =
                  to_commit.insert(Arc::new(Mutex::new(inner.segment_infos.try_clone()?)));
                self
                  .pending_commit_change_count
                  .store(inner.change_count, Ordering::SeqCst);
                // Pin the snapshot files through sync. A concurrent merge can replace
                // their segments in the live index before the commit finishes.
                let files = commit_infos.lock().files_to_sync()?;
                inner.deleter.inc_ref_files(files.iter())?;

                if max_commit_merge_wait_millis > 0 {
                  // `write_reader_pool` has already written and checkpointed the files
                  // that `prepare_point_in_time_merge` needs.
                  point_in_time_merges = self.prepare_point_in_time_merge(
                    Arc::clone(commit_infos),
                    stop_adding_merged_segments.clone(),
                    MergeTrigger::Commit,
                    PointInTimeMergeFinished::NoOp,
                    &mut inner,
                  )?;
                }
                if point_in_time_merges.is_none() {
                  protected_files = Some(files);
                }
              }
              success = true;
              Ok(())
            }));
          if !success && self.info_stream.is_enabled("IW") {
            self
              .info_stream
              .message("IW", "encountered an error during prepare_commit")?;
          }
          // End the full flush even on failure, using the flush result to decide
          // how to handle the pending per-thread writers.
          self
            .doc_writer
            .finish_full_flush(flush_success, &self.config.base)?;
          if let Some(ref s) = self.hooks {
            s.do_after_flush()?
          }
          unwrap_caught_result!(body_res)
        }));

      if flush_result.is_err() {
        self.tragic_event(&flush_result, "prepareCommit", Some(commit_lock))?;
      }
      unwrap_caught_result!(flush_result)
    }));
    self.maybe_close_on_tragic_event(Some(commit_lock))?;
    unwrap_caught_result!(tragic_res)?;

    if let Some(ref point_in_time_merges) = point_in_time_merges {
      let event_listener = self.config.get_index_writer_event_listener();
      let combined_states = (!point_in_time_merges.rejected_merges.is_empty())
        .then(|| point_in_time_merges.merge_states());
      let merge_states = combined_states
        .as_deref()
        .unwrap_or(&point_in_time_merges.registered_merges);
      event_listener.begin_merge_on_full_flush(merge_states);

      {
        let merge_source = self.new_merge_source()?;
        self
          .config
          .get_merge_scheduler()
          .merge(merge_source, MergeTrigger::Commit)?;
      }
      point_in_time_merges.await_merges(Duration::from_millis(max_commit_merge_wait_millis as u64));

      if self.info_stream.is_enabled("IW") {
        self
          .info_stream
          .message("IW", "done waiting for merges during commit")?;
      }
      event_listener.end_merge_on_full_flush(merge_states);

      {
        // Stop accepting merge outputs under the same writer lock used by the
        // completion callback to update this snapshot.
        let _inner = self.inner.lock();
        stop_adding_merged_segments.store(true, Ordering::SeqCst);
      }
    }

    // Do this after handling point-in-time merges, which may change the files.
    let to_commit = to_commit.ok_or_else(|| LuceneError::illegal_state("toCommit is none"))?;
    let files = match protected_files {
      Some(files) => files,
      None => to_commit.lock().files_to_sync()?,
    };
    *commit_lock.files_to_commit.borrow_mut() = Some(Arc::new(files));
    let mut ret = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
      if any_changes {
        self.maybe_merge.store(true, Ordering::SeqCst);
      }
      let to_commit_for_commit = if point_in_time_merges.is_none() {
        match Arc::try_unwrap(to_commit) {
          Ok(snapshot) => snapshot.into_inner(),
          Err(shared) => shared.lock().try_clone()?,
        }
      } else {
        to_commit.lock().try_clone()?
      };
      self.start_commit(Some(to_commit_for_commit), commit_lock)?;
      if commit_lock.pending_commit.borrow().is_none() {
        Ok(-1)
      } else {
        Ok(seq_no)
      }
    }));
    if !matches!(&ret, Ok(Ok(_))) {
      let dec_ref_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut inner = self.inner.lock();
        let files_to_commit = commit_lock.files_to_commit.borrow_mut().take();
        match files_to_commit {
          Some(files_to_commit) => inner.deleter.dec_ref(files_to_commit.iter()),
          None => Ok(()),
        }
      }));
      ret.add_suppressed(
        dec_ref_result,
        "panic while releasing files after prepare commit failure",
      );
    }
    unwrap_caught_result!(ret)
  }

  /// Allows a commit or near-real-time reader to wait for small segments to
  /// merge, reducing the number of tiny segments in its snapshot.
  ///
  /// Acquire merge readers while holding the writer lock so concurrent
  /// deletions and updates cannot leak into the snapshot. When a wrapped
  /// merge finishes in time, replace its source segments in `merging_segment_infos`
  /// with the merged segment as it stood at the snapshot boundary. Changes
  /// made while the merge was running belong to a later view of the index.
  fn prepare_point_in_time_merge(
    &self,
    merging_segment_infos: Arc<Mutex<SegmentInfos<D>>>,
    stop_collecting_merge_results: Arc<AtomicBool>,
    trigger: MergeTrigger,
    merge_finished: PointInTimeMergeFinished<D>,
    inner: &mut Inner<D>,
  ) -> Result<Option<UpdatePendingMergesResult<D>>>
  where
    D: 'static,
  {
    debug_assert!(
      matches!(trigger, MergeTrigger::GetReader | MergeTrigger::Commit),
      "illegal trigger: {:?}",
      trigger
    );

    // Wrap each selected merge so it can update the point-in-time view as well as the live
    // index.
    let mut point_in_time_merges = self.update_pending_merges(
      &OneMergeWrappingMergePolicy::new(
        self.config.get_merge_policy().as_ref().clone(),
        PointInTimeOneMerge::new(
          merging_segment_infos,
          stop_collecting_merge_results,
          trigger,
          merge_finished,
        ),
      ),
      trigger,
      UNBOUNDED_MAX_MERGE_SEGMENTS,
      Some(inner),
    )?;

    if let Some(ref mut point_in_time_merges) = point_in_time_merges {
      let mut close_readers = true;
      let init_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
        point_in_time_merges.for_each_merge_mut(inner, |merge, segment_infos, deleter| {
          let context = IOContext::with_merge(merge.get_store_merge_info())?;
          merge.init_merge_readers(|sci_id: &Arc<str>| -> Result<MergeReaderSR<D>> {
            let sci = segment_infos.index_of(sci_id).ok_or_else(|| {
              LuceneError::illegal_state(format!("segment info with id={} not found", sci_id))
            })?;
            let rld = self.get_pooled_instance(sci, true)?.ok_or_else(|| {
              LuceneError::illegal_state("failed to get pooled instance for merge")
            })?;
            // `set_is_merging` tracks doc values updates separately so they can be
            // applied to the merged segment when the merge finishes.
            rld.set_is_merging();
            rld.get_reader_for_merge(&context, sci, |reader| {
              deleter.inc_ref_files(reader.reader.get_segment_info().files_for_read()?.iter())
            })
          })
        })?;

        close_readers = false;
        Ok(())
      }));

      if close_readers {
        // Reader setup failed. Remove these pending merges and release the readers already
        // acquired.
        point_in_time_merges.for_each_merge_mut_removing_pending(inner, |merge, inner| {
          let abort_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.abort_one_merge(merge, inner)
          }));
          self.merge_finish(&merge.stat, Some(inner));
          unwrap_caught_result!(abort_result)
        })?;
      }
      unwrap_caught_result!(init_result)?;
    }

    Ok(point_in_time_merges)
  }

  /// Writes pooled doc values updates and, when `write_deletes` is true, pending
  /// live documents. Checkpoints changed files and checks pooled segments for
  /// fully deleted ones that the merge policy permits dropping.
  pub(crate) fn write_reader_pool(&self, write_deletes: bool, inner: &mut Inner<D>) -> Result<()> {
    if write_deletes {
      if self
        .reader_pool
        .commit(&mut inner.segment_infos, &self.global_field_number_map)?
      {
        self.check_point_no_sis(inner)?;
      }
    } else {
      // Only write the doc values updates.
      if self
        .reader_pool
        .write_all_doc_values_updates(&mut inner.segment_infos, &self.global_field_number_map)?
      {
        self.checkpoint(inner)?;
      }
    }
    // Collect eligible fully deleted segments before mutating the list. Skip
    // segments without a pooled entry instead of opening readers for this check.
    let mut to_drop = smallvec::SmallVec::<Arc<str>, 1>::new();

    for info in inner.segment_infos.iter() {
      if let Some(rld) = self.reader_pool.get(info, false, None)?
        && self.is_fully_deleted(rld.as_ref(), info, inner)?
      {
        to_drop.push(Arc::clone(&info.info.id_key));
      }
    }

    for seg_id in &to_drop {
      self.drop_deleted_segment(seg_id, inner)?;
    }
    if !to_drop.is_empty() {
      self.checkpoint(inner)?;
    }

    Ok(())
  }
  /// Replaces the live commit user data. Keys and values may independently be
  /// owned strings or string references. The iterator is consumed immediately
  /// and the entries are collected into an owned map under the writer lock.
  ///
  /// This counts as a committable change even without other writes. Set the data
  /// before [`Self::prepare_commit`] to include it in that snapshot. Changes made
  /// after preparation apply to a later commit.
  pub fn set_live_commit_data<I, K, V>(&self, commit_user_data: I)
  where
    I: IntoIterator<Item = (K, V)>,
    K: Into<String>,
    V: Into<String>,
  {
    self.set_live_commit_data_with_version(commit_user_data, true);
  }
  /// Collects the commit data immediately and always increments the change count.
  /// `do_increment_version` independently controls whether the segment list version
  /// also advances.
  pub fn set_live_commit_data_with_version<I, K, V>(
    &self,
    commit_user_data: I,
    do_increment_version: bool,
  ) where
    I: IntoIterator<Item = (K, V)>,
    K: Into<String>,
    V: Into<String>,
  {
    let mut inner = self.inner.lock();

    inner.commit_user_data = Some(
      commit_user_data
        .into_iter()
        .map(|(key, value)| (key.into(), value.into()))
        .collect(),
    );
    if do_increment_version {
      inner.segment_infos.changed();
    }
    inner.change_count += 1;
  }
  /// Clones the live user data under the writer lock. It is initialized from the
  /// opening segment metadata, which can supply an empty map even before the
  /// first call to [`Self::set_live_commit_data`].
  pub fn get_live_commit_data(&self) -> Option<HashMap<String, String>> {
    let inner = self.inner.lock();
    inner.commit_user_data.clone()
  }

  pub(crate) fn write_some_doc_values_updates(&self) -> Result<()> {
    if let Some(_guard) = self.write_doc_values_lock.try_lock() {
      let ram_buffer_size_mb = self.config.get_ram_buffer_size_mb();
      // With RAM flushing enabled, try to write updates when pooled readers
      // account for more than half the RAM budget.
      if ram_buffer_size_mb != DISABLE_AUTO_FLUSH as f64 {
        let start_ns = Instant::now();
        let mut ram_bytes_used = self.reader_pool.ram_bytes_used();
        let limit = (0.5 * ram_buffer_size_mb * 1024.0 * 1024.0) as i64;

        if ram_bytes_used > limit {
          if self.info_stream.is_enabled("BD") {
            self.info_stream.message(
              "BD",
              &format!(
                "now write some pending DV updates: {:.2} MB used vs IWC Buffer {:.2} MB",
                ram_bytes_used as f64 / 1024.0 / 1024.0,
                ram_buffer_size_mb
              ),
            )?;
          }
          // Visit readers in descending order of their sampled memory use.
          let readers = self.reader_pool.get_readers_by_ram();
          let mut count = 0;

          for rld in readers {
            if ram_bytes_used <= limit {
              break;
            }
            // Only some pooled bytes belong to writable doc values updates. Reduce
            // the estimate by the measured change after each write.
            let bytes_used_before = rld.ram_bytes_used.load(Ordering::SeqCst);
            if bytes_used_before == 0 {
              continue; // Skip the writer lock for an entry with no recorded bytes.
            }
            // Lock the writer separately for each entry so other operations can run
            // between expensive writes.
            {
              // The snapshot keeps the entry alive, but its segment or pool mapping
              // may have disappeared. Another thread may already have written the
              // updates. Skip missing entries without reopening them.
              let mut inner = self.inner.lock();
              let Some(info) = inner.segment_infos.index_of_mut(&rld.info_id) else {
                continue;
              };
              if self.reader_pool.get(info, false, None)?.is_none() {
                continue;
              }

              if rld.write_field_updates(
                &self.directory,
                &self.global_field_number_map,
                self.buffered_updates_stream.get_completed_del_gen(),
                self.info_stream.as_ref(),
                Some(info),
              )? {
                self.check_point_no_sis(&mut inner)?;
              }
            }

            let bytes_used_after = rld.ram_bytes_used.load(Ordering::SeqCst);
            ram_bytes_used -= bytes_used_before - bytes_used_after;
            count += 1;
          }

          if self.info_stream.is_enabled("BD") {
            self.info_stream.message(
                            "BD",
                            &format!(
                                "done write some DV updates for {} segments: now {:.2} MB used vs IWC Buffer {:.2} MB; took {:.2} sec",
                                count,
                                self.reader_pool.ram_bytes_used() as f64 / 1024.0 / 1024.0,
                                ram_buffer_size_mb,
                                start_ns.elapsed().as_secs_f64(),
                            ),
                        )?;
          }
        }
      }
      drop(_guard)
    }
    Ok(())
  }
  /// Checks whether the writer is open.
  ///
  /// # Parameters
  /// * `fail_if_closing` - if true, also fail when [`IndexWriter`] is in the process of closing
  ///   (`closing=true`) but not yet done closing (`closed=false`).
  ///
  /// # Errors
  /// Returns [`LuceneErrorKind::AlreadyClosed`] if the writer is closed,
  /// or if it is closing and `fail_if_closing` is `true`.
  pub(crate) fn do_ensure_open(&self, fail_if_closing: bool) -> Result<()> {
    if self.closed.load(Ordering::SeqCst)
      || (fail_if_closing && self.closing.load(Ordering::SeqCst))
    {
      let error_opt = self.tragedy.get();
      let message = "this IndexWriter is closed";
      match error_opt {
        Some(err) => {
          let mut error = LuceneError::already_closed(message);
          error.add_suppressed(err.clone());
          Err(error)
        },
        None => Err(LuceneError::already_closed(message)),
      }
    } else {
      Ok(())
    }
  }
  /// Rejects operations once closing has started, including after the writer has closed.
  pub(crate) fn ensure_open(&self) -> Result<()> {
    self.do_ensure_open(true)
  }

  /// Returns whether the change count or buffered work suggests an uncommitted
  /// change. A delete that matches nothing can make this true. A merge finishing
  /// after the commit snapshot can also make it true immediately after commit.
  pub fn has_uncommitted_changes(&self) -> Result<bool> {
    let change_count = self.inner.lock().change_count;
    Ok(
      change_count != self.last_commit_change_count.load(Ordering::SeqCst)
        || self.has_changes_in_ram()?,
    )
  }

  /// Checks for pending document writer changes or buffered update packets.
  /// This check does not compare the live and committed change counts.
  pub(crate) fn has_changes_in_ram(&self) -> Result<bool> {
    Ok(self.doc_writer.any_changes()? || self.buffered_updates_stream.any())
  }

  pub(crate) fn commit_internal<P>(&self, merge_policy: &P) -> Result<i64>
  where
    P: MergePolicy<D> + ?Sized,
    D: 'static,
  {
    if self.info_stream.is_enabled("IW") {
      self.info_stream.message("IW", "commit: start")?;
    }

    let seq_no: i64;

    {
      let commit_lock = self.commit_lock.lock();
      self.do_ensure_open(false)?;

      if self.info_stream.is_enabled("IW") {
        self.info_stream.message("IW", "commit: enter lock")?;
      }

      if commit_lock.pending_commit.borrow().is_none() {
        if self.info_stream.is_enabled("IW") {
          self.info_stream.message("IW", "commit: now prepare")?;
        }
        seq_no = self.prepare_commit_internal(Some(&commit_lock))?;
      } else {
        if self.info_stream.is_enabled("IW") {
          self.info_stream.message("IW", "commit: already prepared")?;
        }
        seq_no = self.pending_seq_no.load(Ordering::SeqCst);
      }
      self.finish_commit(&commit_lock)?;
    }

    // Schedule follow-up merges after releasing the commit lock to avoid deadlock.
    if self.maybe_merge.swap(false, Ordering::SeqCst) {
      self.maybe_merge_with_max_num_segments(
        merge_policy,
        MergeTrigger::FullFlush,
        UNBOUNDED_MAX_MERGE_SEGMENTS,
      )?;
    }

    Ok(seq_no)
  }

  pub(crate) fn finish_commit(&self, commit_lock: &CommitInner<D>) -> Result<()>
  where
    D: 'static,
  {
    let mut commit_completed = false;
    let try_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      let mut inner = self.inner.lock();
      self.do_ensure_open(false)?;

      if let Some(t) = self.tragedy.get() {
        let mut error = LuceneError::illegal_state(
          "this writer hit an unrecoverable error; cannot complete commit",
        );
        error.add_suppressed(t.clone());
        return Err(error);
      }

      let mut pending_commit = commit_lock.pending_commit.borrow_mut().take();
      match pending_commit.as_mut() {
        Some(pending) => {
          let body_res =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
              if self.info_stream.is_enabled("IW") {
                self
                  .info_stream
                  .message("IW", "commit: pendingCommit != null")?;
              }

              let committed_segments_file_name = pending.finish_commit(self.directory.as_ref())?;
              // The commit is visible now. A subsequent failure is tragic for this writer.
              commit_completed = true;

              if self.info_stream.is_enabled("IW") {
                self.info_stream.message(
                  "IW",
                  &format!(
                    "commit: done writing segments file \"{}\"",
                    committed_segments_file_name
                  ),
                )?;
              }

              // Checkpoint directly with the file deleter to preserve `change_count`.
              inner
                .deleter
                .checkpoint(pending, true, self.config.get_index_deletion_policy())?;

              // Carry the published generation back to the live segment list.
              inner.segment_infos.update_generation(pending);

              self.last_commit_change_count.store(
                self.pending_commit_change_count.load(Ordering::SeqCst),
                Ordering::SeqCst,
              );

              inner.rollback_segments = std::mem::take(&mut pending.segments);

              Ok(())
            }));

          let files_to_commit = commit_lock.files_to_commit.borrow_mut().take();
          let close_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            files_to_commit
              .as_ref()
              .ok_or_else(|| LuceneError::illegal_state("no files"))
              .and_then(|files| inner.deleter.dec_ref(files.iter()))
          }));

          self.pausing.notify_all();

          IOUtils::use_or_suppress_caught_result(body_res, close_res)?;
        },
        None => {
          debug_assert!(commit_lock.files_to_commit.borrow().is_none());
          if self.info_stream.is_enabled("IW") {
            self
              .info_stream
              .message("IW", "commit: pendingCommit == null; skip")?;
          }
        },
      }

      Ok(())
    }));

    if !matches!(&try_res, Ok(Ok(()))) {
      if self.info_stream.is_enabled("IW")
        && let Some(failure) = try_res.caught_failure("panic while finishing commit")
      {
        self.info_stream.message(
          "IW",
          &format!("encountered an error during finish_commit: {}", failure),
        )?;
      }
      if commit_completed {
        self.tragic_event(&try_res, "finishCommit", Some(commit_lock))?;
      }
    }
    unwrap_caught_result!(try_res)?;

    if self.info_stream.is_enabled("IW") {
      self.info_stream.message(
        "IW",
        &format!(
          "commit: took {:.1} msec",
          commit_lock.start_commit_time.get().elapsed().as_millis() as f64
        ),
      )?;
      self.info_stream.message("IW", "commit: done")?;
    }

    Ok(())
  }
  /// Flushes buffered documents, applies updates and allows merges. This does
  /// not sync and publish a new commit. Use [`Self::commit`] for that.
  pub fn flush(&self) -> Result<()>
  where
    D: 'static,
  {
    self.flush_with_apply_merge_deletes(true, true)
  }
  /// Flushes buffered documents and writes eligible pooled updates. Set
  /// `apply_all_deletes` to resolve all pending packets and include live-docs
  /// changes. Set `trigger_merge` to allow merge selection when the flush reports
  /// work or consumes a pending merge request.
  pub(crate) fn flush_with_apply_merge_deletes(
    &self,
    trigger_merge: bool,
    apply_all_deletes: bool,
  ) -> Result<()>
  where
    D: 'static,
  {
    // Run without holding the writer lock. The merge scheduler may take a long time,
    // and holding the lock can deadlock if `ConcurrentMergeScheduler` stalls while
    // too many merges are already running.

    // Allow flushing during close by passing `false` to `do_ensure_open`.
    self.do_ensure_open(false)?;
    if self.do_flush(apply_all_deletes)? && trigger_merge {
      self.maybe_merge_with_max_num_segments(
        &*self.config.get_merge_policy(),
        MergeTrigger::FullFlush,
        UNBOUNDED_MAX_MERGE_SEGMENTS,
      )?;
    }
    Ok(())
  }
  /// Returns whether the full flush reported flushed documents or consumed a
  /// pending merge request. Applying deletes alone need not set this flag.
  fn do_flush(&self, apply_all_deletes: bool) -> Result<bool>
  where
    D: 'static,
  {
    if let Some(t) = self.tragedy.get() {
      let mut error =
        LuceneError::illegal_state("this writer hit an unrecoverable error; cannot flush");
      error.add_suppressed(t.clone());
      return Err(error);
    }

    if let Some(ref s) = self.hooks {
      s.do_before_flush()?;
    }

    self.test_point("startDoFlush")?;

    let mut success = false;
    let body_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<bool> {
      if self.info_stream.is_enabled("IW") {
        self.info_stream.message(
          "IW",
          &format!("  start flush: applyAllDeletes={}", apply_all_deletes),
        )?;
        self.info_stream.message(
          "IW",
          &format!("  index before flush {}", self.seg_string(None)?),
        )?;
      }

      let any_changes = {
        let _guard = self.full_flush_lock.lock();
        let mut flush_success = false;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<bool> {
          let any_changes = self.doc_writer.flush_all_threads(self, &self.config.base)? < 0;
          if !any_changes {
            // Count an empty flush here. Publishing a flushed segment counts it separately.
            self.flush_count.fetch_add(1, Ordering::SeqCst);
          }
          self.publish_flushed_segments(true)?;
          flush_success = true;
          Ok(any_changes)
        }));
        self
          .doc_writer
          .finish_full_flush(flush_success, &self.config.base)?;
        self.process_events(false)?;
        unwrap_caught_result!(result)?
      };

      if apply_all_deletes {
        self.apply_all_deletes_and_updates()?;
      }

      let any_changes = any_changes | self.maybe_merge.swap(false, Ordering::SeqCst);

      {
        let mut inner = self.inner.lock();
        self.write_reader_pool(apply_all_deletes, &mut *inner)?;
        if let Some(ref s) = self.hooks {
          s.do_after_flush()?;
        }
        success = true;
      }

      Ok(any_changes)
    }));

    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<bool> {
      if body_result.is_err() {
        self.tragic_event(&body_result, "doFlush", None)?;
      }
      unwrap_caught_result!(body_result)
    }));

    if !success {
      if self.info_stream.is_enabled("IW") {
        self
          .info_stream
          .message("IW", "encountered an error during flush")?;
      }
      self.maybe_close_on_tragic_event(None)?;
    }
    unwrap_caught_result!(res)
  }

  fn apply_all_deletes_and_updates(&self) -> Result<()>
  where
    D: 'static,
  {
    #[cfg(test)]
    let _execution_scope = ExecutionScope::enter(
      ExecutionOwner::IndexWriter,
      ExecutionMethod::ApplyAllDeletesAndUpdates,
    );
    self.flush_deletes_count.fetch_add(1, Ordering::SeqCst);
    if self.info_stream.is_enabled("IW") {
      self.info_stream.message(
                "IW",
                &format!(
                    "now apply all deletes for all segments buffered updates bytesUsed={} reader pool bytesUsed={}",
                    self.buffered_updates_stream.ram_bytes_used()?,
                    self.reader_pool.ram_bytes_used()
                ),
            )?;
    }
    self.buffered_updates_stream.wait_apply_all(self)
  }
  #[cfg(test)]
  pub(crate) fn get_docs_writer(&self) -> &DocumentsWriter<D, FlushNotificationsImpl> {
    &self.doc_writer
  }
  /// Return the number of documents currently buffered in RAM.
  pub fn num_ram_docs(&self) -> Result<i32> {
    let _inner = self.inner.lock();
    self.ensure_open()?;
    let v = self.doc_writer.get_num_docs();
    Ok(v)
  }
  fn ensure_valid_merge<CR>(&self, merge: &OneMerge<D, CR>, inner: &Inner<D>) -> Result<()>
  where
    CR: CodecReader,
  {
    for info in merge.stat.segments.iter() {
      if !inner.segment_infos.contains(info) {
        return Err(LuceneError::merge(format!(
          "MergePolicy selected a segment ({}) that is not in the current index {}",
          info,
          self.seg_string(Some(inner))?
        )));
      }
    }

    Ok(())
  }

  /// Carries changes made after merge readers were opened into the pooled state
  /// of the merged segment. Remap new hard deletes and completed doc values
  /// updates for surviving documents, including clears. Leave unfinished packets
  /// to retry against the new segment. This step stages changes in the pool.
  /// Writing update files and advancing their file generations happen later.
  fn commit_merged_deletes_and_updates<DM>(
    &self,
    merge: &mut OneMergeSR<D>,
    doc_maps: &[DM],
    inner: &mut MutexGuard<'_, Inner<D>>,
  ) -> Result<Arc<ReadersAndUpdates<D>>>
  where
    DM: DocMap,
  {
    self.merge_finished_gen.fetch_add(1, Ordering::SeqCst);

    self.test_point("startCommitMergeDeletes")?;

    let source_segments = merge.stat.segments.as_slice();
    // Advance the merge counter so concurrent update resolution can detect
    // that its segment snapshot may need another pass.
    let mut min_gen: i64 = i64::MAX;

    let sci = merge
      .info
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("merge segment info is missing"))?;
    // Get the merged segment's pooled state before collecting late deletes and updates.
    let merged_deletes_and_updates = self.get_pooled_instance(sci, true)?.ok_or_else(|| {
      LuceneError::illegal_state("failed to get pooled instance for a merged segment")
    })?;

    let _ = merged_deletes_and_updates.get_del_count(sci);

    // Group remapped updates by field and then by delete generation.
    let mut mapped_dv_updates: HashMap<_, HashMap<_, _>> = HashMap::new();
    let mut any_dv_updates = false;
    debug_assert_eq!(source_segments.len(), doc_maps.len());
    for (i, info_id) in source_segments.iter().enumerate() {
      let info = inner.segment_infos.index_of(info_id).ok_or_else(|| {
        LuceneError::illegal_state(format!("segment info with id={} not found", info_id))
      })?;

      min_gen = std::cmp::min(info.get_buffered_deletes_gen(), min_gen);

      let max_doc = info.info.max_doc()?;

      // Opening the merge readers retained a reference, so this entry must still be in the
      // pool.
      let rld = self.get_pooled_instance(info, false)?.ok_or_else(|| {
        LuceneError::illegal_state(format!("seg={} not found in reader pool", info.info.name))
      })?;

      let seg_doc_map = &doc_maps[i];

      // Reconcile the original and current hard-live masks for this input.
      let merge_reader = merge.get_merge_reader();
      Self::carry_over_hard_deletes(
        merged_deletes_and_updates.as_ref(),
        max_doc,
        merge_reader[i].hard_live_docs.as_ref(),
        rld.get_hard_live_docs().as_ref(),
        seg_doc_map,
        sci,
      )?;

      // Remap completed doc values updates into the output ID space. A packet
      // still being resolved must notice the merge and retry on the output.
      let merging_dv_updates = rld.get_merging_dv_updates();
      for (field, updates_list) in merging_dv_updates {
        let mut completed = updates_list
          .into_iter()
          .filter(|updates| !self.buffered_updates_stream.still_running(updates.del_gen))
          .peekable();
        if completed.peek().is_none() {
          continue;
        }
        #[cfg(debug_assertions)]
        let field_name = field.clone();
        let mapped_field = mapped_dv_updates.entry(field).or_default();

        for updates in completed {
          #[cfg(debug_assertions)]
          debug_assert_eq!(field_name, updates.field);
          if let std::collections::hash_map::Entry::Vacant(e) = mapped_field.entry(updates.del_gen)
          {
            let v = match updates.type_ {
              DocValuesType::Numeric => {
                let sub_update1 = NumericDocValuesFieldUpdates::new()?;
                DocValuesFieldUpdates::new(
                  sci.info.max_doc()?,
                  updates.del_gen,
                  updates.field.clone(),
                  sub_update1.sub_type(),
                  sub_update1,
                )?
              },
              DocValuesType::Binary => {
                let sub_update2 = BinaryDocValuesFieldUpdates::new()?;
                DocValuesFieldUpdates::new(
                  sci.info.max_doc()?,
                  updates.del_gen,
                  updates.field.clone(),
                  sub_update2.sub_type(),
                  sub_update2,
                )?
              },
              _ => {
                return Err(LuceneError::illegal_state(
                  "unsupported DocValues type during merge",
                ));
              },
            };
            e.insert(v);
          }
          let mapped_updates = mapped_field
            .get_mut(&updates.del_gen)
            .ok_or_else(|| LuceneError::illegal_state("mapped doc values updates are missing"))?;

          let mut it = updates.iterator()?;
          loop {
            let doc = it.next_doc()?;
            if doc == NO_MORE_DOCS {
              break;
            }
            let mapped_doc = seg_doc_map.get(doc)?;
            // Carry over updates only for documents that survived the merge.
            if mapped_doc != -1 {
              if it.has_value()? {
                mapped_updates.add_iterator(mapped_doc, &it)?;
              } else {
                mapped_updates.reset(mapped_doc)?;
              }
              any_dv_updates = true;
            }
          }
        }
      }
    }

    if any_dv_updates {
      // Finish the remapped packets and attach them to the output's pooled state.
      for d in mapped_dv_updates.into_values() {
        for mut updates in d.into_values() {
          updates.finish()?;
          merged_deletes_and_updates.add_dv_update(updates)?;
        }
      }
    }
    merge
      .info
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("merge.info is none"))?
      .set_buffered_deletes_gen(min_gen)?;

    Ok(merged_deletes_and_updates)
  }
  /// Maps new hard deletions from one merge input to surviving output IDs.
  fn carry_over_hard_deletes<DM, B1, B2>(
    merged_readers_and_updates: &ReadersAndUpdates<D>,
    max_doc: i32,
    prev_hard_live_docs: Option<&B1>, // Hard-live mask when the merge reader opened.
    current_hard_live_docs: Option<&B2>, // Hard-live mask at merge publication.
    seg_doc_map: &DM,
    info: &SegmentCommitInfo<D>,
  ) -> Result<()>
  where
    DM: DocMap,
    B1: Bits,
    B2: Bits,
  {
    // With mixed soft and hard deletes, only carry over deletes for documents that
    // still have an entry in `seg_doc_map`. This also handles `MergePolicy`
    // implementations that change the live-docs mask used to build that mapping.
    if let Some(current_hard_live_docs) = current_hard_live_docs {
      let max_doc_usize = max_doc as usize;
      let carry_over_delete = |doc_id: usize| -> Result<bool> {
        Ok(seg_doc_map.get(doc_id as i32)? != -1 && !current_hard_live_docs.get(doc_id)?)
      };

      if let Some(prev_hard_live_docs) = prev_hard_live_docs {
        // Both hard-live masks must span all document slots in the input.
        debug_assert!(prev_hard_live_docs.length() == max_doc_usize);
        debug_assert!(current_hard_live_docs.length() == max_doc_usize);

        // The merge already omitted documents deleted at its start. Only a
        // transition from live to deleted needs to be carried over.

        // Copy-on-write preserves the old mask. Equal identities let us skip the
        // scan. A replacement mask requires comparing individual documents.
        if current_hard_live_docs.identity() != prev_hard_live_docs.identity() {
          // Check the old and current bits for each input document.
          for j in 0..max_doc_usize {
            if !(prev_hard_live_docs.get(j)?) {
              // A hard deletion cannot be undone.
              debug_assert!(!(current_hard_live_docs.get(j)?));
            } else if carry_over_delete(j)? {
              // Delete the surviving output slot corresponding to this input.
              merged_readers_and_updates.delete(seg_doc_map.get(j as i32)?, info, None)?;
            }
          }
        }
      } else {
        debug_assert!(current_hard_live_docs.length() == max_doc_usize);
        // Without a previous mask, every input slot was initially hard-live.
        for j in 0..max_doc {
          if carry_over_delete(j as usize)? {
            merged_readers_and_updates.delete(seg_doc_map.get(j)?, info, None)?;
          }
        }
      }
    }
    Ok(())
  }
  fn commit_merge<DM>(&self, merge: &mut OneMergeSR<D>, doc_maps: &[DM]) -> Result<bool>
  where
    DM: DocMap,
  {
    let mut inner = self.inner.lock();
    merge.on_merge_complete(&mut inner)?;
    self.test_point("startCommitMerge")?;

    if let Some(t) = self.tragedy.get() {
      let mut error =
        LuceneError::illegal_state("this writer hit an unrecoverable error; cannot complete merge");
      error.add_suppressed(t.clone());
      return Err(error);
    }

    debug_assert!(merge.stat.register_done.load(Ordering::Acquire));

    // An explicit cancellation or rollback can abort a merge before publication.
    // Discard its private output without changing the live segment list.
    if merge.is_aborted() {
      // Drop a pooled output reader before deleting its files. The segment was
      // never published to near-real-time readers, but an open handle could still
      // prevent deletion (LUCENE-5434).
      if let Some(ref info) = merge.info {
        self
          .reader_pool
          .drop(info.info.get_id_key(), &mut inner.segment_infos)?;
        // Delete the unreferenced output after releasing any pooled reader.
        self.delete_new_files(info.files_for_read()?.iter(), Some(&inner))?;
      } else {
        return Err(LuceneError::illegal_state("merge info is none"));
      }

      return Ok(false);
    }

    let merged_updates = if merge
      .info
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("merge segment info is missing"))?
      .info
      .max_doc()?
      == 0
    {
      None
    } else {
      Some(self.commit_merged_deletes_and_updates(merge, doc_maps, &mut inner)?)
    };
    // The merge output must still be private while we reconcile changes to its inputs.
    let sci = merge
      .info
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("merge segment info is missing"))?;
    debug_assert!(!inner.segment_infos.contains(sci.info.get_id_key()));

    let all_deleted = merge.stat.segments.is_empty()
      || sci.info.max_doc()? == 0
      || match merged_updates.as_ref() {
        Some(merged_updates) => self.is_fully_deleted(merged_updates.as_ref(), sci, &inner)?,
        None => false,
      };

    if self.info_stream.is_enabled("IW")
      && all_deleted
      && let Some(ref info) = merge.info
    {
      self.info_stream.message(
        "IW",
        &format!("merged segment {} is 100% deleted; skipping insert", info),
      )?;
    }
    let drop_segment = all_deleted;

    // Neither an empty input list nor an output with zero slots can yield a live segment.
    debug_assert!(!merge.stat.segments.is_empty() || drop_segment);
    debug_assert!(sci.info.max_doc()? != 0 || drop_segment);

    if let Some(merged_updates) = merged_updates {
      let mut success = false;
      let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
        if drop_segment {
          merged_updates.drop_changes();
        }
        // Skip the live-segment assertion. The output has not yet been inserted
        // into the writer's segment list.
        self.release_with_assert(&merged_updates, false, &mut inner, merge.info.as_mut())?;
        success = true;
        Ok(())
      }));

      if !success {
        merged_updates.drop_changes();
        let info_id = merge
          .info
          .as_ref()
          .ok_or_else(|| LuceneError::illegal_state("merge segment info is missing"))?
          .info
          .get_id_key();
        self.reader_pool.drop(info_id, &mut inner.segment_infos)?;
      }
      unwrap_caught_result!(res)?;
    }

    // Change the segment list only after releasing pooled updates. A failure
    // while writing live documents during release must still be able to abort publication.
    let merge_id = merge
      .info
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("merge segment info is missing"))?
      .info
      .id_key
      .clone();
    inner
      .segment_infos
      .apply_merge_changes(&merge.stat.segments, &mut merge.info, drop_segment)?;

    // Release the document slots reclaimed by this merge.
    let del_doc_count = if drop_segment {
      // Dropping the output releases all input slots. Deletions in merging
      // segments deferred this adjustment until merge completion.
      merge.total_max_doc
    } else {
      // The merge's SegmentCommitInfo has moved to `IndexWriter::inner::segment_infos`.
      let merge_sci = inner.segment_infos.index_of(&merge_id).ok_or_else(|| {
        LuceneError::illegal_state(
          "merge's SegmentCommitInfo not in IndexWriter#inner#segment_infos",
        )
      })?;
      merge.total_max_doc - merge_sci.info.max_doc()?
    };
    debug_assert!(del_doc_count >= 0);
    self.adjust_pending_num_docs(-(del_doc_count as i64));

    if drop_segment {
      let merge_sci = merge
        .info
        .as_ref()
        .ok_or_else(|| LuceneError::illegal_state("merge info is none"))?;
      debug_assert!(!inner.segment_infos.contains(merge_sci.info.get_id_key()));
      let merge_info_id = merge_sci.info.get_id_key();
      self
        .reader_pool
        .drop(merge_info_id, &mut inner.segment_infos)?;
      // The discarded output was not checkpointed. Remove its unreferenced files.
      self.delete_new_files(merge_sci.files_for_read()?.iter(), Some(&inner))?;
    }

    {
      // Release the input readers before checkpointing so their files can be
      // deleted. Still attempt the checkpoint if reader cleanup fails.
      let close_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        self.close_merge_readers(merge, false, drop_segment, Some(&mut inner))
      }));
      let checkpoint_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.checkpoint(&mut inner)));
      IOUtils::use_or_suppress_caught_result(close_result, checkpoint_result)?;
    }

    if self.info_stream.is_enabled("IW") {
      self.info_stream.message(
        "IW",
        &format!("after commitMerge: {}", self.seg_string(Some(&inner))?),
      )?;
    }

    if merge.stat.max_num_segments() != UNBOUNDED_MAX_MERGE_SEGMENTS && !drop_segment {
      // Keep the output eligible for subsequent steps of this forced merge.
      inner
        .segments_to_merge
        .entry(merge_id.to_string())
        .or_insert(Some(false));
    }

    Ok(true)
  }

  fn handle_merge_exception<CR>(
    &self,
    result: CaughtResult,
    merge: &OneMerge<D, CR>,
    inner: Option<&mut Inner<D>>,
  ) -> Result<()>
  where
    CR: CodecReader,
  {
    if matches!(&result, Ok(Ok(()))) {
      return Err(LuceneError::illegal_argument(
        "merge result must contain a failure",
      ));
    }
    if self.info_stream.is_enabled("IW") {
      self.info_stream.message(
        "IW",
        &format!(
          "handle_merge_exception: merge={} error={}",
          Self::segment_ids_to_string(&merge.stat.segments),
          result.display()
        ),
      )?;
    }

    // Store the error on the merge so a waiting `force_merge` sees its cause.
    merge.set_exception(result);
    self.add_merge_exception(merge, inner);
    let result = merge
      .get_exception()
      .ok_or_else(|| LuceneError::illegal_state("merge error must be present"))?;

    if matches!(
      result
        .as_ref()
        .map(|result| result.as_ref().map_err(LuceneError::kind)),
      Ok(Err(LuceneErrorKind::MergeAborted(_)))
    ) {
      // An internal merge can be cancelled by delete_all or rollback. Propagate
      // an external merge cancellation so its caller can unwind the import.
      if merge.is_external {
        return unwrap_caught_result!(result);
      }
      Ok(())
    } else {
      IOUtils::rethrow_always(result)
    }
  }

  /// Initializes and runs a registered merge, then releases its registration.
  /// A successful merge replaces its inputs with one segment or drops them all
  /// if there is no output to retain.
  fn merge(&self, merge: &mut OneMergeSR<D>) -> Result<()>
  where
    D: 'static,
  {
    #[cfg(test)]
    let _execution_scope =
      ExecutionScope::enter(ExecutionOwner::IndexWriter, ExecutionMethod::Merge);
    #[cfg(test)]
    if let Some(s) = &self.hooks {
      s.do_before_merge(&merge.stat)?;
    }
    let mut success = false;
    let merge_policy = self.config.get_merge_policy();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      let inner_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
          let merge_result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
              self.merge_init(merge)?;
              // The output still belongs to the merge. Only commit_merge can move a
              // retained output into the writer's live segment list.
              self.merge_middle(merge, &*merge_policy)?;
              self.merge_success(merge)?;
              success = true;
              Ok(())
            }));
          match merge_result {
            Ok(Ok(())) => Ok(()),
            merge_result => self.handle_merge_exception(merge_result, merge, None),
          }
        }));

      let finally_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
          let mut inner = self.inner.lock();
          // Clean up after failure. An earlier cleanup or a successful commit may
          // already have released the input readers.
          if !success {
            self.close_merge_readers(merge, true, false, Some(&mut inner))?;
          }
          self.merge_finish(&merge.stat, Some(&mut inner));

          if !success {
            if self.info_stream.is_enabled("IW") {
              self
                .info_stream
                .message("IW", "encountered an error during merge")?;
            }
          } else if !merge.is_aborted()
            && (merge.stat.max_num_segments() != UNBOUNDED_MAX_MERGE_SEGMENTS
              || (!self.closed.load(SeqCst) && !self.closing.load(SeqCst)))
          {
            // The new segment layout may make other merges worthwhile.
            self.update_pending_merges(
              &*merge_policy,
              MergeTrigger::MergeFinished,
              merge.stat.max_num_segments(),
              Some(&mut inner),
            )?;
          }
          Ok(())
        }));
      IOUtils::finally_caught_result(inner_result, finally_result)
    }));
    if !matches!(&result, Ok(Ok(()))) {
      // Report a tragic failure only after removing this merge from the running set. Otherwise
      // rollback could wait for its own merge thread.
      self.tragic_event(&result, "merge", None)?;
    }
    unwrap_caught_result!(result)
  }
  fn merge_success(&self, _merge: &OneMergeSR<D>) -> Result<()> {
    #[cfg(test)]
    if let Some(hooks) = &self.hooks {
      hooks.merge_success(&_merge.stat)?;
    }
    Ok(())
  }
  fn abort_one_merge(&self, merge: &mut OneMergeSR<D>, inner: &mut Inner<D>) -> Result<()> {
    merge.set_aborted()?;
    self.close_merge_readers(merge, true, false, Some(inner))
  }

  /// Checks eligibility and queues a nonconflicting merge, returning its shared
  /// status. Returns the original proposal on rejection, for example if an input
  /// is no longer live or is already merging.
  fn register_merge(
    &self,
    mut merge: OneMergeSR<D>,
    inner: &mut Inner<D>,
  ) -> Result<RegisterMergeResult<D>> {
    if self.register_merge_state(&mut merge, inner)? {
      let merge_stat = merge.stat.clone();
      inner.pending_merges.push_back(merge);
      Ok(RegisterMergeResult::Registered(merge_stat))
    } else {
      Ok(RegisterMergeResult::Rejected(Box::new(merge)))
    }
  }

  fn register_merge_state(&self, merge: &mut OneMergeSR<D>, inner: &mut Inner<D>) -> Result<bool> {
    if merge.stat.register_done.load(Ordering::Acquire) {
      return Ok(true);
    }
    debug_assert!(!merge.stat.segments.is_empty());

    if !inner.merges.are_enabled() {
      self.abort_one_merge(merge, inner)?;
      return Err(LuceneError::merge_abort(format!(
        "merge is aborted: {}",
        Self::segment_ids_to_string(&merge.stat.segments)
      )));
    }

    let mut is_external = false;

    // Reject overlapping or obsolete proposals before queueing the merge. A busy scheduler may
    // already have registered some of the same segments.
    for info_id in merge.stat.segments.iter() {
      if inner.merging_segments.contains(info_id.as_ref()) {
        return Ok(false);
      }
      if !inner.segment_infos.contains(info_id) {
        return Ok(false);
      }

      let info = inner
        .segment_infos
        .index_of_live(info_id)
        .ok_or_else(|| LuceneError::illegal_state(format!("segment {info_id} is not live")))?;
      if !info.info.dir.is_same_identity(&self.directory_orig) {
        is_external = true;
      }

      if inner.segments_to_merge.contains_key(info_id.as_ref()) {
        merge
          .stat
          .set_max_num_segments(inner.merge_max_num_segments);
      }
    }
    self.ensure_valid_merge(merge, inner)?;

    merge.stat.merge_gen = inner.merge_gen;
    merge.is_external = is_external;

    // Reserve the inputs under the writer lock so a competing proposal cannot
    // claim them. The scheduler moves this merge to the running set later.
    inner.merging_segments.reserve(merge.stat.segments.len());
    if self.info_stream.is_enabled("IW") {
      let mut builder = String::from("registerMerge merging= [");
      for id in &inner.merging_segments {
        builder.push_str(id);
        builder.push_str(", ");
      }
      builder.push(']');
      self.info_stream.message("IW", &builder)?;
    }

    for info_id in merge.stat.segments.iter() {
      inner.merging_segments.insert(Arc::clone(info_id));
    }

    debug_assert!(merge.estimated_merge_bytes.load(Ordering::SeqCst) == 0);
    debug_assert!(merge.total_merge_bytes.load(Ordering::SeqCst) == 0);

    let mut est_bytes: i64 = 0;
    let mut total_bytes: i64 = 0;

    for info_id in merge.stat.segments.iter() {
      let info = inner
        .segment_infos
        .index_of(info_id)
        .ok_or_else(|| LuceneError::illegal_state("{} not in IndexWriter's segment_infos"))?;
      let max_doc = info.info.max_doc()?;
      if max_doc > 0 {
        let del_count = self.num_deleted_docs(info)?;
        debug_assert!(del_count <= max_doc);

        let del_ratio = (del_count as f64) / (max_doc as f64);
        est_bytes += (info.size_in_bytes()? as f64 * (1.0 - del_ratio)) as i64;
        total_bytes += info.size_in_bytes()?;
      }
    }

    merge
      .estimated_merge_bytes
      .store(est_bytes, Ordering::SeqCst);
    merge.total_merge_bytes.store(total_bytes, Ordering::SeqCst);
    // Publish registration only after recording the inputs and byte estimates.
    merge.stat.register_done.store(true, Ordering::Release);
    Ok(true)
  }
  /// Waits for relevant update packets before acquiring the writer lock for
  /// merge initialization. Releases the registration if initialization fails.
  pub(crate) fn merge_init(&self, merge: &mut OneMergeSR<D>) -> Result<()>
  where
    D: 'static,
  {
    // Resolve packets that affect these inputs before locking the writer.
    self
      .buffered_updates_stream
      .wait_apply_for_merge(&merge.stat.segments, self)?;

    let mut success = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      self.merge_init_(merge)?;
      success = true;
      Ok(())
    }));
    if !success {
      if self.info_stream.is_enabled("IW") {
        self
          .info_stream
          .message("IW", "encountered an error in merge_init")?;
      }
      self.merge_finish(&merge.stat, None);
    }
    unwrap_caught_result!(result)
  }

  fn merge_init_(&self, merge: &mut OneMergeSR<D>) -> Result<()> {
    let mut inner = self.inner.lock();
    self.test_point("startMergeInit")?;

    debug_assert!(merge.stat.register_done.load(Ordering::Acquire));
    debug_assert!(
      merge.stat.max_num_segments() == UNBOUNDED_MAX_MERGE_SEGMENTS
        || merge.stat.max_num_segments() > 0
    );

    if let Some(t) = self.tragedy.get() {
      let mut error =
        LuceneError::illegal_state("this writer hit an unrecoverable error; cannot merge");
      error.add_suppressed(t.clone());
      return Err(error);
    }

    if merge.info.is_some() {
      // The merge is already initialized.
      return Ok(());
    }

    merge.merge_init();

    if merge.is_aborted() {
      return Ok(());
    }

    if self.info_stream.is_enabled("IW") {
      self.info_stream.message(
        "IW",
        &format!(
          "now apply deletes for {} merging segments",
          merge.stat.segments.len()
        ),
      )?;
    }

    // Persist pending updates before opening merge readers so the merged segment sees the
    // latest DocValues.
    // TODO: Without reader pooling, consider reusing readers opened for updates when the merge
    // starts.
    if self.reader_pool.write_doc_values_updates_for_merge(
      merge.stat.segments.as_ref(),
      &mut inner.segment_infos,
      &self.global_field_number_map,
    )? {
      self.checkpoint(&mut inner)?;
    }

    let mut has_blocks = false;
    for info_id in merge.stat.segments.iter() {
      let info = inner
        .segment_infos
        .index_of(info_id)
        .ok_or_else(|| LuceneError::illegal_state("{} not in IndexWriter's segment_infos"))?;
      if info.info.get_has_blocks() {
        has_blocks = true;
        break;
      }
    }
    // Allocate the output name while holding the writer lock. Concurrent
    // merges take names in initialization order, before the expensive merge work.
    let merge_segment_name = self.new_segment_name(Some(&mut inner));

    // SegmentMerger will derive the minimum version from the input readers.
    let mut si = SegmentInfo::new(
      self.directory_orig.clone(),
      Some((*LATEST).clone()),
      None,
      merge_segment_name,
      -1,
      false,
      has_blocks,
      Some(self.config.get_codec().clone()),
      HashMap::new(),
      StringHelper::random_id(),
      HashMap::new(),
      self.config.get_index_sort().cloned(),
    )?;

    let details = [
      (
        "mergeMaxNumSegments".to_string(),
        merge.stat.max_num_segments().to_string(),
      ),
      (
        "mergeFactor".to_string(),
        merge.stat.segments.len().to_string(),
      ),
    ];
    set_diagnostics_impl(&mut si, SOURCE_MERGE, details);

    let sci = SegmentCommitInfo::new(si, 0, 0, -1, -1, -1, Some(StringHelper::random_id()));
    merge.set_merge_info(sci);

    Ok(())
  }

  /// Releases merge registrations and wakes waiters under the writer lock.
  fn merge_finish(&self, merge: &MergeStat, inner: Option<&mut Inner<D>>) {
    let inner = match inner {
      Some(i) => i,
      None => &mut *self.inner.lock(),
    };
    // Forced merges, index additions, or `wait_for_merges` may be waiting here.
    self.pausing.notify_all();

    // Initialization and outer cleanup can both call this method. Release the
    // input registrations only while the registration flag is set.
    if merge.register_done.load(Ordering::Acquire) {
      for seg_id in merge.segments.iter() {
        inner.merging_segments.remove(seg_id.as_ref());
      }
      merge.register_done.store(false, Ordering::Release);
    }

    inner.running_merges.remove(merge);
  }

  fn close_merge_readers(
    &self,
    merge: &mut OneMergeSR<D>,
    suppress_error: bool,
    dropper_segment: bool,
    inner: Option<&mut Inner<D>>,
  ) -> Result<()> {
    let inner = match inner {
      Some(inner) => inner,
      None => &mut *self.inner.lock(),
    };
    if !merge.has_finished() {
      let drop = !suppress_error;
      let uses_pooled_readers = merge.uses_pooled_readers;
      let c = |inner: &mut Inner<D>, mr: &MergeReaderSR<D>| {
        let sr = &mr.reader;
        if uses_pooled_readers {
          let original_si = inner
            .segment_infos
            .index_of(sr.get_original_segment_info_id())
            .ok_or_else(|| {
              LuceneError::illegal_state("merge reader's original segment info could not be found")
            })?;
          // The merge still owns a reference, so its pool entry must exist.
          match self.get_pooled_instance(original_si, false)? {
            Some(rld) => {
              if drop {
                rld.drop_changes();
              } else {
                rld.drop_merging_updates(None);
              }
              rld.release(sr.as_ref(), None)?;
              self.release(rld.as_ref(), inner)?;
              if drop {
                self
                  .reader_pool
                  .drop(&rld.info_id, &mut inner.segment_infos)?;
              }
            },
            None => {
              return Err(LuceneError::illegal_state(
                "merging reader could not found in reader pool",
              ));
            },
          }
        }
        inner
          .deleter
          .dec_ref(sr.get_segment_info().files_for_read()?.iter())?;
        Ok(())
      };
      // Run the merge completion callback before cleanup can release the last reader reference.
      merge.close(inner, !suppress_error, dropper_segment, c)?;
    } else {
      debug_assert!(
        merge.get_merge_reader().is_empty(),
        "we are done but still have readers"
      );
      debug_assert!(
        suppress_error,
        "cannot be done while errors are not being suppressed"
      )
    }
    Ok(())
  }

  // Tests can inspect the last segment in the current list, if any.
  #[cfg(test)]
  pub(crate) fn newest_segment(&self) -> Option<SegmentCommitInfo<D>> {
    let inner = self.inner.lock();
    let size = inner.segment_infos.size();
    if size > 0 {
      inner.segment_infos.info(size - 1).cloned()
    } else {
      None
    }
  }

  /// Returns a string description of all segments, for debugging.
  pub(crate) fn seg_string(&self, inner: Option<&Inner<D>>) -> Result<String> {
    let inner = match inner {
      Some(inner) => inner,
      None => &mut *self.inner.lock(),
    };
    self.seg_string_from_infos(inner.segment_infos.iter())
  }

  fn seg_string_from_infos<'a, I>(&self, infos: I) -> Result<String>
  where
    I: IntoIterator<Item = &'a SegmentCommitInfo<D>>,
    D: 'a,
  {
    let mut result = String::new();
    let mut first = true;
    for info in infos {
      match self.seg_string_from_info(info) {
        Ok(s) => {
          if !first {
            result.push(' ');
          }
          result.push_str(&s);
          first = false;
        },
        Err(e) => {
          return Err(e);
        },
      }
    }
    Ok(result)
  }
  /// Returns a string description of the specified segment, for debugging.
  fn seg_string_from_info(&self, info: &SegmentCommitInfo<D>) -> Result<String> {
    let num_deleted = self.num_deleted_docs(info)?
      - info.get_del_count_with_soft_deletes(self.soft_deletes_enabled);
    Ok(info.to_string_with_pending_del_count(num_deleted)?)
  }

  fn do_wait(&self, guard: &mut MutexGuard<Inner<D>>) {
    // Wait up to one second per call so the enclosing loop can recheck its
    // condition even if a notification was missed.
    self.pausing.wait_for(guard, Duration::from_millis(1000));
  }
  // Debug-only check of file references tracked by the deleter, excluding the
  // commit file itself. This does not probe the filesystem.
  pub(crate) fn files_exist(
    to_sync: &SegmentInfos<D>,
    deleter: &IndexFileDeleter<D>,
  ) -> Result<bool> {
    let files = to_sync.files_for_read(false)?;

    for file_name in files.iter() {
      // A missing reference here can indicate that a segment list change
      // was not followed by a checkpoint.
      debug_assert!(
        deleter.exists(file_name),
        "IndexFileDeleter doesn't know about file {}",
        file_name
      );
    }

    Ok(true)
  }
  /// Prepares `pending_segments_N` for a changed snapshot, transfers it to the
  /// pending commit slot and syncs the referenced files. A later finish publishes
  /// the commit. With no change, release the protected files and skip preparation.
  pub(crate) fn start_commit(
    &self,
    mut to_sync: Option<SegmentInfos<D>>,
    commit_lock: &CommitInner<D>,
  ) -> Result<()>
  where
    D: 'static,
  {
    debug_assert!(commit_lock.files_to_commit.borrow().is_some());
    // The option lets us transfer the snapshot to the pending commit without cloning it.
    debug_assert!(to_sync.is_some());
    self.test_point("startStartCommit")?;
    debug_assert!(commit_lock.pending_commit.borrow().is_none());
    if let Some(t) = self.tragedy.get() {
      let mut error =
        LuceneError::illegal_state("this writer hit an unrecoverable error; cannot commit");
      error.add_suppressed(t.clone());
      return Err(error);
    }
    // Track which slot owns the snapshot so we can preserve the generation
    // even on failure. A failed file sync rolls back the pending commit and
    // moves the snapshot back into to_sync.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      if self.info_stream.is_enabled("IW") {
        self.info_stream.message("IW", "startCommit(): start")?;
      }

      {
        let mut inner = self.inner.lock();
        let last_commit_change_count = self.last_commit_change_count.load(Ordering::SeqCst);
        if last_commit_change_count > inner.change_count {
          return Err(LuceneError::illegal_state(format!(
            "lastCommitChangeCount={} , changeCount={}",
            last_commit_change_count, inner.change_count
          )));
        }

        if self.pending_commit_change_count.load(Ordering::SeqCst)
          == self.last_commit_change_count.load(Ordering::SeqCst)
        {
          if self.info_stream.is_enabled("IW") {
            self
              .info_stream
              .message("IW", "  skip startCommit(): no changes pending")?;
          }
          let files = commit_lock
            .files_to_commit
            .borrow_mut()
            .take()
            .ok_or_else(|| LuceneError::illegal_state("files to commit are missing"))?;
          inner.deleter.dec_ref(files.iter())?;
          return Ok(());
        }

        debug_assert!(Self::files_exist(
          to_sync
            .as_ref()
            .ok_or_else(|| LuceneError::illegal_state("segments to sync are missing"))?,
          &inner.deleter
        )?);
      }

      self.test_point("midStartCommit")?;

      let mut pending_commit_set = false;

      let mut res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
        self.test_point("midStartCommit2")?;

        {
          let inner = self.inner.lock();
          debug_assert!(commit_lock.pending_commit.borrow().is_none());
          debug_assert!(
            inner.segment_infos.get_generation()
              == to_sync
                .as_ref()
                .ok_or_else(|| LuceneError::illegal_state("segments to sync are missing"))?
                .get_generation()
          );
          // Prepare the pending segments file before moving the snapshot. An error
          // here leaves ownership with to_sync.

          to_sync
            .as_mut()
            .ok_or_else(|| LuceneError::illegal_state("segments to sync are missing"))?
            .prepare_commit(self.directory.as_ref())?;
          if self.info_stream.is_enabled("IW") {
            let file_name = IndexFileNames::file_name_from_generation(
              IndexFileNames::PENDING_SEGMENTS,
              "",
              to_sync
                .as_ref()
                .ok_or_else(|| LuceneError::illegal_state("segments to sync are missing"))?
                .get_generation(),
            );
            self.info_stream.message(
              "IW",
              &format!("startCommit: wrote pending segments file {:?}", file_name),
            )?;
          }

          pending_commit_set = true;
          *commit_lock.pending_commit.borrow_mut() = to_sync.take();
        }
        // Syncing the commit files can take tens of seconds. Release the writer's inner
        // lock for this I/O while retaining the commit lock.
        let mut files_to_sync_list = None;
        let mut success = false;
        let sync_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
          if commit_lock.pending_commit.borrow().is_none() {
            return Err(LuceneError::illegal_state("pending commit is missing"));
          }
          let files = commit_lock
            .files_to_commit
            .borrow()
            .as_ref()
            .cloned()
            .ok_or_else(|| LuceneError::illegal_state("files to commit are missing"))?;
          self.directory.sync(&files)?;
          files_to_sync_list = Some(files);
          success = true;
          Ok(())
        }));

        if !success {
          pending_commit_set = false;
          debug_assert!(commit_lock.pending_commit.borrow().is_some());
          let mut pending_commit = commit_lock
            .pending_commit
            .borrow_mut()
            .take()
            .ok_or_else(|| LuceneError::illegal_state("pending commit is missing"))?;
          pending_commit.rollback_commit(self.directory.as_ref());
          to_sync = Some(pending_commit);
        }
        unwrap_caught_result!(sync_res)?;

        if self.info_stream.is_enabled("IW") {
          self.info_stream.message(
            "IW",
            &format!(
              "done all syncs: {:?}",
              files_to_sync_list.as_deref().map_or(&[][..], Vec::as_slice)
            ),
          )?;
        }

        self.test_point("midStartCommitSuccess")?;
        Ok(())
      }));

      if !matches!(&res, Ok(Ok(()))) && !pending_commit_set {
        let mut inner = self.inner.lock();
        let message_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
          if self.info_stream.is_enabled("IW") {
            self.info_stream.message(
              "IW",
              "encountered an error while committing the segments file",
            )?;
          }
          Ok(())
        }));
        if matches!(&message_result, Ok(Ok(()))) {
          let files = commit_lock
            .files_to_commit
            .borrow_mut()
            .take()
            .ok_or_else(|| LuceneError::illegal_state("files to commit are missing"))?;
          // Release the failed commit's file references without hiding the original failure.
          let dec_ref_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            inner.deleter.dec_ref(files.iter())
          }));
          res.add_suppressed(
            dec_ref_result,
            "panic while releasing files after start commit failure",
          );
        } else {
          res = message_result;
        }
      }

      {
        let mut inner = self.inner.lock();
        // Advance the live generation from whichever slot owns the snapshot,
        // even after failure, to avoid writing the same file name twice.
        match pending_commit_set {
          true => {
            let pending_commit = commit_lock.pending_commit.borrow();
            inner.segment_infos.update_generation(
              pending_commit
                .as_ref()
                .ok_or_else(|| LuceneError::illegal_state("pending commit is missing"))?,
            );
          },
          false => {
            inner.segment_infos.update_generation(
              to_sync
                .as_ref()
                .ok_or_else(|| LuceneError::illegal_state("segments to sync are missing"))?,
            );
          },
        }
      }
      unwrap_caught_result!(res)
    }));
    if result.is_err() {
      self.tragic_event(&result, "startCommit", Some(commit_lock))?;
    }
    unwrap_caught_result!(result)?;
    self.test_point("finishStartCommit")
  }

  /// Records a fatal error or panic without closing the writer or taking writer
  /// locks. The original failure remains with the caller. Reporting it can itself
  /// fail, for example if diagnostics cannot be written.
  fn on_tragic_event<T>(&self, result: &CaughtResult<T>, location: &str) -> Result<()> {
    let tragedy = result
      .caught_failure(&format!("panic inside {location}"))
      .ok_or_else(|| LuceneError::illegal_argument("tragic result must contain a failure"))?;
    // A requested merge abort belongs in the merge cancellation path.
    debug_assert!(!matches!(tragedy.kind(), LuceneErrorKind::MergeAborted(_)));

    if self.info_stream.is_enabled("IW") {
      self.info_stream.message(
        "IW",
        &format!("hit tragic {:?} inside {}", tragedy, location),
      )?;
    }
    // Keep the first tragic failure even if another thread fails during cleanup.
    let _ = self.tragedy.set(tragedy);
    Ok(())
  }

  /// Records the first tragic failure and checks whether the writer must close,
  /// even if recording the failure panics. The caller retains the original
  /// error or panic in `result`.
  fn tragic_event<T>(
    &self,
    result: &CaughtResult<T>,
    location: &str,
    commit_lock: Option<&CommitInner<D>>,
  ) -> Result<()>
  where
    D: 'static,
  {
    let tragic_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      self.on_tragic_event(result, location)
    }));
    self.maybe_close_on_tragic_event(commit_lock)?;
    unwrap_caught_result!(tragic_result)
  }

  fn maybe_close_on_tragic_event(&self, commit_lock: Option<&CommitInner<D>>) -> Result<()>
  where
    D: 'static,
  {
    // Release the writer and full-flush locks before rollback to avoid deadlock.
    // A writer already closed by rollback needs no further cleanup.
    if self.tragedy.get().is_some() && self.should_close(false) {
      self.rollback_internal(commit_lock)?;
    }

    Ok(())
  }

  /// Returns the shared tragedy state, which contains an unrecoverable error if one occurred.
  pub fn get_tragic_exception(&self) -> TragicException {
    self.tragedy.clone()
  }

  /// Returns `true` while the writer is neither closing nor closed.
  pub fn is_open(&self) -> bool {
    !self.closing.load(Ordering::SeqCst) && !self.closed.load(Ordering::SeqCst)
  }

  // Tests use these named points to observe operations in progress.
  fn test_point(&self, message: &str) -> Result<()> {
    // Emit diagnostics on the TP channel only when test points are enabled.
    if self.enable_test_points {
      debug_assert!(self.info_stream.is_enabled("TP"));
      self.info_stream.message("TP", message)?;
    }
    Ok(())
  }
  pub(crate) fn nrt_is_current(&self, version: i64) -> Result<bool> {
    let inner = self.inner.lock();
    self.do_ensure_open(true)?;

    let is_current = version == inner.segment_infos.get_version()
      && !self.doc_writer.any_changes()?
      && !self.buffered_updates_stream.any()
      && !self.reader_pool.any_doc_values_changes();

    if self.info_stream.is_enabled("IW") && !is_current {
      self.info_stream.message(
        "IW",
        &format!(
          "nrtIsCurrent: infoVersion matches: {}; DW changes: {}; BD changes: {}",
          version == inner.segment_infos.get_version(),
          self.doc_writer.any_changes()?,
          self.buffered_updates_stream.any(),
        ),
      )?;
    }

    Ok(is_current)
  }

  pub(crate) fn is_closed(&self) -> bool {
    let _inner = self.inner.lock();
    self.closed.load(Ordering::SeqCst)
  }

  #[cfg(test)]
  pub(crate) fn is_deleter_closed(&self) -> Result<bool> {
    let inner = self.inner.lock();
    inner.deleter.is_closed(self)
  }

  /// Asks the file deleter to remove newly created files that are still
  /// unreferenced. Propagates I/O failures.
  fn delete_new_files<'a, I>(&self, files: I, inner: Option<&Inner<D>>) -> Result<()>
  where
    I: IntoIterator<Item = &'a String>,
  {
    let inner = match inner {
      Some(i) => i,
      None => &*self.inner.lock(),
    };
    inner.deleter.delete_new_files(files)
  }

  fn flush_failed(&self, files: HashSet<String>) -> Result<()> {
    // A failed flush leaves new files to delete. TODO: Should this failure also put the writer
    // into a tragic state?
    let inner = self.inner.lock();
    inner.deleter.delete_new_files(files.iter())
  }

  /// Purges publishable flush tickets in order. Publish a nonempty global packet
  /// before assigning the flushed segment its generation, so the new segment is
  /// newer than those global updates. With `forced` set, wait for the purge lock.
  /// Otherwise skip this pass if another thread is purging.
  fn publish_flushed_segments(&self, forced: bool) -> Result<()> {
    let c = |mut ticket: FlushTicket<D>| {
      let buffered_updates = ticket.take_frozen_updates();
      ticket.mark_published();
      let new_segment = ticket.take_flushed_segment();
      match new_segment {
        // A global-only ticket or a failed segment flush has no segment to publish.
        None => {
          // A failed segment ticket may have frozen no global updates. Preserve any
          // nonempty packet even when the segment itself could not be written.
          if let Some(buffered_updates) = buffered_updates
            && buffered_updates.any()
          {
            let (_, buffered_updates) = self.publish_frozen_updates(buffered_updates, None)?;
            if self.info_stream.is_enabled("IW") {
              let buffered_updates = buffered_updates
                .ok_or_else(|| LuceneError::illegal_state("published updates are missing"))?;
              self.info_stream.message(
                "IW",
                &format!("flush: push buffered updates: {buffered_updates}"),
              )?;
            }
          }
        },
        Some(mut seg) => {
          if self.info_stream.is_enabled("IW") {
            self.info_stream.message(
              "IW",
              &format!(
                "publishFlushedSegment seg-private updates={:?}",
                seg.segment_updates
              ),
            )?;
          }
          if seg.segment_updates.is_some() && self.info_stream.is_enabled("DW") {
            self.info_stream.message(
              "IW",
              &format!(
                "flush: push buffered seg private updates: {:?}",
                seg.segment_updates
              ),
            )?;
          }
          let segment_updates = seg.segment_updates.take();
          let sort_map = seg.sort_map.take();
          // Publish this segment together with its private updates and the global packet.
          self.publish_flushed_segment(
            seg.segment_info,
            seg.field_infos,
            segment_updates,
            buffered_updates,
            sort_map,
          )?;
        },
      }
      Ok(())
    };
    self.doc_writer.purge_flush_tickets(forced, c)?;
    Ok(())
  }

  /// Retains the files used by this segment snapshot, excluding `segments_N`.
  pub fn inc_ref_deleter(
    &self,
    segment_infos: &SegmentInfos<D>,
    inner: Option<&mut Inner<D>>,
  ) -> Result<()> {
    let inner = match inner {
      Some(inner) => inner,
      None => &mut *self.inner.lock(),
    };
    self.do_ensure_open(true)?;
    inner.deleter.inc_ref_from_segment(segment_infos, false)?;
    if self.info_stream.is_enabled("IW") {
      self.info_stream.message(
        "IW",
        &format!(
          "incRefDeleter for NRT reader version={} segments={}",
          segment_infos.get_version(),
          self.seg_string_from_infos(segment_infos.segments.iter())?
        ),
      )?;
    }
    Ok(())
  }
  /// Releases the file references acquired by [`Self::inc_ref_deleter`]. Other
  /// snapshots may still retain these files.
  pub fn dec_ref_deleter(
    &self,
    segment_infos: &SegmentInfos<D>,
    inner: Option<&mut Inner<D>>,
  ) -> Result<()> {
    let inner = match inner {
      Some(inner) => inner,
      None => &mut *self.inner.lock(),
    };
    self.do_ensure_open(true)?;
    inner.deleter.dec_ref_from_segment(segment_infos)?;
    if self.info_stream.is_enabled("IW") {
      self.info_stream.message(
        "IW",
        &format!(
          "decRefDeleter for NRT reader version={} segments={}",
          segment_infos.get_version(),
          self.seg_string_from_infos(segment_infos.segments.iter())?
        ),
      )?;
    }
    Ok(())
  }

  /// A negative sequence number requests event processing and a merge check.
  /// Return its positive counterpart after processing. A nonnegative number is
  /// returned unchanged without processing events.
  fn maybe_process_events(&self, mut seq_no: i64) -> Result<i64>
  where
    D: 'static,
  {
    if seq_no < 0 {
      seq_no = -seq_no;
      self.process_events(true)?;
    }
    Ok(seq_no)
  }

  fn process_events(&self, trigger_merge: bool) -> Result<()>
  where
    D: 'static,
  {
    if self.tragedy.get().is_none() {
      self.event_queue.process_events(self)?;
    }

    if trigger_merge {
      let policy = self.config.get_merge_policy();
      self.maybe_merge_with_max_num_segments(
        &*policy,
        MergeTrigger::SegmentFlush,
        UNBOUNDED_MAX_MERGE_SEGMENTS,
      )?;
    }
    Ok(())
  }

  /// Reserves document slots before publication. If the new total exceeds the
  /// limit, undo this reservation and return [`LuceneErrorKind::IllegalArgument`].
  fn reserve_docs(&self, added_num_docs: i64) -> Result<()> {
    debug_assert!(added_num_docs >= 0);

    if self.adjust_pending_num_docs(added_num_docs) > get_actual_max_docs() as i64 {
      // Undo only this increment so concurrent reservations are preserved.
      self.adjust_pending_num_docs(-added_num_docs);
      return self.too_many_docs(added_num_docs);
    }
    Ok(())
  }
  /// Does a best-effort check, that the current index would accept this many additional docs, but
  /// does not actually reserve them.
  /// # Errors
  ///
  /// Returns [`LuceneErrorKind::IllegalArgument`] if there would be too many docs.
  fn test_reserve_docs(&self, added_num_docs: i64) -> Result<()> {
    debug_assert!(added_num_docs >= 0);

    if self.pending_num_docs.load(Ordering::SeqCst) + added_num_docs > get_actual_max_docs() as i64
    {
      return self.too_many_docs(added_num_docs);
    }
    Ok(())
  }
  fn too_many_docs(&self, added_num_docs: i64) -> Result<()> {
    debug_assert!(added_num_docs >= 0);
    Err(LuceneError::illegal_argument(format!(
      "number of documents in the index cannot exceed {} (current document count is {}; added numDocs is {})",
      get_actual_max_docs(),
      self.pending_num_docs.load(Ordering::SeqCst),
      added_num_docs
    )))
  }
  /// Returns the current document-slot count, including pending reservations
  /// and deleted slots that have not yet been reclaimed.
  pub fn get_pending_num_docs(&self) -> i64 {
    self.pending_num_docs.load(Ordering::SeqCst)
  }
  /// Returns the sequence boundary reported by the document writer. The active
  /// delete queue reports its last assigned number, or the previous generation's
  /// boundary before its first assignment. The initial boundary is zero. This
  /// call does not wait for concurrent operations to return.
  pub fn get_max_completed_sequence_number(&self) -> Result<i64> {
    self.ensure_open()?;
    Ok(self.doc_writer.get_max_completed_sequence_number())
  }
  fn adjust_pending_num_docs(&self, num_docs: i64) -> i64 {
    let count = self.pending_num_docs.fetch_add(num_docs, Ordering::SeqCst) + num_docs;
    debug_assert!(count >= 0, "pendingNumDocs is negative: {}", count);
    count
  }

  fn is_fully_deleted(
    &self,
    readers_and_updates: &ReadersAndUpdates<D>,
    info: &SegmentCommitInfo<D>,
    _inner: &Inner<D>, // The borrow proves access is guarded by the writer state lock.
  ) -> Result<bool> {
    if readers_and_updates.is_fully_deleted(info)? {
      return Ok(
        !readers_and_updates.keep_fully_deleted_segment(&*self.config.get_merge_policy(), info)?,
      );
    }
    Ok(false)
  }

  pub(crate) fn release(
    &self,
    readers_and_updates: &ReadersAndUpdates<D>,
    inner: &mut Inner<D>, // The mutable borrow proves exclusive access to the writer state.
  ) -> Result<()> {
    self.release_with_assert(readers_and_updates, true, inner, None)
  }

  fn release_with_assert(
    &self,
    readers_and_updates: &ReadersAndUpdates<D>,
    assert_live_info: bool,
    inner: &mut Inner<D>, // The mutable borrow proves exclusive access to the writer state.
    merge_info: Option<&mut SegmentCommitInfo<D>>,
  ) -> Result<()> {
    if self.reader_pool.release(
      readers_and_updates,
      assert_live_info,
      &mut inner.segment_infos,
      merge_info,
      &self.global_field_number_map,
    )? {
      // Checkpoint while holding the writer lock so the file deleter cannot remove the new files.
      self.check_point_no_sis(inner)?;
    }
    Ok(())
  }

  pub(crate) fn get_pooled_instance(
    &self,
    info: &SegmentCommitInfo<D>,
    create: bool,
  ) -> Result<Option<Arc<ReadersAndUpdates<D>>>> {
    self.get_pooled_instance_helper(info, create, None)
  }

  pub(crate) fn get_pooled_instance_with_sort_map(
    &self,
    info: &SegmentCommitInfo<D>,
    create: bool,
    sort_map: Arc<DocMapImpl>,
  ) -> Result<Option<Arc<ReadersAndUpdates<D>>>> {
    self.get_pooled_instance_helper(info, create, Some(sort_map))
  }

  fn get_pooled_instance_helper(
    &self,
    info: &SegmentCommitInfo<D>,
    create: bool,
    sort_map: Option<Arc<DocMapImpl>>,
  ) -> Result<Option<Arc<ReadersAndUpdates<D>>>> {
    self.do_ensure_open(false)?;
    self.reader_pool.get(info, create, sort_map)
  }

  /// Tries to resolve a packet's deletes and doc values updates to document
  /// IDs. Concurrent indexing threads can work on different packets.
  /// Returns `false` immediately if another thread holds this packet's lock.
  /// A successful `true` also covers a packet that was already applied.
  /// Use [`Self::force_apply`] to wait for completion.
  pub(crate) fn try_apply(&self, updates: &FrozenBufferedUpdates) -> Result<bool>
  where
    D: 'static,
  {
    let _guard = updates.as_ref().try_lock();
    if _guard.is_some() {
      self.force_apply(updates)?;
      return Ok(true);
    }
    Ok(false)
  }
  /// Acquires the packet lock and returns immediately if another thread
  /// already finished the work. Otherwise resolve deletes and doc values
  /// updates against the applicable segments. A global packet may require
  /// additional passes if merges finish during resolution.
  pub(crate) fn force_apply(&self, updates: &FrozenBufferedUpdates) -> Result<()>
  where
    D: 'static,
  {
    let _guard = updates.lock();

    // Another thread may already have applied this packet.
    if updates.is_applied() {
      return Ok(());
    }
    let start_ns = Instant::now();
    debug_assert!(updates.any());
    let mut seen_segments: HashSet<Arc<str>> = HashSet::new();
    let mut iter: i32 = 0;
    let mut total_segment_count: usize = 0;
    let mut total_del_count: i64 = 0;
    let mut finished = false;

    // Keep the packet lock across passes. The writer lock protects individual
    // stages, including application. Merges can finish between stages, so check
    // the merge generation before finishing a global packet. Skip segment IDs
    // already visited on earlier passes.
    loop {
      let message_prefix = std::fmt::from_fn(|f| {
        if iter == 0 {
          Ok(())
        } else {
          write!(f, "iter {iter} ")
        }
      });

      let iter_start = Instant::now();
      let merge_gen_start = self.merge_finished_gen.load(Ordering::SeqCst);

      let del_files;
      let mut seg_states;

      {
        let mut inner = self.inner.lock();
        let v = self.get_infos_to_apply(updates, &inner)?;
        del_files = match &v {
          InfoFrom::None => break,
          InfoFrom::Updates => {
            let info_id = updates
              .private_segment
              .as_deref()
              .ok_or_else(|| LuceneError::illegal_state("private segment is missing"))?;
            let info = inner.segment_infos.index_of_live(info_id).ok_or_else(|| {
              LuceneError::illegal_state(format!("{} not in IndexWriter's segment_infos", info_id))
            })?;
            if info.has_only_base_files() {
              CheckpointFiles::Shared(Arc::clone(info.info.files_snapshot()?))
            } else {
              CheckpointFiles::Owned(info.files()?)
            }
          },
          InfoFrom::All => {
            if let [info] = inner.segment_infos.iter()
              && info.has_only_base_files()
            {
              CheckpointFiles::Shared(Arc::clone(info.info.files_snapshot()?))
            } else {
              CheckpointFiles::Owned(inner.segment_infos.files(false)?)
            }
          },
        };
        let v = match v {
          InfoFrom::None => return Err(LuceneError::unreachable("")),
          InfoFrom::Updates => Some(
            updates
              .private_segment
              .as_deref()
              .ok_or_else(|| LuceneError::illegal_state("private segment is missing"))?,
          ),
          // No segment filter for a global packet.
          InfoFrom::All => None,
        };
        // Open readers while holding the writer lock so a merge or full deletion
        // cannot remove a selected segment before we acquire its reader.
        seg_states =
          self.open_segment_states(v, &mut seen_segments, updates.del_gen(), &mut inner)?;

        if seg_states.is_empty() {
          if self.info_stream.is_enabled("BD") {
            self
              .info_stream
              .message("BD", "packet matches no segments")?;
          }
          break;
        }

        if self.info_stream.is_enabled("BD") {
          self.info_stream.message(
            "BD",
            &format!(
              "{}now apply del packet ({}) to {} segments, mergeGen {}",
              message_prefix,
              self,
              seg_states.len(),
              merge_gen_start
            ),
          )?;
        }

        total_segment_count += seg_states.len();
        // Keep the snapshot files referenced across lock releases. Otherwise a
        // merge replacing these inputs could free files still needed for resolution.
        inner.deleter.inc_ref_files(del_files.as_set().iter())?;
      }

      let mut success = false;
      let mut del_count = 0;
      {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
          // TODO: Allow concurrent resolution of deletes and updates. Borrowing
          // segment_infos from the guard currently holds the writer lock throughout apply.
          del_count = updates.apply(&seg_states, &self.inner.lock().segment_infos)?;
          success = true;
          Ok(())
        }));
        let close_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
          // Serialize the final handoff with commit_merge so a finishing merge sees the
          // resolved delete generations.
          let mut inner = self.inner.lock();
          self.finish_apply(&mut seg_states, success, del_files, &mut inner)
        }));
        IOUtils::use_or_suppress_caught_result(result, close_result)?;
      }
      // Try to reduce reader-pool memory after applying the packet.
      self.write_some_doc_values_updates()?;
      // The segment set excludes previously visited IDs, but apply returns the
      // packet's cumulative count. Adding it again on a retry can count earlier
      // passes more than once in the diagnostic total below.
      total_del_count += del_count;

      if self.info_stream.is_enabled("BD") {
        self.info_stream.message(
          "BD",
          &format!(
            "{}done inner apply del packet to {} segments; {} new deletes/updates; took {:.3} sec",
            message_prefix,
            seg_states.len(),
            del_count,
            iter_start.elapsed().as_secs_f64(),
          ),
        )?;
      }

      if updates.private_segment.is_some() {
        // A merge must wait for this segment's private packet before
        // it starts, so no merge output can require another pass.
        break;
      }

      {
        // Serialize the generation check and completion with commit_merge so
        // publication cannot slip between them.
        let _inner = self.inner.lock();
        let merge_gen_cur = self.merge_finished_gen.load(Ordering::SeqCst);

        if merge_gen_cur == merge_gen_start {
          // Mark the packet complete under the same writer lock as
          // the generation check. A merge committing next must carry
          // these updates into its output.

          self.buffered_updates_stream.finished(updates)?;
          finished = true;
          // The generation is unchanged. No merge output requires another pass.
          break;
        }
        drop(_inner)
      }

      if self.info_stream.is_enabled("BD") {
        self.info_stream.message(
          "BD",
          &format!(
            "{}concurrent merges finished; move to next iter",
            message_prefix
          ),
        )?;
      }
      // A concurrent merge may have copied only some of the updates.
      // Retry against its output to resolve the rest of this packet.

      iter += 1;
    }
    if !finished {
      // Private packets and passes without eligible segments finish here.
      self.buffered_updates_stream.finished(updates)?;
    }

    if self.info_stream.is_enabled("BD") {
      let mut message = format!(
        "done apply del packet ({}) to {} segments; {} new deletes/updates; took {:.3} sec",
        self,
        total_segment_count,
        total_del_count,
        start_ns.elapsed().as_secs_f64(),
      );
      if iter > 0 {
        write!(message, "; {} iters due to concurrent merges", iter + 1)?;
      }
      write!(
        message,
        "; {} packets remain",
        self.buffered_updates_stream.get_pending_updates_count()
      )?;
      self.info_stream.message("BD", &message)?;
    }
    Ok(())
  }

  /// Selects all segments for a global packet. A private packet is eligible only
  /// while its target is in the live list. A dropped segment can still have pooled
  /// state without being a target for this pass.
  fn get_infos_to_apply(
    &self,
    updates: &FrozenBufferedUpdates,
    inner: &Inner<D>,
  ) -> Result<InfoFrom> {
    if let Some(private_seg) = &updates.private_segment {
      if inner.segment_infos.contains(private_seg) {
        Ok(InfoFrom::Updates)
      } else {
        if self.info_stream.is_enabled("BD") {
          self.info_stream.message(
            "BD",
            "private segment already gone; skip processing updates",
          )?;
        }
        Ok(InfoFrom::None)
      }
    } else {
      Ok(InfoFrom::All)
    }
  }
  pub(crate) fn finish_apply(
    &self,
    seg_states: &mut [SegmentState<D>],
    success: bool,
    del_files: CheckpointFiles,
    inner: &mut Inner<D>, // The caller holds the writer lock.
  ) -> Result<()> {
    let close_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      self.close_segment_states(seg_states, success, inner)
    }));
    // Match the earlier increment only after closing the segment states so open handles do not
    // prevent the deleter from removing the files.
    inner.deleter.dec_ref(del_files.as_set().iter())?;
    let result = unwrap_caught_result!(close_res)?;

    if result.any_deletes() {
      self.maybe_merge.store(true, Ordering::SeqCst);
      self.checkpoint(inner)?;
    }

    if let Some(all) = result.all_deleted() {
      for seg_id in all {
        self.drop_deleted_segment(seg_id, inner)?;
      }
      self.checkpoint(inner)?;
    }

    Ok(())
  }

  /// Closes the states opened for this pass. On success, count newly deleted
  /// documents and identify fully deleted segments the policy allows us to drop.
  /// The lookup includes retained metadata for segments no longer in the live list.
  pub(crate) fn close_segment_states(
    &self,
    seg_states: &mut [SegmentState<D>],
    success: bool,
    inner: &mut Inner<D>, // The caller holds the writer lock.
  ) -> Result<ApplyDeletesResult> {
    let mut all_deleted = smallvec::SmallVec::new();
    let mut tot_del_count: i64 = 0;

    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      if success && !seg_states.is_empty() {
        let segment_infos = &inner.segment_infos;
        let infos_by_id = (seg_states.len() > 1).then(|| {
          let dropped = segment_infos.dropped_segment_commit_infos.values();
          let infos = segment_infos.iter();
          let mut by_id = HashMap::with_capacity(infos.len() + dropped.len());
          by_id.extend(
            infos
              .iter()
              .chain(dropped)
              .map(|info| (info.info.get_id_key(), info)),
          );
          by_id
        });
        for seg_state in seg_states.iter_mut() {
          let info_id = seg_state.rld.info_id.as_ref();
          let info = match &infos_by_id {
            Some(by_id) => by_id.get(info_id).copied(),
            None => segment_infos
              .dropped_segment_commit_infos
              .get(info_id)
              .or_else(|| {
                segment_infos
                  .segments
                  .iter()
                  .rfind(|info| info.info.get_id_key() == info_id)
              }),
          };
          let info = match info {
            Some(info) => info,
            None => Err(LuceneError::illegal_state(
              "could not find segment info from IndexWriter#segment_infos",
            ))?,
          };
          let before = seg_state.start_del_count as i64;
          let current = seg_state.rld.get_del_count(info) as i64;
          tot_del_count += current - before;

          let full_del_count = seg_state.rld.get_del_count(info);
          debug_assert!(
            full_del_count <= info.info.max_doc()?,
            "{} > {}",
            full_del_count,
            info.info.max_doc()?
          );

          if seg_state.rld.is_fully_deleted(info)?
            && !self
              .get_config()?
              .get_merge_policy()
              .keep_fully_deleted_segment(|| Ok(seg_state.reader.clone()))?
          {
            all_deleted.push(Arc::clone(&seg_state.rld.info_id));
          }
        }
      }
      Ok(())
    }));

    IOUtils::close_with(seg_states.iter_mut(), |state| state.close(self, inner))?;
    unwrap_caught_result!(res)?;

    if self.info_stream.is_enabled("BD") {
      self.info_stream.message(
        "BD",
        &format!(
          "closeSegmentStates: {} new deleted documents; pool {} packets; bytesUsed={}",
          tot_del_count,
          self.buffered_updates_stream.get_pending_updates_count(),
          self.reader_pool.ram_bytes_used()
        ),
      )?;
    }

    let result = ApplyDeletesResult {
      any_deletes: tot_del_count > 0,
      all_deleted: if all_deleted.is_empty() {
        None
      } else {
        Some(all_deleted)
      },
    };
    Ok(result)
  }
  /// Clones a consistent view of the current segment list under the writer lock
  /// for use by tests.
  #[cfg(test)]
  pub(crate) fn clone_segment_infos(&self) -> Result<SegmentInfos<D>> {
    let inner = self.inner.lock();
    inner.segment_infos.try_clone()
  }
  /// Computes [`DocStats`] from one sample of the buffered document count and the
  /// segment list under the writer lock. Sampling both counts together avoids
  /// observing a later `num_docs` larger than an earlier `max_doc`. Buffered deletes
  /// that have not been applied can still affect the eventual live count.
  pub fn get_doc_stats(&self) -> Result<DocStats> {
    let inner = self.inner.lock();
    self.ensure_open()?;

    let mut num_docs = self.doc_writer.get_num_docs();
    let mut max_doc = num_docs;

    for info in inner.segment_infos.iter() {
      let seg_max_doc = info.info.max_doc()?;
      max_doc += seg_max_doc;
      num_docs += seg_max_doc - self.num_deleted_docs(info)?;
    }

    debug_assert!(
      max_doc >= num_docs,
      "max_doc is less than num_docs: {} < {}",
      max_doc,
      num_docs
    );

    Ok(DocStats::new(max_doc, num_docs))
  }
  /// Opens states for eligible, previously unseen segments at or before `del_gen`.
  /// A private packet restricts the search to one segment. Close the states already
  /// opened if acquiring another reader fails.
  pub(crate) fn open_segment_states(
    &self,
    info_from: Option<&str>,
    already_seen: &mut HashSet<Arc<str>>,
    del_gen: i64,
    inner: &mut Inner<D>, // The caller holds the writer lock.
  ) -> Result<Vec<SegmentState<D>>> {
    let expected_segments = match info_from {
      Some(_) => 1,
      None => inner.segment_infos.size(),
    };
    let mut seg_states = Vec::new();
    already_seen.reserve(expected_segments.saturating_sub(already_seen.len()));

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      match info_from {
        // Visit candidates in segment-list order, skipping newer or previously seen IDs.
        None => {
          for info in inner.segment_infos.iter() {
            let info_id = info.info.get_id_key();
            if info.get_buffered_deletes_gen() <= del_gen && !already_seen.contains(info_id) {
              let rld = self
                .get_pooled_instance(info, true)?
                .ok_or_else(|| LuceneError::illegal_state("should not None"))?;
              let seg_state = SegmentState::new(rld, info)?;
              if seg_states.is_empty() {
                seg_states.reserve_exact(expected_segments);
              }
              seg_states.push(seg_state);
              already_seen.insert(Arc::clone(&info.info.id_key));
            }
          }
        },
        Some(info_id) => {
          let info = inner.segment_infos.index_of_live(info_id).ok_or_else(|| {
            LuceneError::illegal_state(format!("{} not in IndexWriter's segment_infos", info_id))
          })?;
          if info.get_buffered_deletes_gen() <= del_gen && !already_seen.contains(info_id) {
            let rld = self
              .get_pooled_instance(info, true)?
              .ok_or_else(|| LuceneError::illegal_state("should not None"))?;
            let seg_state = SegmentState::new(rld, info)?;
            seg_states = vec![seg_state];
            already_seen.insert(Arc::clone(&info.info.id_key));
          }
        },
      }
      Ok(())
    }));

    if !matches!(&result, Ok(Ok(()))) {
      let close_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        IOUtils::close_with(seg_states.iter_mut(), |state| state.close(self, inner))
      }));
      return IOUtils::use_or_suppress_caught_result(result, close_result).map(|()| seg_states);
    }

    Ok(seg_states)
  }
  fn validate(&self, info: &SegmentCommitInfo<D>) -> Result<()> {
    if !info.info.dir.is_same_identity(&self.directory_orig) {
      return Err(LuceneError::illegal_argument(
        "SegmentCommitInfo must be from the same directory",
      ));
    }
    Ok(())
  }
  /// Opens a read-only near-real-time snapshot of this writer without publishing
  /// a commit. The full flush includes buffered additions up to its boundary.
  /// Set `apply_all_deletes` to resolve all pending deletes and updates. Without
  /// it, some deleted documents may still be visible. Writing all deletes also
  /// requires applying them. Doc values updates already in the reader pool are
  /// written before the snapshot opens.
  ///
  /// Readers see imported segments only once they have been registered with the
  /// writer. Files copied by an in-progress import do not become visible one by
  /// one. There is no fixed bound on refresh latency. Reader pooling is enabled
  /// before the flush, trading memory, file descriptors and CPU time for reuse.
  /// [`IndexWriterConfig::set_merged_segment_warmer`] can reduce search latency
  /// after a large merge. Configured full-flush merges may also contribute their
  /// outputs to this snapshot.
  ///
  /// Close the returned reader when finished. An open snapshot remains usable
  /// after writer shutdown, but a writer-based refresh through
  /// [`open_if_changed`](crate::core::index::directory_reader::open_if_changed)
  /// requires an open writer.
  ///
  /// # Errors
  ///
  /// Reports incompatible delete flags, a closing or closed writer, and failures
  /// during flushing, reader creation or I/O. This API is experimental.
  pub(crate) fn get_reader(
    self: &Arc<Self>,
    apply_all_deletes: bool,
    write_all_deletes: bool,
  ) -> Result<StandardDirectoryReader<D>>
  where
    D: 'static,
  {
    #[cfg(test)]
    let _execution_scope =
      ExecutionScope::enter(ExecutionOwner::IndexWriter, ExecutionMethod::Operation);
    self.do_ensure_open(true)?;

    if write_all_deletes && !apply_all_deletes {
      return Err(LuceneError::illegal_argument(
        "applyAllDeletes must be true when writeAllDeletes=true",
      ));
    }

    let t_start = Instant::now();

    if self.info_stream.is_enabled("IW") {
      self.info_stream.message("IW", "flush at getReader")?;
    }

    // Enable pooling before flushing so readers acquired during this first
    // refresh can already be reused.
    self.reader_pool.enable_reader_pooling();

    if let Some(ref s) = self.hooks {
      s.do_before_flush()?;
    }

    let mut any_changes: bool = false;
    let max_full_flush_merge_wait_millis = self.config.get_max_full_flush_merge_wait_millis();

    // Keep the two-stage full flush active until the near-real-time reader
    // has opened. Later indexing must not publish segments or deletes into
    // the snapshot while it is being assembled.
    let mut on_get_reader_merges: Option<UpdatePendingMergesResult<D>> = None;
    let stop_collecting_merged_readers = Arc::new(AtomicBool::new(false));
    let merged_readers = Arc::new(Mutex::new(HashMap::new()));
    let opened_read_only_clones = Arc::new(Mutex::new(HashMap::new()));
    // Track the readers opened for this snapshot so we can reuse them if we wait for merges.
    let reader_factory = IOFunctionImpl::new(
      Arc::downgrade(self),
      Arc::clone(&opened_read_only_clones),
      max_full_flush_merge_wait_millis,
    );
    let mut on_get_reader_merge_resources = None;
    let mut opening_segment_infos: Option<Arc<Mutex<SegmentInfos<D>>>> = None;
    let mut reader: Option<StandardDirectoryReader<D>> = None;
    let mut success2 = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
      || -> Result<StandardDirectoryReader<D>> {
        let body_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
          || -> Result<StandardDirectoryReader<D>> {
            // The full-flush lock serializes snapshots and commit preparation.
            // Swapping the delete queue in `flush_all_threads` separates the
            // writers that belong to this snapshot from later indexing. Flush
            // control blocks publication from the new queue until `finish_full_flush`.
            //
            // Publish the flushed segments, apply pending deletes and updates
            // when requested, and open the reader on the resulting segment list
            // within that interval. Releasing the barrier early could expose the
            // delete half of an update without its replacement document.

            {
              // Serialize the full flush with other flushes and commit preparation.
              let _full_flush_lock = self.full_flush_lock.lock();
              let mut success = false;
              let flush_result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
                  // TODO: Consider exposing the full flush sequence number through the returned
                  // near-real-time reader.
                  any_changes = self.doc_writer.flush_all_threads(self, &self.config.base)? < 0;
                  if !any_changes {
                    // Count the empty flush here. Published segments increment the counter separately.
                    self.flush_count.fetch_add(1, Ordering::SeqCst);
                  }
                  self.publish_flushed_segments(true)?;
                  self.process_events(false)?;
                  if apply_all_deletes {
                    self.apply_all_deletes_and_updates()?;
                  }
                  {
                    // Hold the writer lock from writing DocValues updates through opening the
                    // reader. A merge completing in between could otherwise publish a new
                    // segment with updates still in memory.
                    // TODO: Could we clone the segment metadata and retain the readers under
                    // the lock, then finish opening the snapshot outside it?
                    let mut inner = self.inner.lock();
                    // Write pooled doc values changes before obtaining read-only clones.
                    // The flag controls whether to write pending live-docs changes too.

                    self.write_reader_pool(write_all_deletes, &mut inner)?;
                    // Keep the segment list stable while opening its readers. Releasing this
                    // lock would require a retry or an independently pinned snapshot.
                    reader = Some(open_with_reader_function(
                      self,
                      &mut &reader_factory,
                      None,
                      &mut inner,
                      apply_all_deletes,
                      write_all_deletes,
                    )?);

                    if self.info_stream.is_enabled("IW") {
                      let reader = reader.as_ref().ok_or_else(|| {
                        LuceneError::illegal_state("near-real-time reader is missing")
                      })?;
                      self.info_stream.message(
                        "IW",
                        &format!(
                          "return reader version={} reader={}",
                          reader.get_version()?,
                          reader
                        ),
                      )?;
                    }

                    if max_full_flush_merge_wait_millis > 0 {
                      // Use the segment list from the newly opened reader. It already excludes
                      // segments pruned while opening, so each entry has a corresponding reader.
                      // Capture merge inputs before ending the full flush to exclude later deletes.
                      // Wait only after releasing the full-flush lock so a fatal merge failure can
                      // run its cleanup without deadlocking.
                      let r = reader.as_ref().ok_or_else(|| {
                        LuceneError::illegal_state("near-real-time reader is missing")
                      })?;
                      let opening_segment_infos_for_merge =
                        Arc::new(Mutex::new(r.get_segment_infos().try_clone()?));
                      opening_segment_infos = Some(opening_segment_infos_for_merge.clone());
                      on_get_reader_merges = self.prepare_point_in_time_merge(
                        opening_segment_infos_for_merge,
                        stop_collecting_merged_readers.clone(),
                        MergeTrigger::GetReader,
                        PointInTimeMergeFinished::GetReader(Arc::new(
                          PointInTimeGetReaderMergeFinished::new(
                            reader_factory.clone(),
                            merged_readers.clone(),
                            stop_collecting_merged_readers.clone(),
                          ),
                        )),
                        &mut inner,
                      )?;
                      let writer = Arc::clone(self);
                      let stop_collecting_merged_readers =
                        Arc::clone(&stop_collecting_merged_readers);
                      let merged_readers = Arc::clone(&merged_readers);
                      // Stop collecting before closing readers and releasing file references.
                      // Readers already removed from the map were handed off to the new
                      // snapshot.
                      on_get_reader_merge_resources = Some(move || {
                        let mut inner = writer.inner.lock();
                        stop_collecting_merged_readers.store(true, Ordering::SeqCst);
                        let merged_readers = merged_readers.lock();
                        IOUtils::close_with(merged_readers.values(), |reader| {
                          let dec_ref_result =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                              reader
                                .get_segment_info()
                                .files()
                                .and_then(|files| inner.deleter.dec_ref(files.iter()))
                            }));
                          reader.close()?;
                          unwrap_caught_result!(dec_ref_result)
                        })
                      });
                    }
                  };
                  success = true;
                  Ok(())
                }));
              // Finish the full flush after the NRT reader opens or the attempt fails.
              self
                .doc_writer
                .finish_full_flush(success, &self.config.base)?;
              if success {
                self.process_events(false)?;
                if let Some(ref s) = self.hooks {
                  s.do_after_flush()?
                }
              } else if self.info_stream.is_enabled("IW") {
                self
                  .info_stream
                  .message("IW", "encountered an error while opening the NRT reader")?;
              }
              unwrap_caught_result!(flush_result)?;
            }

            if let Some(ref on_get_reader_merges) = on_get_reader_merges {
              let opening_segment_infos = opening_segment_infos.as_ref().ok_or_else(|| {
                LuceneError::illegal_state("point-in-time getReader SegmentInfos is none")
              })?;
              if let Some(merged_reader) = self.finish_get_reader_merge(
                &stop_collecting_merged_readers,
                &merged_readers,
                &opened_read_only_clones,
                opening_segment_infos,
                apply_all_deletes,
                write_all_deletes,
                on_get_reader_merges,
                max_full_flush_merge_wait_millis,
              )? {
                let old_reader = reader
                  .replace(merged_reader)
                  .ok_or_else(|| LuceneError::illegal_state("near-real-time reader is missing"))?;
                old_reader.close()?;
              }
            }

            any_changes |= self.maybe_merge.swap(false, Ordering::SeqCst);
            if any_changes {
              self.maybe_merge_with_max_num_segments(
                &*self.config.get_merge_policy(),
                MergeTrigger::FullFlush,
                UNBOUNDED_MAX_MERGE_SEGMENTS,
              )?;
            }

            if self.info_stream.is_enabled("IW") {
              self.info_stream.message(
                "IW",
                &format!("getReader took {} ms", t_start.elapsed().as_millis()),
              )?;
            }
            let reader = reader
              .take()
              .ok_or_else(|| LuceneError::illegal_state("near-real-time reader is missing"))?;
            success2 = true;
            Ok(reader)
          },
        ));
        if body_result.is_err() {
          self.tragic_event(&body_result, "getReader", None)?;
        }
        unwrap_caught_result!(body_result)
      },
    ));

    if !success2 {
      let close_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
          IOUtils::close_while_handling_exception_with(0..2, |operation| match operation {
            0 => match reader.take() {
              Some(reader) => reader.close(),
              None => Ok(()),
            },
            _ => match on_get_reader_merge_resources.as_mut() {
              Some(resource) => resource(),
              None => Ok(()),
            },
          });
          Ok(())
        }));
      self.maybe_close_on_tragic_event(None)?;
      unwrap_caught_result!(close_result)?;
    } else if let Some(resource) = on_get_reader_merge_resources.as_mut() {
      resource()?;
    }
    unwrap_caught_result!(result)
  }
  #[allow(clippy::too_many_arguments)]
  fn finish_get_reader_merge(
    self: &Arc<Self>,
    stop_collecting_merged_readers: &AtomicBool,
    merged_readers: &Arc<Mutex<HashMap<Arc<str>, DefaultLeafReader<D>>>>,
    opened_read_only_clones: &Arc<Mutex<HashMap<Arc<str>, DefaultLeafReader<D>>>>,
    opening_segment_infos: &Arc<Mutex<SegmentInfos<D>>>,
    apply_all_deletes: bool,
    write_all_deletes: bool,
    point_in_time_merges: &UpdatePendingMergesResult<D>,
    max_commit_merge_wait_millis: i64,
  ) -> Result<Option<StandardDirectoryReader<D>>>
  where
    D: 'static,
  {
    let merge_source = self.new_merge_source()?;
    self
      .config
      .get_merge_scheduler()
      .merge(merge_source, MergeTrigger::GetReader)?;
    point_in_time_merges.await_merges(Duration::from_millis(max_commit_merge_wait_millis as u64));

    let mut inner = self.inner.lock();
    stop_collecting_merged_readers.store(true, Ordering::SeqCst);
    let reader = self.maybe_reopen_merged_nrt_reader(
      merged_readers,
      opened_read_only_clones,
      opening_segment_infos,
      apply_all_deletes,
      write_all_deletes,
      &mut inner,
    )?;
    {
      let mut merged_readers = merged_readers.lock();
      IOUtils::close_with(merged_readers.values(), |reader| reader.close())?;
      merged_readers.clear();
    }
    Ok(reader)
  }
  #[allow(clippy::too_many_arguments)]
  fn maybe_reopen_merged_nrt_reader(
    self: &Arc<Self>,
    merged_readers: &Arc<Mutex<HashMap<Arc<str>, DefaultLeafReader<D>>>>,
    opened_read_only_clones: &Arc<Mutex<HashMap<Arc<str>, DefaultLeafReader<D>>>>,
    opening_segment_infos: &Arc<Mutex<SegmentInfos<D>>>,
    apply_all_deletes: bool,
    write_all_deletes: bool,
    inner: &mut Inner<D>,
  ) -> Result<Option<StandardDirectoryReader<D>>>
  where
    D: 'static,
  {
    if merged_readers.lock().is_empty() {
      return Ok(None);
    }
    let opening_segment_infos = Some(&*opening_segment_infos.lock());
    let mut files = Vec::new();
    let mut reader_function =
      MergedNRTReaderFunction::new(merged_readers, opened_read_only_clones, &mut files);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      open_with_reader_function(
        self,
        &mut reader_function,
        opening_segment_infos,
        inner,
        apply_all_deletes,
        write_all_deletes,
      )
    }));
    // Release the temporary file references after the open attempt. A successful reader now
    // holds its own references.
    inner.deleter.dec_ref(files.iter())?;
    unwrap_caught_result!(result).map(Some)
  }

  /// Counts documents carrying the soft-delete marker that are visible through
  /// the wrapper. Among these, count hard-live documents as soft deletes and
  /// the rest as hard deletes. A missing mask accepts every document.
  fn count_soft_deletes<L, T, T2, T3, T4>(
    &self,
    reader: &L,
    wrapped_live_docs: Option<&T>,
    hard_live_docs: Option<&T2>,
    soft_delete_counter: &T3,
    hard_delete_counter: &T4,
  ) -> Result<()>
  where
    L: LeafReader,
    T: Bits,
    T2: Bits,
    T3: Counter,
    T4: Counter,
  {
    let soft_deletes_field = self.config.get_soft_deletes_field().ok_or_else(|| {
      LuceneError::illegal_state(
        "soft_deletes_enabled is true but soft_deletes_field is not configured",
      )
    })?;
    let mut hard_delete_count = 0_i64;
    let mut soft_deletes_count = 0_i64;
    let mut soft_deleted_docs = get_doc_values_doc_id_set_iterator(soft_deletes_field, reader)?;
    if let Some(ref mut docs) = soft_deleted_docs {
      loop {
        let doc_id = docs.next_doc()?;
        if doc_id == NO_MORE_DOCS {
          break;
        }
        let is_wrapped_live = match wrapped_live_docs {
          Some(bits) => bits.get(doc_id as usize)?,
          None => true,
        };
        if is_wrapped_live {
          let is_hard_live = match hard_live_docs {
            Some(bits) => bits.get(doc_id as usize)?,
            None => true,
          };
          if is_hard_live {
            soft_deletes_count += 1;
          } else {
            hard_delete_count += 1;
          }
        }
      }
    }
    soft_delete_counter.add_and_get(soft_deletes_count);
    hard_delete_counter.add_and_get(hard_delete_count);
    Ok(())
  }

  /// Debug-checks the expected count of soft-delete markers visible through the
  /// reader's live-docs mask, without applying a second hard-live mask.
  fn assert_soft_deletes_count<L>(&self, reader: &L, expected_count: i32) -> Result<bool>
  where
    L: LeafReader,
  {
    let count = new_counter(false);
    let hard_deletes = new_counter(false);
    let live_docs = reader.get_live_docs()?;
    self.count_soft_deletes(
      reader,
      live_docs.as_ref(),
      None::<&FixedBitSet>,
      &count,
      &hard_deletes,
    )?;
    let actual = count.get() as i32;
    debug_assert!(
      actual == expected_count,
      "soft-deletes count mismatch expected: {expected_count} but actual: {actual}"
    );
    Ok(true)
  }
}
impl<D> Accountable for IndexWriter<D>
where
  D: Directory,
{
  fn ram_bytes_used(&self) -> Result<i64> {
    self.ensure_open()?;
    self.doc_writer.ram_bytes_used()
  }
}
/// Advances both the writer change count and the segment list version.
pub(crate) fn changed<D>(change_count: &mut i64, segment_infos: &mut SegmentInfos<D>) {
  *change_count += 1;
  segment_infos.changed()
}
impl<D> TwoPhaseCommit for IndexWriter<D>
where
  D: Directory + 'static,
{
  /// Prepares the first phase of a commit. Flushes buffered changes, captures a
  /// snapshot and, if there are changes, prepares `pending_segments_N` and syncs
  /// the files that snapshot references. No new commit is visible yet.
  ///
  /// Returns `-1` when nothing was prepared. Otherwise returns the inclusive
  /// sequence boundary of the snapshot. Finish with [`Self::commit`] or abandon
  /// uncommitted changes and close the writer with [`Self::rollback`]. A direct
  /// call to [`Self::commit`] performs preparation when needed.
  fn prepare_commit(&self) -> Result<i64> {
    #[cfg(test)]
    let _execution_scope =
      ExecutionScope::enter(ExecutionOwner::IndexWriter, ExecutionMethod::Operation);
    self.ensure_open()?;
    self
      .pending_seq_no
      .store(self.prepare_commit_internal(None)?, Ordering::SeqCst);
    // Trigger merges after releasing the commit lock to avoid deadlock.
    if self.maybe_merge.swap(false, Ordering::SeqCst) {
      self.maybe_merge_with_max_num_segments(
        &*self.config.get_merge_policy(),
        MergeTrigger::FullFlush,
        UNBOUNDED_MAX_MERGE_SEGMENTS,
      )?;
    }
    Ok(self.pending_seq_no.load(Ordering::SeqCst))
  }
  /// Publishes the prepared snapshot, preparing one first if necessary. It covers
  /// additions, deletes, imports and merges included at that snapshot boundary.
  /// Later changes remain pending. Preparation may wait for selected full-flush
  /// merges up to the configured timeout. Commit does not join every background merge.
  ///
  /// The commit protocol uses [`Directory::sync`] for referenced files. Durability
  /// requires the directory and storage device to honor synchronization. Volatile
  /// write caches can still lose data on power failure. Measure the cost of syncing
  /// when choosing a commit interval.
  ///
  /// Returns `-1` if nothing was committed. Otherwise all indexing operations with
  /// sequence numbers up to and including the returned boundary are reflected in
  /// this commit. See [`Self::prepare_commit`].
  fn commit(&self) -> Result<i64> {
    #[cfg(test)]
    let _execution_scope =
      ExecutionScope::enter(ExecutionOwner::IndexWriter, ExecutionMethod::Operation);
    self.ensure_open()?;
    self.commit_internal(&*self.config.get_merge_policy())
  }
  /// Closes the writer, discarding changes since the most recent commit or, if
  /// none was made, since opening. Also abandons a prepared but unpublished commit.
  fn rollback(&self) -> Result<()> {
    // Allow rollback to act like `close`, including repeated calls.

    // Only the thread that claims shutdown performs rollback. The commit lock
    // serializes that cleanup with any commit in progress.
    if self.should_close(true) {
      self.rollback_internal(None)?;
    }
    Ok(())
  }
}
pub struct IndexCommitWrapper<'a, IC, D>
where
  IC: IndexCommit<Directory = Arc<D>>,
  D: Directory,
{
  pub(crate) commit: Option<IC>,
  pub(crate) reader: Option<&'a StandardDirectoryReader<D>>,
}
impl<'a, IC, D> IndexCommitWrapper<'a, IC, D>
where
  IC: IndexCommit<Directory = Arc<D>>,
  D: Directory,
{
  pub fn new(commit: Option<IC>, reader: Option<&'a StandardDirectoryReader<D>>) -> Result<Self> {
    Ok(Self { commit, reader })
  }
}
impl<'a, D> Default for IndexCommitWrapper<'a, DummyIndexCommit<D>, D>
where
  D: Directory,
{
  fn default() -> Self {
    Self {
      commit: None,
      reader: None,
    }
  }
}
/// Experimental callback for warming a newly merged segment when reader pooling
/// is enabled, for example by opening a near-real-time reader. Warming is optional
/// and can reduce search latency after a large merge. It runs before publication
/// and before deletions that arrived during the merge are carried over.
pub trait IndexReaderWarmer<D>
where
  D: Directory,
{
  /// Warms the newly merged segment using its leaf reader before the segment is published.
  fn warm(&self, reader: &DefaultLeafReader<D>) -> Result<()>;
}

impl<D, F> IndexReaderWarmer<D> for F
where
  D: Directory,
  F: Fn(&DefaultLeafReader<D>) -> Result<()> + Send + Sync,
{
  fn warm(&self, reader: &DefaultLeafReader<D>) -> Result<()> {
    self(reader)
  }
}

pub type CustomIndexReaderWarmer<D> = Box<dyn IndexReaderWarmer<D> + Send + Sync>;

pub enum IndexReaderWarmerEnum<D>
where
  D: Directory,
{
  SimpleMergedSegmentWarmer(SimpleMergedSegmentWarmer),
  Custom(CustomIndexReaderWarmer<D>),
}

impl<D> IndexReaderWarmerEnum<D>
where
  D: Directory,
{
  pub fn custom<T>(warmer: T) -> Self
  where
    T: IndexReaderWarmer<D> + Send + Sync + 'static,
  {
    Self::Custom(Box::new(warmer))
  }
}

impl<D> From<SimpleMergedSegmentWarmer> for IndexReaderWarmerEnum<D>
where
  D: Directory,
{
  fn from(warmer: SimpleMergedSegmentWarmer) -> Self {
    Self::SimpleMergedSegmentWarmer(warmer)
  }
}

impl<D> From<CustomIndexReaderWarmer<D>> for IndexReaderWarmerEnum<D>
where
  D: Directory,
{
  fn from(warmer: CustomIndexReaderWarmer<D>) -> Self {
    Self::Custom(warmer)
  }
}

impl<D> IndexReaderWarmer<D> for IndexReaderWarmerEnum<D>
where
  D: Directory,
{
  fn warm(&self, reader: &DefaultLeafReader<D>) -> Result<()> {
    match self {
      Self::SimpleMergedSegmentWarmer(warmer) => warmer.warm(reader),
      Self::Custom(warmer) => warmer.warm(reader),
    }
  }
}

struct IOConsumerImpl1<'a, D>
where
  D: Directory,
{
  index_writer: &'a IndexWriter<D>,
}
impl<'a, D> IOConsumerImpl1<'a, D>
where
  D: Directory,
{
  fn new(index_writer: &'a IndexWriter<D>) -> Self {
    Self { index_writer }
  }
}
impl<'a, D> IOConsumer<HashSet<String>> for IOConsumerImpl1<'a, D>
where
  D: Directory,
{
  fn accept(&mut self, input: HashSet<String>) -> Result<()> {
    self.index_writer.delete_new_files(input.iter(), None)
  }
}

struct DocMapIMpl2<DM1, DM2> {
  compaction_doc_map: DM1,
  reorder_doc_map: DM2,
}
impl<DM1, DM2> DocMapIMpl2<DM1, DM2> {
  fn new(compaction_doc_map: DM1, reorder_doc_map: DM2) -> Self {
    Self {
      compaction_doc_map,
      reorder_doc_map,
    }
  }
}

impl<DM1, DM2> DocMap for DocMapIMpl2<DM1, DM2>
where
  DM1: DocMap,
  DM2: DocMap,
{
  fn get(&self, doc_id: i32) -> Result<i32> {
    let intermediate_doc_id = self.reorder_doc_map.get(doc_id)?;
    self.compaction_doc_map.get(intermediate_doc_id)
  }
}

struct DocMapImpl1<DM> {
  doc_map: DM,
  max_doc: i32,
  current_doc_base: i32,
}
impl<DM> DocMapImpl1<DM> {
  fn new(doc_map: DM, max_doc: i32, current_doc_base: i32) -> Self {
    Self {
      doc_map,
      max_doc,
      current_doc_base,
    }
  }
}
impl<DM> DocMap for DocMapImpl1<DM>
where
  DM: crate::core::index::sorter::DocMap,
{
  fn get(&self, doc_id: i32) -> Result<i32> {
    CoreHelper::check_index(doc_id, self.max_doc)?;
    self.doc_map.old_to_new(self.current_doc_base + doc_id)
  }
}

impl<D> MergeContext<D> for IndexWriter<D>
where
  D: Directory,
{
  /// Returns the deletions this merge could reclaim. A pooled reader consults
  /// [`MergePolicy::num_deletes_to_merge`]. Without a pooled entry only recorded
  /// hard deletions contribute.
  fn num_deletes_to_merge(&self, info: &SegmentCommitInfo<D>) -> Result<i32> {
    self.do_ensure_open(false)?;
    self.validate(info)?;

    let merge_policy = self.config.get_merge_policy();

    let num_deletes_to_merge = match self.get_pooled_instance(info, false)? {
      Some(rld) => rld.num_deletes_to_merge(&*merge_policy, info)?,
      None => {
        // Use recorded hard deletes as a conservative estimate when no reader is pooled.
        info.get_del_count()
      },
    };

    debug_assert!(
      num_deletes_to_merge <= info.info.max_doc()?,
      "numDeletesToMerge: {} > maxDoc: {}",
      num_deletes_to_merge,
      info.info.max_doc()?
    );

    Ok(num_deletes_to_merge)
  }

  /// Returns the pooled deletion count when available. Otherwise use segment
  /// metadata, including soft deletes only if soft deletes are enabled.
  fn num_deleted_docs(&self, info: &SegmentCommitInfo<D>) -> Result<i32> {
    self.do_ensure_open(false)?;
    self.validate(info)?;
    if let Some(rld) = self.get_pooled_instance(info, false)? {
      Ok(rld.get_del_count(info)) // Include pending deletions tracked by the pooled reader.
    } else {
      let del_count = info.get_del_count_with_soft_deletes(self.soft_deletes_enabled);
      debug_assert!(
        del_count <= info.info.max_doc()?,
        "delCount: {} maxDoc: {}",
        del_count,
        info.info.max_doc()?
      );
      Ok(del_count)
    }
  }

  fn get_info_stream(&self) -> InfoStreamMT {
    self.info_stream.clone()
  }

  /// Returns an owned snapshot of segment IDs already claimed by merges so a
  /// [`MergePolicy`] can avoid overlapping proposals. Use the supplied writer
  /// state when available, otherwise acquire the writer lock while copying the IDs.
  /// Modifying the returned set has no effect on the writer.
  fn get_merging_segments(&self, inner: Option<&Inner<D>>) -> HashSet<String> {
    let inner = match inner {
      Some(i) => i,
      None => &*self.inner.lock(),
    };
    inner
      .merging_segments
      .iter()
      .map(|id| id.to_string())
      .collect()
  }
}
pub(crate) struct Merges {
  merges_enabled: bool,
}
impl Merges {
  fn new() -> Self {
    Self {
      merges_enabled: true,
    }
  }
}

impl Merges {
  pub(crate) fn are_enabled(&self) -> bool {
    self.merges_enabled
  }

  pub(crate) fn disable(&mut self) {
    self.merges_enabled = false;
  }

  pub(crate) fn enable<D>(&mut self, writer: &IndexWriter<D>) -> Result<()>
  where
    D: Directory,
  {
    writer.ensure_open()?;
    self.merges_enabled = true;
    Ok(())
  }
}

pub(crate) struct IOFunctionImpl<D>
where
  D: Directory,
{
  writer: Weak<IndexWriter<D>>,
  opened_read_only_clones: Arc<Mutex<HashMap<Arc<str>, DefaultLeafReader<D>>>>,
  max_full_flush_merge_wait_millis: i64,
}
impl<D> Clone for IOFunctionImpl<D>
where
  D: Directory,
{
  fn clone(&self) -> Self {
    Self {
      writer: self.writer.clone(),
      opened_read_only_clones: self.opened_read_only_clones.clone(),
      max_full_flush_merge_wait_millis: self.max_full_flush_merge_wait_millis,
    }
  }
}
impl<D> IOFunctionImpl<D>
where
  D: Directory,
{
  pub(crate) fn new(
    writer: Weak<IndexWriter<D>>,
    opened_read_only_clones: Arc<Mutex<HashMap<Arc<str>, DefaultLeafReader<D>>>>,
    max_full_flush_merge_wait_millis: i64,
  ) -> Self {
    Self {
      writer,
      opened_read_only_clones,
      max_full_flush_merge_wait_millis,
    }
  }
}
impl<D> IOFunction<SegmentCommitInfo<D>, Inner<D>, DefaultLeafReader<D>> for &IOFunctionImpl<D>
where
  D: Directory,
{
  fn apply(
    &mut self,
    sci: &SegmentCommitInfo<D>,
    inner: &mut Inner<D>,
  ) -> Result<DefaultLeafReader<D>> {
    let writer = self
      .writer
      .upgrade()
      .ok_or_else(|| LuceneError::illegal_state("point-in-time getReader writer is gone"))?;
    let rld = writer
      .get_pooled_instance(sci, true)?
      .ok_or_else(|| LuceneError::illegal_state("should always be able to get pooled instance"))?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      rld
        .get_read_only_clone(IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?, sci)?
        .ok_or_else(|| LuceneError::illegal_state("should always be able to get read only clone"))
        .inspect(|segment_reader| {
          if self.max_full_flush_merge_wait_millis > 0 {
            self
              .opened_read_only_clones
              .lock()
              .insert(sci.info.name.clone(), segment_reader.clone());
          }
        })
    }));
    writer.release(rld.as_ref(), inner)?;
    unwrap_caught_result!(result)
  }
}

struct MergedNRTReaderFunction<'a, D>
where
  D: Directory,
{
  merged_readers: &'a Arc<Mutex<HashMap<Arc<str>, DefaultLeafReader<D>>>>,
  opened_read_only_clones: &'a Arc<Mutex<HashMap<Arc<str>, DefaultLeafReader<D>>>>,
  files: &'a mut Vec<String>,
}
impl<'a, D> MergedNRTReaderFunction<'a, D>
where
  D: Directory,
{
  fn new(
    merged_readers: &'a Arc<Mutex<HashMap<Arc<str>, DefaultLeafReader<D>>>>,
    opened_read_only_clones: &'a Arc<Mutex<HashMap<Arc<str>, DefaultLeafReader<D>>>>,
    files: &'a mut Vec<String>,
  ) -> Self {
    Self {
      merged_readers,
      opened_read_only_clones,
      files,
    }
  }
}
impl<'a, D> IOFunction<SegmentCommitInfo<D>, Inner<D>, DefaultLeafReader<D>>
  for MergedNRTReaderFunction<'a, D>
where
  D: Directory,
{
  fn apply(
    &mut self,
    sci: &SegmentCommitInfo<D>,
    _inner: &mut Inner<D>,
  ) -> Result<DefaultLeafReader<D>> {
    // Removing a merged reader transfers responsibility for closing it to the new directory
    // reader.
    let merged = self.merged_readers.lock().remove(&sci.info.name);
    if let Some(remove) = merged {
      match remove.get_segment_info().files_for_read()? {
        std::borrow::Cow::Borrowed(files) => self.files.extend(files.iter().cloned()),
        std::borrow::Cow::Owned(files) => self.files.extend(files),
      }
      return Ok(remove);
    }

    let reader = self
      .opened_read_only_clones
      .lock()
      .remove(&sci.info.name)
      .ok_or_else(|| LuceneError::illegal_state("point-in-time reader clone is missing"))?;
    // A reused reader is still owned by the old snapshot and needs another reference.
    reader.inc_ref()?;
    Ok(reader)
  }
}
impl<D> Display for IndexWriter<D>
where
  D: Directory,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}
enum InfoFrom {
  None,
  Updates,
  All,
}

/// Document counts sampled together by [`IndexWriter::get_doc_stats`].
#[derive(Debug, Clone, Copy)]
pub struct DocStats {
  /// Document slots in the current segments plus buffered documents. Deleted
  /// slots still count until reclaimed.
  pub max_doc: i32,

  /// Buffered documents plus segment slots minus known deletions. Unapplied
  /// buffered deletes can still lower the live count. Commit first if those
  /// deletes must be resolved before sampling.
  pub num_docs: i32,
}

impl DocStats {
  pub fn new(max_doc: i32, num_docs: i32) -> Self {
    Self { max_doc, num_docs }
  }
}

pub trait IndexWriterHooks {
  /// Test hook called before initializing a merge.
  #[cfg(test)]
  fn do_before_merge(&self, _merge: &MergeStat) -> Result<()> {
    Ok(())
  }

  /// Test hook called when the main merge work returns successfully.
  #[cfg(test)]
  fn merge_success(&self, _merge: &MergeStat) -> Result<()> {
    Ok(())
  }

  /// Called after publishing a flushed segment and after successful full-flush
  /// work. This hook can run several times before a commit and does not imply
  /// that a new `segments_N` is visible.
  fn do_after_flush(&self) -> Result<()> {
    Ok(())
  }
  /// Called before full-flush work for a flush, commit preparation or near-real-time reader.
  fn do_before_flush(&self) -> Result<()> {
    Ok(())
  }

  /// Tests can override this to enable test points. They are disabled by default.
  fn is_enable_test_points(&self) -> bool {
    false
  }
}
#[derive(Default)]
pub struct EmptyIndexWriterHooks;
impl IndexWriterHooks for EmptyIndexWriterHooks {}

pub type CustomIndexWriterHooks = Box<dyn IndexWriterHooks + Send + Sync>;
pub enum IndexWriterHooksEnum {
  EmptyIndexWriterHooks(EmptyIndexWriterHooks),
  Custom(CustomIndexWriterHooks),
}
impl IndexWriterHooksEnum {
  pub fn custom<B>(base: B) -> Self
  where
    B: IndexWriterHooks + Send + Sync + 'static,
  {
    Self::Custom(Box::new(base))
  }
}
impl From<EmptyIndexWriterHooks> for IndexWriterHooksEnum {
  fn from(base: EmptyIndexWriterHooks) -> Self {
    Self::EmptyIndexWriterHooks(base)
  }
}
impl IndexWriterHooks for IndexWriterHooksEnum {
  #[cfg(test)]
  fn do_before_merge(&self, merge: &MergeStat) -> Result<()> {
    match self {
      Self::EmptyIndexWriterHooks(inner) => inner.do_before_merge(merge),
      Self::Custom(inner) => inner.do_before_merge(merge),
    }
  }

  #[cfg(test)]
  fn merge_success(&self, merge: &MergeStat) -> Result<()> {
    match self {
      Self::EmptyIndexWriterHooks(inner) => inner.merge_success(merge),
      Self::Custom(inner) => inner.merge_success(merge),
    }
  }

  fn do_after_flush(&self) -> Result<()> {
    match self {
      Self::EmptyIndexWriterHooks(inner) => inner.do_after_flush(),
      Self::Custom(inner) => inner.do_after_flush(),
    }
  }

  fn do_before_flush(&self) -> Result<()> {
    match self {
      Self::EmptyIndexWriterHooks(inner) => inner.do_before_flush(),
      Self::Custom(inner) => inner.do_before_flush(),
    }
  }

  fn is_enable_test_points(&self) -> bool {
    match self {
      Self::EmptyIndexWriterHooks(inner) => inner.is_enable_test_points(),
      Self::Custom(inner) => inner.is_enable_test_points(),
    }
  }
}
pub(crate) type TragicException = Arc<OnceLock<LuceneError>>;

pub(crate) struct FlushNotificationsImpl {
  event_queue: Arc<EventQueue>,
}
impl FlushNotificationsImpl {
  pub fn new(event_queue: Arc<EventQueue>) -> Self {
    Self { event_queue }
  }
}
impl FlushNotifications for FlushNotificationsImpl {
  fn delete_unused_files(&self, files: HashSet<String>) -> Result<()> {
    self.event_queue.add(Event::DeleteUnusedFiles(files))
  }

  fn flush_failed<D>(&self, mut info: SegmentInfo<D>) -> Result<()> {
    match info.take_files() {
      Ok(files) => self.event_queue.add(Event::FlushFailed(files)),
      // There are no files to clean up if the segment's file set was never initialized.
      Err(error) if error.is_illegal_state_error() => Ok(()),
      Err(error) => Err(error),
    }
  }

  fn after_segments_flushed<D>(&self, writer: &IndexWriter<D>) -> Result<()>
  where
    D: Directory,
  {
    writer.publish_flushed_segments(false)
  }

  fn on_tragic_event<D>(
    &self,
    event: &CaughtResult,
    message: &str,
    writer: &IndexWriter<D>,
  ) -> Result<()>
  where
    D: Directory,
  {
    writer.on_tragic_event(event, message)
  }

  fn on_deletes_applied(&self) -> Result<()> {
    self.event_queue.add(Event::DeletesApplied)
  }

  fn on_ticket_backlog(&self) -> Result<()> {
    self.event_queue.add(Event::TicketBacklog)
  }
}

pub(crate) struct LongSupplierImpl {
  stream: Arc<BufferedUpdatesStream>,
}
impl LongSupplierImpl {
  pub fn new(stream: Arc<BufferedUpdatesStream>) -> Self {
    Self { stream }
  }
}
impl LongSupplier for LongSupplierImpl {
  fn get_as_long(&self) -> i64 {
    self.stream.get_completed_del_gen()
  }
}

use crate::core::codecs::field_infos_format::FieldInfosFormat;
use crate::core::codecs::segment_info_format::SegmentInfoFormat;
use crate::core::codecs::{Codec, CompoundFormat};
use crate::core::document::fields::Fields;
use crate::core::index::binary_doc_values_field_updates::BinaryDocValuesFieldUpdates;
use crate::core::index::buffered_updates::MAX_INT;
use crate::core::index::caching_merge_context::CachingMergeContext;
use crate::core::index::codec_reader::{CodecReader, ReorderedMergeCodecReader};
use crate::core::index::directory_reader::DirectoryReader;
use crate::core::index::doc_values_field_updates::{
  DocValuesFieldIterator, DocValuesFieldUpdates, DocValuesFieldUpdatesBase,
  DocValuesFieldUpdatesBaseEnum,
};
use crate::core::index::doc_values_type::DocValuesType;
use crate::core::index::doc_values_update::{
  BinaryDocValuesUpdate, DocValuesUpdate, DocValuesUpdateEnum, NumericDocValuesUpdate,
};
use crate::core::index::documents_writer_delete_queue::{DocumentsWriterDeleteQueue, Node};
use crate::core::index::documents_writer_flush_queue::FlushTicket;
use crate::core::index::dummy::dummy_doc_map_sorter::DummyDocMap;
use crate::core::index::dummy::dummy_index_commit::DummyIndexCommit;
use crate::core::index::field_infos::{FieldInfos, FieldNumbers, FieldNumbersLock};
use crate::core::index::filter_codec_reader::{
  CodecReaderImpl, FilterCodecReaderBits, wrap_live_docs,
};
use crate::core::index::index_commit::IndexCommit;
use crate::core::index::index_file_names::base36;
use crate::core::index::index_reader::{IndexReader, IndexReaderContextType};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::index_writer_config::{DISABLE_AUTO_FLUSH, IndexWriterConfig, OpenMode};
use crate::core::index::index_writer_event_listener::IndexWriterEventListener;
use crate::core::index::indexable_field::IndexableField;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::merge_policy::{
  MergeReader, OneMerge, OneMergeBase, OneMergeDefaults, OneMergeHook,
};
use crate::core::index::merge_trigger::MergeTrigger;
use crate::core::index::numeric_doc_values_field_updates::NumericDocValuesFieldUpdates;
use crate::core::index::one_merge_wrapping_merge_policy::{
  OneMergeUnaryOperatorBase, OneMergeWrappingMergePolicy,
};
use crate::core::index::pending_soft_deletes::count_soft_deletes;
use crate::core::index::reader_pool::ReaderPool;
use crate::core::index::readers_and_updates::ReadersAndUpdates;
use crate::core::index::segment_commit_info::{SegmentCommitInfo, validate_soft_del_count};
use crate::core::index::segment_merger::SegmentMerger;
use crate::core::index::segment_reader::DefaultLeafReader;
use crate::core::index::simple_merged_segment_warmer::SimpleMergedSegmentWarmer;
use crate::core::index::slow_composite_codec_reader_wrapper::wrap;
use crate::core::index::sorter::DocMapImpl;
use crate::core::index::sorting_codec_reader::wrap_with_doc_map;
use crate::core::index::standard_directory_reader::{
  StandardDirectoryReader, open_with_reader_function,
};
use crate::core::index::term::Term;
use crate::core::index::tiered_merge_policy::SegmentDocAndID;
use crate::core::index::two_phase_commit::TwoPhaseCommit;
use crate::core::index::{BytesRef, IndexFileNames};
use crate::core::index::{directory_reader, readers_and_updates};
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::search::field_exists_query::get_doc_values_doc_id_set_iterator;
use crate::core::search::query::Query;
use crate::core::search::sort::Sort;
use crate::core::store::IOContext;
use crate::core::store::lock_validating_directory_wrapper::LockValidatingDirectoryWrapper;
use crate::core::store::merge_info::MergeInfo;
use crate::core::store::tracking_directory_wrapper::TrackingDirectoryWrapper;
use crate::core::util::accountable::Accountable;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::bits::Bits;
use crate::core::util::constants::Constants;
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::info_stream::{InfoStream, InfoStreamMT};
use crate::core::util::io_consumer::IOConsumer;
use crate::core::util::io_function::IOFunction;
use crate::core::util::number::Number;
use crate::core::util::unicode_util::UnicodeUtil;
use crate::core::util::{
  BYTE_BLOCK_SIZE, CoreHelper, HasIdentity, IOUtils, LATEST, MIN_SUPPORTED_MAJOR, StringHelper,
  TryIntoInt,
};
#[cfg(test)]
use crate::test_framework::core::internal::index_writer_access::IndexWriterAccess;
use crossbeam::queue::SegQueue;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::{Display, Formatter, Write};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use std::time::{Duration, Instant};

/// Hard limit on the number of documents in an index. Adding more returns
/// an `IllegalArgument` error. The 128 slots of headroom match Lucene's
/// portable limit, which allows for variation in maximum array lengths.
pub const MAX_DOCS: i32 = i32::MAX - 128;
/// Maximum value for the token position in an indexed field.
pub const MAX_POSITION: i32 = i32::MAX - 128;
// Tests can lower the limit per thread to exercise overflow without building a huge index.
#[cfg(not(test))]
static ACTUAL_MAX_DOCS: AtomicI32 = AtomicI32::new(MAX_DOCS);
#[cfg(test)]
thread_local! {
  static ACTUAL_MAX_DOCS: Cell<i32> = const { Cell::new(MAX_DOCS) };
}

/// Maximum encoded term length in bytes. For text terms this is the UTF-8
/// length. An oversized term from the analyzer causes an `IllegalArgument`
/// error containing the field name, byte limit and a prefix of the term.
pub const MAX_TERM_LENGTH: i32 = BYTE_BLOCK_SIZE - 2;
const UNBOUNDED_MAX_MERGE_SEGMENTS: i32 = -1;
/// Name of the exclusive index write lock.
pub const WRITE_LOCK_NAME: &str = "write.lock";
/// Key for the source of a segment in [`SegmentInfo::get_diagnostics`].
pub const SOURCE: &str = "source";
/// Source of a segment which results from a merge of other segments.
pub const SOURCE_MERGE: &str = "merge";
/// Source of a segment produced by [`IndexWriter::add_indexes_from_codec_readers`].
pub const SOURCE_ADDINDEXES_READERS: &str = "addIndexes(CodecReader...)";
/// Source of a segment which results from a flush.
pub const SOURCE_FLUSH: &str = "flush";
/// Maximum length of a stored string, measured in UTF-16 code units.
pub const MAX_STORED_STRING_LENGTH: usize =
  ArrayUtil::MAX_ARRAY_LENGTH / UnicodeUtil::MAX_UTF8_BYTES_PER_CHAR as usize;
pub(crate) fn get_actual_max_docs() -> i32 {
  #[cfg(test)]
  {
    ACTUAL_MAX_DOCS.with(Cell::get)
  }
  #[cfg(not(test))]
  {
    ACTUAL_MAX_DOCS.load(Ordering::Relaxed)
  }
}
/// Sets the current test thread's document limit, up to and including [`MAX_DOCS`].
#[cfg(test)]
pub(crate) fn set_max_docs(max_docs: i32) -> Result<()> {
  if max_docs > MAX_DOCS {
    return Err(LuceneError::illegal_argument(format!(
      "maxDocs must be <= IndexWriter.MAX_DOCS={MAX_DOCS}; got: {max_docs}"
    )));
  }
  #[cfg(test)]
  {
    ACTUAL_MAX_DOCS.with(|actual_max_docs| actual_max_docs.set(max_docs));
  }
  #[cfg(not(test))]
  {
    ACTUAL_MAX_DOCS.store(max_docs, Ordering::Relaxed);
  }
  Ok(())
}
/// Records the source and standard segment diagnostics without additional entries.
pub(crate) fn set_diagnostics<D>(info: &mut SegmentInfo<D>, source: &str) {
  set_diagnostics_impl(info, source, [])
}
fn set_diagnostics_impl<D, const N: usize>(
  info: &mut SegmentInfo<D>,
  source: &str,
  details: [(String, String); N],
) {
  let mut diagnostics = HashMap::with_capacity(6 + N);
  diagnostics.insert("source".to_string(), source.to_string());
  diagnostics.insert("lucene.version".to_string(), LATEST.to_string());
  diagnostics.insert("os".to_string(), Constants::os_name());
  diagnostics.insert("os.arch".to_string(), Constants::os_arch());
  diagnostics.insert("os.version".to_string(), Constants::os_version());
  diagnostics.insert(
    "timestamp".to_string(),
    chrono::Utc::now().timestamp_millis().to_string(),
  );
  diagnostics.extend(details);
  info.set_diagnostics(diagnostics);
}
/// Returns `true` if `index_sort` is a prefix of `other_sort`.
pub(crate) fn is_congruent_sort(index_sort: &Sort, other_sort: &Sort) -> bool {
  let fields1 = index_sort.get_sort();
  let fields2 = other_sort.get_sort();

  if fields1.len() > fields2.len() {
    return false;
  }

  for (idx, v1) in fields1.iter().enumerate() {
    if fields2[idx] != *v1 {
      return false;
    }
  }
  true
}

// Read the current field metadata for this segment when constructing the
// global field map or validating a directory import.
pub(crate) fn read_field_infos<D>(si: &SegmentCommitInfo<D>) -> Result<FieldInfos>
where
  D: Directory,
{
  let codec = si.info.get_codec()?;
  let reader = codec.field_infos_format();

  if si.has_field_updates() {
    // Updated metadata lives outside the compound file and uses a base-36
    // generation suffix.
    let mut suffix_buffer = [0; 14];
    let segment_suffix = base36(si.get_field_infos_gen(), &mut suffix_buffer);
    reader.read(
      si.info.dir.as_ref(),
      &si.info,
      segment_suffix,
      &IOContext::read_once_io_context()?,
    )
  } else if si.info.get_use_compound_file() {
    // Read the original field metadata from the compound directory and close
    // that directory even if reading fails.
    let cfs = codec
      .compound_format()
      .get_compound_reader(si.info.dir.as_ref(), &si.info)?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      reader.read(&cfs, &si.info, "", &IOContext::read_once_io_context()?)
    }));
    let close_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cfs.close()));
    IOUtils::use_or_suppress_caught_result(result, close_result)
  } else {
    // Read the original, unsuffixed metadata directly from the segment directory.
    reader.read(
      si.info.dir.as_ref(),
      &si.info,
      "",
      &IOContext::read_once_io_context()?,
    )
  }
}
/// Packs the current [`SegmentInfo`] files using the codec's compound format.
/// Call this before adding the segment info file and keep separate update and
/// deletion files out of the input. On success replace the segment file set and
/// return the original names for the caller to delete. On a failed write, pass
/// only files created during this attempt to the cleanup callback.
pub(crate) fn create_compound_file<D, T, D2>(
  info_stream: &InfoStreamMT,
  directory: &mut TrackingDirectoryWrapper<D>,
  info: &mut SegmentInfo<D2>,
  context: &IOContext,
  mut delete_files: T,
) -> Result<HashSet<String>>
where
  D: Directory,
  T: IOConsumer<HashSet<String>>,
{
  // A clean tracker prevents failure cleanup from deleting unrelated files.
  if directory.has_created_files() {
    return Err(LuceneError::illegal_state(
      "pass a clean trackingdir for CFS creation",
    ));
  }

  {
    if info_stream.is_enabled("IW") {
      info_stream.message("IW", "create compound file")?;
    }
  }
  // Let the codec write the compound representation of the current segment files.
  let mut success = false;
  let write_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
    let codec = info.get_codec()?;
    codec.compound_format().write(directory, info, context)?;
    success = true;
    Ok(())
  }));
  let filename = directory.take_created_files();
  if !success {
    // Delete only the files tracked during this attempt to create the compound file.
    delete_files.accept(filename)?;
    return unwrap_caught_result!(write_result).and_then(|()| {
      Err(LuceneError::illegal_state(
        "compound file creation did not report success",
      ))
    });
  }
  unwrap_caught_result!(write_result)?;
  // Transfer the original file set to the caller and record the new output files.
  let previous = info.take_files()?;
  info.set_files(filename)?;
  Ok(previous)
}
struct Permits {
  avail: Mutex<usize>,
  available: Condvar,
}
impl Permits {
  const MAX: usize = i32::MAX as usize;

  fn new() -> Self {
    Self {
      avail: Mutex::new(Self::MAX),
      available: Condvar::new(),
    }
  }
  fn try_acquire(&self) -> bool {
    let mut avail = self.avail.lock();
    if *avail == 0 {
      false
    } else {
      *avail -= 1;
      true
    }
  }
  fn release(&self) {
    let mut avail = self.avail.lock();
    *avail += 1;
    if *avail == Self::MAX {
      self.available.notify_all();
    }
  }
  fn acquire_all(&self) {
    let mut avail = self.avail.lock();
    while *avail != Self::MAX {
      self.available.wait(&mut avail);
    }
    *avail = 0;
  }
  fn release_all(&self) {
    *self.avail.lock() = Self::MAX;
    self.available.notify_all();
  }
  fn available(&self) -> usize {
    *self.avail.lock()
  }
}
pub(crate) struct EventQueue {
  closed: AtomicBool,
  // Permits let threads add and process events concurrently. A processing thread
  // can take work submitted by other threads. Normal shutdown excludes concurrent
  // processors before draining the remaining events.
  permits: Permits,
  queue: SegQueue<Event>,
  guard: Mutex<()>,
}

impl EventQueue {
  pub(crate) fn new() -> Self {
    Self {
      closed: AtomicBool::new(false),
      permits: Permits::new(),
      queue: SegQueue::new(),
      guard: Mutex::new(()),
    }
  }
  fn acquire(&self) -> Result<()> {
    if !self.permits.try_acquire() {
      return Err(LuceneError::already_closed("queue is closed"));
    }
    if self.closed.load(Ordering::SeqCst) {
      self.permits.release();
      return Err(LuceneError::already_closed("queue is closed"));
    }
    Ok(())
  }
  pub(crate) fn add(&self, event: Event) -> Result<()> {
    self.acquire()?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      self.queue.push(event);
    }));
    self.permits.release();
    unwrap_caught_result!(result);
    Ok(())
  }
  pub(crate) fn process_events<D>(&self, writer: &IndexWriter<D>) -> Result<()>
  where
    D: Directory + 'static,
  {
    self.acquire()?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      self.process_events_internal(writer)
    }));
    self.permits.release();
    unwrap_caught_result!(result)
  }
  fn process_events_internal<D>(&self, writer: &IndexWriter<D>) -> Result<()>
  where
    D: Directory + 'static,
  {
    debug_assert!(
      (Permits::MAX - self.permits.available()) > 0,
      "must acquire a permit before processing events"
    );

    while let Some(event) = self.queue.pop() {
      event.process(writer)?
    }
    Ok(())
  }
  pub(crate) fn close<D>(&self, writer: &IndexWriter<D>) -> Result<()>
  where
    D: Directory + 'static,
  {
    let _guard = self.guard.lock();
    debug_assert!(
      !self.closed.load(Ordering::SeqCst),
      "we should never close this twice"
    );

    self.closed.store(true, Ordering::SeqCst);

    // A thread that acquired a permit before closure may still be processing events.
    if writer.get_tragic_exception().get().is_some() {
      while self.queue.pop().is_some() {
        // Discard queued work while handling a fatal writer failure.
      }
      return Ok(());
    }
    // Wait for outstanding permits and drain the queue exclusively.
    self.permits.acquire_all();

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      self.process_events_internal(writer)
    }));
    self.permits.release_all();
    drop(_guard);
    unwrap_caught_result!(result)
  }
}

/// Work queued by the [`DocumentsWriter`] for the index writer. Several threads
/// can consume events, so completion order is unspecified. Keep operations that
/// require ordering together inside [`Self::process`].
pub(crate) enum Event {
  DeleteUnusedFiles(HashSet<String>),
  /// Carries the remaining file names to clean up after a failed segment flush.
  FlushFailed(HashSet<String>),
  DeletesApplied,
  TicketBacklog,
  ApplyUpdatesPacket(Arc<FrozenBufferedUpdates>),
  #[cfg(test)]
  IncrementCounter(Arc<AtomicI32>),
}

impl Event {
  /// Consumes this event and applies its work to `writer`.
  fn process<D>(self, writer: &IndexWriter<D>) -> Result<()>
  where
    D: Directory + 'static,
  {
    match self {
      Self::DeleteUnusedFiles(files) => writer.delete_new_files(files.iter(), None),
      Self::FlushFailed(files) => writer.flush_failed(files),
      Self::DeletesApplied => {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
          writer.publish_flushed_segments(true)
        }));
        writer.flush_count.fetch_add(1, Ordering::SeqCst);
        unwrap_caught_result!(result)
      },
      Self::TicketBacklog => writer.publish_flushed_segments(true),
      Self::ApplyUpdatesPacket(packet) => {
        // Avoid waiting if a refresh or flush already holds the packet lock.
        // A later operation that requires all updates waits for pending packets.
        let mut result =
          std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| writer.try_apply(&packet)));
        if !matches!(&result, Ok(Ok(_))) {
          let tragic_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            writer.on_tragic_event(&result, "applyUpdatesPacket")
          }));
          result.add_suppressed(
            tragic_result,
            "panic while handling tragic apply updates packet event",
          );
        }
        unwrap_caught_result!(result)?;
        writer.flush_deletes_count.fetch_add(1, Ordering::SeqCst);
        Ok(())
      },
      #[cfg(test)]
      Self::IncrementCounter(executed) => {
        executed.fetch_add(1, Ordering::SeqCst);
        Ok(())
      },
    }
  }
}
struct IndexWriterMergeSource<D>
where
  D: Directory,
{
  writer: Arc<IndexWriter<D>>,
}

impl<D> Clone for IndexWriterMergeSource<D>
where
  D: Directory,
{
  fn clone(&self) -> Self {
    Self {
      writer: self.writer.clone(),
    }
  }
}

impl<D> IndexWriterMergeSource<D>
where
  D: Directory,
{
  fn new(writer: Arc<IndexWriter<D>>) -> Self {
    Self { writer }
  }

  fn writer(&self) -> &IndexWriter<D> {
    self.writer.as_ref()
  }
}

impl<D> MergeSource<D> for IndexWriterMergeSource<D>
where
  D: Directory,
{
  type Reader = DefaultLeafReader<D>;

  fn get_next_merge(&self) -> Result<Option<OneMergeSR<D>>> {
    self.writer().get_next_merge()
  }

  fn on_merge_finished(&self, merge: &MergeStat, inner: Option<&mut Inner<D>>) {
    self.writer().merge_finish(merge, inner)
  }

  fn has_pending_merges(&self, inner: Option<&mut Inner<D>>) -> Result<bool> {
    if let Some(t) = self.writer().tragedy.get() {
      let mut error =
        LuceneError::illegal_state("this writer hit an unrecoverable error; cannot merge");
      error.add_suppressed(t.clone());
      return Err(error);
    }
    match inner {
      Some(inner) => Ok(!inner.pending_merges.is_empty()),
      None => self.writer().has_pending_merges(),
    }
  }

  fn merge(&self, mut merge: OneMergeSR<D>) -> Result<()>
  where
    D: 'static,
  {
    self.writer().merge(&mut merge)
  }
}
struct AddIndexesMergeSource<D, CR>
where
  D: Directory,
  CR: CodecReader,
{
  writer: Arc<IndexWriter<D>>,
  pending_merges: Mutex<VecDeque<OneMerge<D, CR>>>,
  processed_merges: Mutex<Vec<OneMerge<D, CR>>>,
}

/// Type-erased access to aborting merges pending from index additions.
///
/// [`IndexWriter`] is parameterized only by the directory type, while each
/// [`AddIndexesMergeSource`] also carries the `CodecReader` type selected by an individual
/// `add_indexes_from_codec_readers` call. Different calls on the same writer may therefore create
/// sources with different concrete reader types, which cannot be stored together without erasing
/// that type parameter. This trait exposes only the operation needed by writer-wide cleanup so
/// `abort_merges` can abort every live source. Normal merge scheduling and execution continue to
/// use the concrete `AddIndexesMergeSource<D, CR>` type and retain static dispatch.
trait AddIndexesMergeAbort<D>: Send + Sync
where
  D: Directory,
{
  fn abort_pending_merges(&self, inner: &mut Inner<D>) -> Result<()>;
}

impl<D, CR> AddIndexesMergeSource<D, CR>
where
  D: Directory,
  CR: CodecReader,
{
  fn new(writer: Arc<IndexWriter<D>>) -> Self {
    Self {
      writer,
      pending_merges: Mutex::new(VecDeque::new()),
      processed_merges: Mutex::new(Vec::new()),
    }
  }

  fn writer(&self) -> &IndexWriter<D> {
    self.writer.as_ref()
  }

  fn register_merge(&self, merge: OneMerge<D, CR>, _inner: &mut MutexGuard<'_, Inner<D>>) {
    self.pending_merges.lock().push_back(merge);
  }

  fn has_pending_merges_locked(&self, inner: &Inner<D>) -> bool {
    inner.merges.are_enabled() && !self.pending_merges.lock().is_empty()
  }

  fn on_merge_finished_locked(&self, merge: &MergeStat, inner: &mut Inner<D>) {
    inner.running_merges.remove(merge);
  }
  fn take_processed_merges(&self) -> Vec<OneMerge<D, CR>> {
    let mut processed_merges = self.processed_merges.lock();
    std::mem::take(&mut *processed_merges)
  }

  fn abort_pending_merges(&self, inner: &mut Inner<D>) -> Result<()> {
    let mut pending_merges = {
      let mut pending_merges = self.pending_merges.lock();
      std::mem::take(&mut *pending_merges)
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      IOUtils::close_with(pending_merges.make_contiguous().iter_mut(), |merge| {
        if self.writer().info_stream.is_enabled("IW") {
          self
            .writer()
            .info_stream
            .message("IW", "now abort pending addIndexes merge")?;
        }
        merge.set_aborted()?;
        merge.close(inner, false, false, |_, _| Ok(()))?;
        self.on_merge_finished_locked(&merge.stat, inner);
        Ok(())
      })
    }));
    if matches!(&result, Ok(Ok(()))) {
      self.processed_merges.lock().extend(pending_merges);
    } else {
      // Move aborted entries to the processed queue only after every abort
      // succeeds. Restore the pending queue on failure.
      *self.pending_merges.lock() = pending_merges;
    }
    unwrap_caught_result!(result)
  }
}

impl<D, CR> AddIndexesMergeAbort<D> for AddIndexesMergeSource<D, CR>
where
  D: Directory,
  CR: CodecReader,
  OneMerge<D, CR>: Send + 'static,
{
  fn abort_pending_merges(&self, inner: &mut Inner<D>) -> Result<()> {
    AddIndexesMergeSource::abort_pending_merges(self, inner)
  }
}

impl<D, CR> MergeSource<D> for Arc<AddIndexesMergeSource<D, CR>>
where
  D: Directory + 'static,
  CR: CodecReader + Clone + 'static,
  OneMerge<D, CR>: Send + 'static,
{
  type Reader = CR;

  fn get_next_merge(&self) -> Result<Option<OneMerge<D, CR>>> {
    let mut inner = self.writer().inner.lock();
    if !self.has_pending_merges_locked(&inner) {
      return Ok(None);
    }
    let merge = self
      .pending_merges
      .lock()
      .pop_front()
      .ok_or_else(|| LuceneError::illegal_state("should have pending merges"))?;
    inner.running_merges.insert(merge.stat.clone());
    Ok(Some(merge))
  }

  fn on_merge_finished(&self, merge: &MergeStat, inner: Option<&mut Inner<D>>) {
    match inner {
      Some(inner) => self.on_merge_finished_locked(merge, inner),
      None => {
        let mut inner = self.writer().inner.lock();
        self.on_merge_finished_locked(merge, &mut inner);
      },
    }
  }

  fn has_pending_merges(&self, inner: Option<&mut Inner<D>>) -> Result<bool> {
    match inner {
      Some(inner) => Ok(self.has_pending_merges_locked(inner)),
      None => {
        let inner = self.writer().inner.lock();
        Ok(self.has_pending_merges_locked(&inner))
      },
    }
  }

  fn merge(&self, mut merge: OneMerge<D, CR>) -> Result<()>
  where
    D: 'static,
  {
    let mut success = false;
    let merge_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      self.writer().add_indexes_reader_merge(&mut merge)
    }));
    let result = match merge_result {
      Ok(Ok(())) => {
        success = true;
        Ok(Ok(()))
      },
      merge_result => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        self
          .writer()
          .handle_merge_exception(merge_result, &merge, None)
      })),
    };
    {
      let mut inner = self.writer().inner.lock();
      let mut processed_merges = self.processed_merges.lock();
      processed_merges.push(merge);
      let merge = processed_merges
        .last_mut()
        .ok_or_else(|| LuceneError::illegal_state("processed merge was not retained"))?;
      merge.close(&mut inner, success, false, |_, _| Ok(()))?;
      self.on_merge_finished_locked(&merge.stat, &mut inner);
    }
    unwrap_caught_result!(result)
  }
}
/// Applies an [`IndexWriter`] document modification through static dispatch.
pub(crate) trait DocModifier {
  fn run<D>(
    &self,
    doc_id: i32,
    info_id: &str,
    readers_and_updates: &ReadersAndUpdates<D>,
    writer: &IndexWriter<D>,
    inner: &mut Inner<D>,
  ) -> Result<()>
  where
    D: Directory;
}
#[derive(Default)]
struct DocModifierImpl1;
impl DocModifier for DocModifierImpl1 {
  fn run<D>(
    &self,
    left_doc_id: i32,
    info_id: &str,
    readers_and_updates: &ReadersAndUpdates<D>,
    writer: &IndexWriter<D>,
    inner: &mut Inner<D>,
  ) -> Result<()>
  where
    D: Directory,
  {
    let info = inner
      .segment_infos
      .index_of(info_id)
      .ok_or_else(|| LuceneError::illegal_argument(format!("invalid info id: {info_id}")))?;
    if readers_and_updates.delete(left_doc_id, info, None)? {
      if writer.is_fully_deleted(readers_and_updates, info, inner)? {
        writer.drop_deleted_segment(readers_and_updates.get_info_id(), inner)?;
        writer.checkpoint(inner)?;
      }
      // Increment `change_count` so a commit records this change even if it is the only one.
      changed(&mut inner.change_count, &mut inner.segment_infos);
    }

    Ok(())
  }
}

/// Groups numeric and binary changes by field and applies them to a single
/// leaf-local document ID, including resets for absent values.
struct DocModifierImpl2 {
  dv_updates: Vec<DocValuesUpdate>,
}

impl DocModifier for DocModifierImpl2 {
  fn run<D>(
    &self,
    leaf_doc_id: i32,
    info_id: &str,
    readers_and_updates: &ReadersAndUpdates<D>,
    writer: &IndexWriter<D>,
    inner: &mut Inner<D>,
  ) -> Result<()>
  where
    D: Directory,
  {
    let next_gen = writer.buffered_updates_stream.get_next_gen();

    let max_doc = {
      let info = inner
        .segment_infos
        .index_of(info_id)
        .ok_or_else(|| LuceneError::illegal_argument(format!("invalid info id: {info_id}")))?;
      info.info.max_doc()?
    };

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      let mut field_updates_map: HashMap<
        &str,
        DocValuesFieldUpdates<DocValuesFieldUpdatesBaseEnum>,
      > = HashMap::with_capacity(self.dv_updates.len());

      for update in &self.dv_updates {
        match update.doc_values_type {
          DocValuesType::Numeric | DocValuesType::Binary => {},
          _ => {
            return Err(LuceneError::unsupported_operation(format!(
              "typ: {} is not supported",
              update.doc_values_type
            )));
          },
        }
        let doc_values_field_updates =
          if let Some(updates) = field_updates_map.get_mut(update.field.as_str()) {
            updates
          } else {
            match field_updates_map.entry(update.field.as_str()) {
              std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
              std::collections::hash_map::Entry::Vacant(entry) => {
                let sub: DocValuesFieldUpdatesBaseEnum = match update.doc_values_type {
                  DocValuesType::Numeric => NumericDocValuesFieldUpdates::new()?.into(),
                  DocValuesType::Binary => BinaryDocValuesFieldUpdates::new()?.into(),
                  _ => {
                    return Err(LuceneError::unsupported_operation(format!(
                      "typ: {} is not supported",
                      update.doc_values_type
                    )));
                  },
                };
                entry.insert(DocValuesFieldUpdates::new(
                  max_doc,
                  next_gen,
                  update.field.clone(),
                  sub.sub_type(),
                  sub,
                )?)
              },
            }
          };

        if update.has_value() {
          match &update.sub_update {
            DocValuesUpdateEnum::Numeric(n) => {
              doc_values_field_updates.add_value(leaf_doc_id, n.get_value()?)?;
            },
            DocValuesUpdateEnum::Binary(b) => {
              doc_values_field_updates.add_byte_ref(leaf_doc_id, b.get_value()?)?;
            },
          }
        } else {
          doc_values_field_updates.reset(leaf_doc_id)?;
        }
      }

      for mut updates in field_updates_map.into_values() {
        updates.finish()?;
        readers_and_updates.add_dv_update(updates)?;
      }
      Ok(())
    }));

    writer.buffered_updates_stream.finished_segment(next_gen)?;

    unwrap_caught_result!(result)?;
    // Increment `change_count` so a commit records this change even if it is the only one.
    changed(&mut inner.change_count, &mut inner.segment_infos);

    Ok(())
  }
}

pub(crate) enum PointInTimeMergeFinished<D>
where
  D: Directory,
{
  NoOp,
  GetReader(Arc<PointInTimeGetReaderMergeFinished<D>>),
}

pub(crate) struct PointInTimeGetReaderMergeFinished<D>
where
  D: Directory,
{
  reader_factory: IOFunctionImpl<D>,
  merged_readers: Arc<Mutex<HashMap<Arc<str>, DefaultLeafReader<D>>>>,
  stop_collecting_merged_readers: Arc<AtomicBool>,
}

impl<D> Clone for PointInTimeMergeFinished<D>
where
  D: Directory,
{
  fn clone(&self) -> Self {
    match self {
      Self::NoOp => Self::NoOp,
      Self::GetReader(merge_finished) => Self::GetReader(merge_finished.clone()),
    }
  }
}

impl<D> Clone for PointInTimeGetReaderMergeFinished<D>
where
  D: Directory,
{
  fn clone(&self) -> Self {
    Self {
      reader_factory: self.reader_factory.clone(),
      merged_readers: self.merged_readers.clone(),
      stop_collecting_merged_readers: self.stop_collecting_merged_readers.clone(),
    }
  }
}

impl<D> PointInTimeGetReaderMergeFinished<D>
where
  D: Directory,
{
  pub(crate) fn new(
    reader_factory: IOFunctionImpl<D>,
    merged_readers: Arc<Mutex<HashMap<Arc<str>, DefaultLeafReader<D>>>>,
    stop_collecting_merged_readers: Arc<AtomicBool>,
  ) -> Self {
    Self {
      reader_factory,
      merged_readers,
      stop_collecting_merged_readers,
    }
  }

  fn accept(&self, inner: &mut Inner<D>, sci: &SegmentCommitInfo<D>) -> Result<()> {
    debug_assert!(
      !self.stop_collecting_merged_readers.load(Ordering::SeqCst),
      "illegal state  merge reader must be not pulled since we already stopped waiting for merges"
    );
    let apply = (&self.reader_factory).apply(sci, inner)?;
    self
      .merged_readers
      .lock()
      .insert(sci.info.name.clone(), apply);
    // Increment the opened segment reader's file references so another merge
    // cannot remove the segment before it reaches `StandardDirectoryReader`.
    inner.deleter.inc_ref_files(sci.files_for_read()?.iter())?;
    Ok(())
  }
}

impl<D> PointInTimeMergeFinished<D>
where
  D: Directory,
{
  fn accept(&self, inner: &mut Inner<D>, info: &SegmentCommitInfo<D>) -> Result<()> {
    match self {
      Self::NoOp => Ok(()),
      Self::GetReader(merge_finished) => merge_finished.accept(inner, info),
    }
  }
}

pub struct PointInTimeOneMerge<D, CR>
where
  D: Directory,
  CR: CodecReader,
{
  wrapped: OneMergeHook<D, CR>,
  merging_segment_infos: Arc<Mutex<SegmentInfos<D>>>,
  stop_collecting_merge_results: Arc<AtomicBool>,
  trigger: MergeTrigger,
  merge_finished: PointInTimeMergeFinished<D>,
  orig_info: Mutex<Option<SegmentCommitInfo<D>>>,
  only_once: AtomicBool,
}
impl<D, CR> Clone for PointInTimeOneMerge<D, CR>
where
  D: Directory,
  CR: CodecReader,
{
  fn clone(&self) -> Self {
    Self {
      wrapped: OneMergeHook::Default,
      merging_segment_infos: self.merging_segment_infos.clone(),
      stop_collecting_merge_results: self.stop_collecting_merge_results.clone(),
      trigger: self.trigger,
      merge_finished: self.merge_finished.clone(),
      orig_info: Mutex::new(None),
      only_once: AtomicBool::new(false),
    }
  }
}
impl<D> OneMergeUnaryOperatorBase<D> for PointInTimeOneMerge<D, DefaultLeafReader<D>>
where
  D: Directory,
{
  fn apply(&self, mut merge: OneMergeSR<D>) -> Result<OneMergeSR<D>> {
    let mut new_hook = self.clone();
    let to_wrap = merge.replace_hook(OneMergeHook::Default);
    new_hook.set_wrap(to_wrap);
    merge.replace_hook(OneMergeHook::PointInTime(Box::new(new_hook)));
    Ok(merge)
  }
}

impl<D, CR> PointInTimeOneMerge<D, CR>
where
  D: Directory,
  CR: CodecReader,
{
  pub(crate) fn new(
    merging_segment_infos: Arc<Mutex<SegmentInfos<D>>>,
    stop_collecting_merge_results: Arc<AtomicBool>,
    trigger: MergeTrigger,
    merge_finished: PointInTimeMergeFinished<D>,
  ) -> Self {
    Self {
      wrapped: OneMergeHook::default(),
      merging_segment_infos,
      stop_collecting_merge_results,
      trigger,
      merge_finished,
      orig_info: Mutex::new(None),
      only_once: AtomicBool::new(false),
    }
  }

  pub(crate) fn set_wrap(&mut self, to_wrap: OneMergeHook<D, CR>) {
    self.wrapped = to_wrap;
  }
}

impl<D, CR> OneMergeBase<D, CR> for PointInTimeOneMerge<D, CR>
where
  D: Directory,
  CR: CodecReader,
{
  fn merge_finished(
    &self,
    inner: &mut Inner<D>,
    stat: &MergeStat,
    success: bool,
    segment_dropped: bool,
  ) -> Result<()> {
    // Only accept successful outputs still retained by the writer, and only
    // while this snapshot is collecting merge results.
    if !segment_dropped && success && !self.stop_collecting_merge_results.load(Ordering::SeqCst) {
      // The merge completion callback must have recorded the original segment info by now.
      let orig_info = self
        .orig_info
        .lock()
        .clone()
        .ok_or_else(|| LuceneError::illegal_state("point-in-time merge origInfo is none"))?;

      // Pin the new files for a commit. A reader refresh manages its own file references.
      if self.trigger == MergeTrigger::Commit {
        inner
          .deleter
          .inc_ref_files(orig_info.files_for_read()?.iter())?;
      }

      let merged_segment_ids = (stat.segments.len() > 4).then(|| {
        stat
          .segments
          .iter()
          .map(AsRef::as_ref)
          .collect::<HashSet<&str>>()
      });
      let mut to_commit_merged_away_segments = Vec::with_capacity(stat.segments.len());
      {
        let mut merging_segment_infos = self.merging_segment_infos.lock();
        for sci in merging_segment_infos.iter() {
          let info_id = sci.info.get_id_key();
          let is_source = match &merged_segment_ids {
            Some(ids) => ids.contains(info_id),
            None => stat.segments.iter().any(|id| id.as_ref() == info_id),
          };
          if is_source {
            to_commit_merged_away_segments.push(SegmentDocAndID::new(
              sci.info.id_key.clone(),
              sci.info.max_doc()?,
            ));
            // Release the commit's references to the inputs replaced by this merge.
            if self.trigger == MergeTrigger::Commit {
              let files = sci.files_for_read()?;
              inner.deleter.dec_ref(files.iter())?;
            }
          }
        }

        if to_commit_merged_away_segments.is_empty() {
          return Err(LuceneError::illegal_state(
            "segments must include at least one segment",
          ));
        }
        let mut source_ids = Vec::with_capacity(to_commit_merged_away_segments.len());
        let mut total_max_doc = 0i32;
        for segment in to_commit_merged_away_segments {
          source_ids.push(segment.seg_id);
          total_max_doc += segment.max_doc;
        }
        let _ = total_max_doc;
        let segment_counter = i64::from_str_radix(orig_info.info.name.trim_start_matches('_'), 36)?;
        merging_segment_infos.counter =
          std::cmp::max(merging_segment_infos.counter, segment_counter + 1);
        merging_segment_infos.apply_merge_changes(&source_ids, &mut Some(orig_info), false)?;
      }
    }

    self
      .wrapped
      .merge_finished(inner, stat, success, segment_dropped)?;
    OneMergeDefaults::merge_finished(inner, stat, success, segment_dropped)
  }

  fn wrap_for_merge(&self, reader: CR) -> Result<CR> {
    // Preserve the wrapped merge's reader customization.
    self.wrapped.wrap_for_merge(reader)
  }

  fn reorder<CR1, D1>(&self, reader: &CR1, dir: D1) -> Result<Option<DummyDocMap>>
  where
    CR1: CodecReader,
    D1: Directory,
  {
    // Delegate document reordering to the wrapped merge as well.
    self.wrapped.reorder(reader, dir)
  }

  fn set_merge_info(
    &self,
    stat: &MergeStat,
    merge_info: &mut Option<SegmentCommitInfo<D>>,
    info: SegmentCommitInfo<D>,
  ) {
    self.wrapped.set_merge_info(stat, merge_info, info);
  }

  fn on_merge_complete(
    &self,
    inner: &mut Inner<D>,
    stat: &MergeStat,
    merge_info: &Option<SegmentCommitInfo<D>>,
    is_aborted: bool,
  ) -> Result<()> {
    let info = merge_info
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("point-in-time merge info is none"))?;
    if !self.stop_collecting_merge_results.load(Ordering::SeqCst)
      && !is_aborted
      && info.info.max_doc()? > 0
    {
      self.merge_finished.accept(inner, info)?;
      // Capture the original output metadata before the wrapped merge can change it.
      *self.orig_info.lock() = Some(info.clone());
    }
    self
      .wrapped
      .on_merge_complete(inner, stat, merge_info, is_aborted)?;
    OneMergeDefaults::on_merge_complete(inner, stat, merge_info, is_aborted)
  }

  fn init_merge_readers<F>(
    &self,
    merge_readers: &mut Vec<MergeReader<CR>>,
    stat: &MergeStat,
    reader_factory: F,
  ) -> Result<()>
  where
    F: FnMut(&Arc<str>) -> Result<MergeReader<CR>>,
  {
    // Open the readers just once to preserve the point in time chosen for this merge.
    if self
      .only_once
      .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
      .is_ok()
    {
      OneMergeDefaults::init_merge_readers(merge_readers, stat, reader_factory)
    } else {
      Ok(())
    }
  }
}

enum RegisterMergeResult<D>
where
  D: Directory,
{
  Registered(MergeStat),
  Rejected(Box<OneMergeSR<D>>),
}

#[derive(Default)]
struct UpdatePendingMergesResult<D>
where
  D: Directory,
{
  /// Handles for merges that were successfully registered and moved to `pending_merges`.
  registered_merges: Vec<MergeStat>,
  /// Merges returned by the merge policy that could not be registered.
  rejected_merges: Vec<OneMergeSR<D>>,
}

impl<D> UpdatePendingMergesResult<D>
where
  D: Directory,
{
  fn for_each_merge_mut<F>(&mut self, inner: &mut Inner<D>, mut consumer: F) -> Result<()>
  where
    F: FnMut(&mut OneMergeSR<D>, &SegmentInfos<D>, &mut IndexFileDeleter<D>) -> Result<()>,
  {
    let pending_merges = &mut inner.pending_merges;
    let segment_infos = &inner.segment_infos;
    let deleter = &mut inner.deleter;

    for merge_stat in &self.registered_merges {
      let merge = pending_merges
        .iter_mut()
        .find(|merge| merge.stat.id.eq(&merge_stat.id))
        .ok_or_else(|| LuceneError::illegal_state("point-in-time merge is not pending"))?;
      consumer(merge, segment_infos, deleter)?;
    }

    for merge in &mut self.rejected_merges {
      consumer(merge, segment_infos, deleter)?;
    }

    Ok(())
  }

  fn for_each_merge_mut_removing_pending<F>(
    &mut self,
    inner: &mut Inner<D>,
    mut consumer: F,
  ) -> Result<()>
  where
    F: FnMut(&mut OneMergeSR<D>, &mut Inner<D>) -> Result<()>,
  {
    let registered_merge_count = self.registered_merges.len();
    let merge_count = registered_merge_count + self.rejected_merges.len();
    IOUtils::close_with(0..merge_count, |index| {
      if index < registered_merge_count {
        let merge_stat = &self.registered_merges[index];
        let position = inner
          .pending_merges
          .iter()
          .position(|merge| merge.stat.id.eq(&merge_stat.id))
          .ok_or_else(|| LuceneError::illegal_state("point-in-time merge is not pending"))?;
        let mut merge = inner
          .pending_merges
          .remove(position)
          .ok_or_else(|| LuceneError::illegal_state("point-in-time merge is not pending"))?;
        consumer(&mut merge, inner)
      } else {
        consumer(
          &mut self.rejected_merges[index - registered_merge_count],
          inner,
        )
      }
    })
  }

  fn await_merges(&self, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    for merge_stat in &self.registered_merges {
      if !merge_stat.await_until(deadline) {
        return false;
      }
    }

    for merge in &self.rejected_merges {
      if !merge.stat.await_until(deadline) {
        return false;
      }
    }

    true
  }

  fn merge_states(&self) -> Vec<MergeStat> {
    let mut merge_states =
      Vec::with_capacity(self.registered_merges.len() + self.rejected_merges.len());
    merge_states.extend(self.registered_merges.iter().cloned());
    for merge in &self.rejected_merges {
      merge_states.push(merge.stat.clone());
    }
    merge_states
  }
}

#[cfg(test)]
pub(crate) mod tests {
  use super::*;
  use std::sync::LazyLock;

  pub(crate) struct IndexWriterAccessImpl;

  pub(crate) static INDEX_WRITER_ACCESS: LazyLock<IndexWriterAccessImpl> =
    LazyLock::new(|| IndexWriterAccessImpl);

  impl IndexWriterAccess for IndexWriterAccessImpl {
    fn seg_string<D>(&self, iw: &IndexWriter<D>) -> Result<String>
    where
      D: Directory,
    {
      iw.seg_string(None)
    }

    fn get_segment_count<D>(&self, iw: &IndexWriter<D>) -> usize
    where
      D: Directory,
    {
      iw.get_segment_count()
    }

    fn is_closed<D>(&self, iw: &IndexWriter<D>) -> bool
    where
      D: Directory,
    {
      iw.closed.load(Ordering::SeqCst)
    }

    fn get_reader<D>(
      &self,
      iw: &Arc<IndexWriter<D>>,
      apply_deletions: bool,
      write_all_deletes: bool,
    ) -> Result<StandardDirectoryReader<D>>
    where
      D: Directory + 'static,
    {
      iw.get_reader(apply_deletions, write_all_deletes)
    }

    fn get_doc_writer_thread_pool_size<D>(&self, iw: &IndexWriter<D>) -> usize
    where
      D: Directory,
    {
      iw.doc_writer.flush_control.per_thread_pool.size()
    }

    fn is_deleter_closed<D>(&self, iw: &IndexWriter<D>) -> Result<bool>
    where
      D: Directory,
    {
      iw.is_deleter_closed()
    }

    fn newest_segment<D>(&self, iw: &IndexWriter<D>) -> Option<SegmentCommitInfo<D>>
    where
      D: Directory,
    {
      iw.newest_segment()
    }
  }
}
