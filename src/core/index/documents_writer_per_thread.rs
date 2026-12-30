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
use crate::core::codecs::Codec;
use crate::core::codecs::live_docs_format::LiveDocsFormat;
use crate::core::codecs::segment_info_format::SegmentInfoFormat;
use crate::core::document::fields::Fields;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::index::buffered_updates::BufferedUpdates;
use crate::core::index::documents_writer::FlushNotifications;
use crate::core::index::documents_writer_delete_queue::{
  DeleteSlice, DocumentsWriterDeleteQueue, Node,
};
use crate::core::index::field_infos::Builder;
use crate::core::index::field_infos::FieldInfos;
use crate::core::index::frozen_buffered_updates::FrozenBufferedUpdates;
use crate::core::search::similarities_impl::similarities::Similarity;

use crate::core::index::index_writer::{
  IndexWriter, IndexWriterDir, IndexingDocument, IntoFallibleIterator, SOURCE_FLUSH,
  create_compound_file, get_actual_max_docs, set_diagnostics,
};
use crate::core::index::indexing_chain::{IndexingChain, ReservedField};
use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::index::lockable_concurrent_approximate_priority_queue::Lock;
use crate::core::index::pending_soft_deletes::count_soft_deletes;
use crate::core::index::segment_commit_info::SegmentCommitInfo;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::segment_write_state::SegmentWriteState;
use crate::core::index::sorter::{DocMap, DocMapImpl};
use crate::core::store::IOContext;
use crate::core::store::directory::Directory;
use crate::core::store::flush_info::FlushInfo;
use crate::core::store::tracking_directory_wrapper::TrackingDirectoryWrapper;
use crate::core::util::accountable::Accountable;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{CaughtResult, CaughtResultExt, LuceneError, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::info_stream::{InfoStream, InfoStreamMT};
use crate::core::util::io_consumer::IOConsumer;
use crate::core::util::io_utils::IOUtils;
use crate::core::util::ram_usage_estimator::size_of_vec;
use crate::core::util::{LATEST, LUCENE_10_0_0, StringHelper, TryIntoInt};
#[cfg(test)]
use crate::test_framework::core::util::failure_context::{
  ExecutionMethod, ExecutionOwner, ExecutionScope,
};
use parking_lot::{Condvar, Mutex};
use std::collections::{HashMap, HashSet};
use std::fmt::{Display, Formatter};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use std::sync::{Arc, OnceLock};
use std::{fmt, thread};

const INFO_VERBOSE: bool = false;

pub struct DocumentsWriterPerThread<D>
where
  D: Directory,
{
  pub(crate) directory: Arc<TrackingDirectoryWrapper<Arc<IndexWriterDir<D>>>>,
  indexing_chain: IndexingChain<Arc<TrackingDirectoryWrapper<Arc<IndexWriterDir<D>>>>>,
  // Updates for the in-memory segment that this writer will flush next.
  pending_updates: BufferedUpdates,
  // Metadata for the segment currently being built.
  pub(crate) segment_info: SegmentInfo<D>,
  field_infos: Builder,
  info_stream: InfoStreamMT,
  delete_slice: Option<DeleteSlice>,
  pending_num_docs: Arc<AtomicI64>,
  enable_test_points: bool,
  delete_doc_ids: Vec<i32>,
  num_deleted_doc_ids: usize,
  index_major_version_created: i32,
  files_to_delete: HashSet<String>,
  aborting_exception: OnceLock<CaughtResult>,
  pub(crate) state: Arc<State>,
  parent_field: Option<Box<Fields>>,
}

pub(crate) struct State {
  cvar: Condvar,
  lock_state: Mutex<Option<(thread::ThreadId, i32)>>,
  pub(crate) flush_pending: OnceLock<bool>,
  pub(crate) last_committed_bytes_used: AtomicI64,
  pub(crate) num_docs_in_ram: AtomicI32,
  pub(crate) id: Arc<str>,
  pub(crate) delete_queue: Arc<DocumentsWriterDeleteQueue>,
  has_flushed: OnceLock<bool>,
  // Set when indexing has been aborted for this writer.
  pub(crate) aborted: AtomicBool,
}
impl State {
  pub(crate) fn is_flush_pending(&self) -> bool {
    self.flush_pending.get().copied().unwrap_or(false)
  }
  pub(crate) fn set_flush_pending(&self) -> Result<()> {
    if self.flush_pending.set(true).is_err() {
      return Err(LuceneError::illegal_state("flush_pending has been set"));
    }
    Ok(())
  }
  /// Loads the last byte count reported to flush control without taking the writer lock.
  pub(crate) fn get_last_committed_bytes_used(&self) -> i64 {
    self.last_committed_bytes_used.load(Ordering::SeqCst)
  }
  pub(crate) fn has_flushed(&self) -> bool {
    self.has_flushed.get().copied().unwrap_or(false)
  }
  pub(crate) fn get_num_docs_in_ram(&self) -> i32 {
    self.num_docs_in_ram.load(SeqCst)
  }
  pub(crate) fn is_aborted(&self) -> bool {
    self.aborted.load(Ordering::SeqCst)
  }
  pub(crate) fn is_queue_advanced(&self) -> bool {
    self.delete_queue.is_advanced()
  }

  /// Returns true if the DWPT's lock is held by the current thread.
  pub(crate) fn is_held_by_current_thread(&self) -> bool {
    self
      .lock_state
      .lock()
      .as_ref()
      .is_some_and(|(owner, _)| *owner == thread::current().id())
  }
}

impl Lock for State {
  fn lock(&self) {
    let current = thread::current().id();
    let mut guard = self.lock_state.lock();
    while guard.as_ref().is_some_and(|(owner, _)| *owner != current) {
      self.cvar.wait(&mut guard);
    }
    match guard.as_mut() {
      Some((_, hold_count)) => {
        // Reject a reentrant acquisition before the signed hold count can overflow.
        assert!(*hold_count < i32::MAX, "Maximum lock count exceeded");
        *hold_count += 1;
      },
      None => *guard = Some((current, 1)),
    }
  }

  fn try_lock(&self) -> bool {
    let current = thread::current().id();
    let mut guard = self.lock_state.lock();
    match guard.as_mut() {
      Some((owner, hold_count)) if *owner == current => {
        // Reject a reentrant acquisition before the signed hold count can overflow.
        assert!(*hold_count < i32::MAX, "Maximum lock count exceeded");
        *hold_count += 1;
        true
      },
      Some(_) => false,
      None => {
        *guard = Some((current, 1));
        true
      },
    }
  }

  fn unlock(&self) -> Result<()> {
    let mut guard = self.lock_state.lock();
    let current = thread::current().id();
    match guard.as_mut() {
      Some((owner, hold_count)) if *owner == current => {
        *hold_count -= 1;
        if *hold_count == 0 {
          *guard = None;
          self.cvar.notify_one();
        }
        Ok(())
      },
      _ => Err(LuceneError::illegal_state(
        "DWPT lock is not held by the current thread",
      )),
    }
  }
}

impl<D> DocumentsWriterPerThread<D>
where
  D: Directory,
{
  fn on_aborting_exception(&mut self, throwable: CaughtResult) {
    debug_assert!(
      self.aborting_exception.get().is_none(),
      "aborting error has already been set"
    );
    debug_assert!(!matches!(&throwable, Ok(Ok(()))));
    let _ = self.aborting_exception.set(throwable);
  }
  #[allow(dead_code)]
  pub(crate) fn is_aborted(&self) -> bool {
    self.state.is_aborted()
  }
  /// Marks this writer aborted and releases the document reservations for its segment.
  /// Clears pending updates even if aborting the indexing chain fails. An aborted
  /// writer is removed from the pool.
  pub(crate) fn abort(&mut self) -> Result<()> {
    #[cfg(test)]
    let _execution_scope = ExecutionScope::enter(
      ExecutionOwner::DocumentsWriterPerThread,
      ExecutionMethod::Abort,
    );
    self.state.aborted.store(true, Ordering::SeqCst);
    self.pending_num_docs.fetch_add(
      -(self.state.num_docs_in_ram.load(SeqCst) as i64),
      Ordering::SeqCst,
    );

    let abort_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      if self.info_stream.is_enabled("DWPT") {
        self.info_stream.message("DWPT", "now abort")?;
      }

      let indexing_chain_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.indexing_chain.abort()));
      self.pending_updates.clear();
      unwrap_caught_result!(indexing_chain_result)
    }));
    if self.info_stream.is_enabled("DWPT") {
      self.info_stream.message("DWPT", "done abort")?;
    }
    unwrap_caught_result!(abort_result)
  }
  #[allow(clippy::too_many_arguments)]
  pub(crate) fn new<L, N: Into<Arc<str>>>(
    index_major_version_created: i32,
    segment_name: N,
    directory_orig: Arc<D>,
    directory: Arc<IndexWriterDir<D>>,
    index_writer_config: &L,
    delete_queue: Arc<DocumentsWriterDeleteQueue>,
    field_infos: Builder,
    pending_num_docs: Arc<AtomicI64>,
    enable_test_points: bool,
  ) -> Result<Self>
  where
    L: LiveIndexWriterConfig,
  {
    let info_stream = index_writer_config.get_info_stream();
    let tracking_dir = TrackingDirectoryWrapper::new(directory);
    let directory_wrapped = Arc::new(tracking_dir);
    let pending_updates = BufferedUpdates::new();
    let delete_slice = Some(delete_queue.new_slice());
    let random_id = StringHelper::random_id();
    let id = StringHelper::id_to_string(Some(&random_id));
    let id: Arc<str> = Arc::from(id);
    let segment_info = SegmentInfo::new(
      directory_orig,
      Some((*LATEST).clone()),
      Some((*LATEST).clone()),
      segment_name,
      -1,
      false,
      false,
      Some(index_writer_config.get_codec().clone()),
      HashMap::new(),
      random_id,
      HashMap::new(),
      index_writer_config.get_index_sort().cloned(),
    )?;

    if INFO_VERBOSE && info_stream.is_enabled("DWPT") {
      info_stream.message(
        "DWPT",
        &format!(
          "{} init seg={} delQueue={}",
          std::thread::current().name().unwrap_or(""),
          segment_info.name,
          delete_queue
        ),
      )?;
    }

    let mut indexing_chain = IndexingChain::new(
      index_major_version_created,
      &segment_info,
      directory_wrapped.clone(),
      index_writer_config,
    )?;

    let state = State {
      cvar: Condvar::new(),
      lock_state: Mutex::new(None),
      flush_pending: OnceLock::new(),
      last_committed_bytes_used: AtomicI64::new(0),
      num_docs_in_ram: AtomicI32::new(0),
      id,
      delete_queue,
      has_flushed: OnceLock::new(),
      aborted: AtomicBool::new(false),
    };
    let parent_field = if let Some(parent_field) = index_writer_config.get_parent_field() {
      let field =
        ReservedField::new(NumericDocValuesField::new(parent_field.to_owned(), -1)).into();
      indexing_chain.mark_as_reserved(&field)?;
      Some(Box::new(field))
    } else {
      None
    };

    Ok(DocumentsWriterPerThread {
      directory: directory_wrapped,
      indexing_chain,
      pending_updates,
      segment_info,
      field_infos,
      info_stream,
      delete_slice,
      pending_num_docs,
      enable_test_points,
      delete_doc_ids: Vec::new(),
      num_deleted_doc_ids: 0,
      index_major_version_created,
      files_to_delete: HashSet::new(),
      aborting_exception: OnceLock::new(),
      state: Arc::new(state),
      parent_field,
    })
  }

  pub(crate) fn test_point(&self, message: &str) -> Result<()> {
    if self.enable_test_points {
      debug_assert!(self.info_stream.is_enabled("TP"));
      self.info_stream.message("TP", message)?;
    }
    Ok(())
  }
  /// Reserve each document against the index-wide limit before assigning its local ID.
  fn reserve_one_doc(&self) -> Result<()> {
    let new_count = self
      .pending_num_docs
      .fetch_add(1, Ordering::SeqCst)
      .wrapping_add(1);

    let max = get_actual_max_docs() as i64;
    if new_count > max {
      // Undo this reservation before reporting that the index would exceed its document limit.
      self.pending_num_docs.fetch_sub(1, Ordering::SeqCst);
      return Err(LuceneError::illegal_argument(format!(
        "number of documents in the index cannot exceed {max}"
      )));
    }
    Ok(())
  }
  pub(crate) fn update_documents<DI, FN, S>(
    &mut self,
    docs: DI,
    delete_node: Option<Arc<Node>>,
    flush_notifications: &FN,
    num_docs_in_ram: &AtomicI32,
    writer: &IndexWriter<D>,
    similarity: &S,
  ) -> Result<i64>
  where
    S: Similarity,
    DI: IntoFallibleIterator<Item: IndexingDocument>,
    FN: FlushNotifications,
  {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
      self.test_point("DocumentsWriterPerThread addDocuments start")?;
      debug_assert!(
        self.aborting_exception.get().is_none(),
        "DWPT encountered an aborting error but is still indexing"
      );

      if INFO_VERBOSE && self.info_stream.is_enabled("DWPT") {
        self.info_stream.message(
          "DWPT",
          &format!(
            "{} update delTerm={} docID={} seg={} ",
            thread::current().name().unwrap_or(""),
            match delete_node {
              Some(ref node) => node.to_string(),
              None => "none".to_string(),
            },
            self.state.num_docs_in_ram.load(SeqCst),
            self.segment_info.name
          ),
        )?;
      }

      let docs_in_ram_before = self.state.num_docs_in_ram.load(SeqCst);
      let mut all_docs_indexed = false;
      let index_writer_config = writer.get_config()?;
      let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<i64> {
        let mut docs_iter = docs.into_fallible_iter().peekable();
        while let Some(doc) = docs_iter.next() {
          let doc = doc?;
          let use_parent_field = if self.parent_field.is_some() {
            docs_iter.peek().is_none()
          } else {
            // A sort can split a document block unless the parent field identifies block
            // boundaries.
            if self.segment_info.index_sort.is_some()
              && docs_iter.peek().is_some()
              && self.index_major_version_created >= LUCENE_10_0_0.major
            {
              return Err(LuceneError::illegal_argument(
                "a parent field must be set in order to use document blocks with index sorting; see IndexWriterConfig#setParentField",
              ));
            }
            false
          };

          // Once assigned, this document ID still counts if processing fails and the document
          // is marked deleted.
          self.reserve_one_doc()?;
          let doc_id = self.state.num_docs_in_ram.fetch_add(1, Ordering::SeqCst);
          let process_result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
              let parent_field = self
                .parent_field
                .as_deref_mut()
                .filter(|_| use_parent_field);
              self.indexing_chain.process_document(
                doc_id,
                doc,
                parent_field,
                &mut self.segment_info,
                &mut self.field_infos,
                index_writer_config,
                &self.aborting_exception,
                similarity,
              )
            }));
          num_docs_in_ram.fetch_add(1, Ordering::SeqCst);
          unwrap_caught_result!(process_result)?;
        }

        let num_docs = self.state.num_docs_in_ram.load(SeqCst) - docs_in_ram_before;
        if num_docs > 1 {
          self.segment_info.set_has_blocks();
        }

        all_docs_indexed = true;
        let written = self.finish_documents(delete_node, docs_in_ram_before)?;
        Ok(written)
      }));

      let finally_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
          if !all_docs_indexed && !self.state.aborted.load(Ordering::SeqCst) {
            // Iteration or processing failed before the block was complete. Mark every ID
            // already assigned to this block as deleted, including the failing document
            // if it had received an ID.
            let to_delete = self.state.num_docs_in_ram.load(SeqCst) - docs_in_ram_before;
            self.delete_last_docs(to_delete)?;
          }
          Ok(())
        }));
      IOUtils::finally_caught_result(result, finally_result)
    }));
    self.maybe_abort("updateDocuments", flush_notifications, writer)?;
    unwrap_caught_result!(result)
  }

  fn finish_documents(&mut self, delete_node: Option<Arc<Node>>, doc_id_upto: i32) -> Result<i64> {
    // The batch already has document IDs. Append its optional delete and advance
    // the private slice, or just refresh the slice for an insertion. The slice
    // covers deletes since this writer last advanced it.
    // Apply the delete only after the entire batch succeeds. The exclusive
    // doc_id_upto limit protects the new documents from their own delete.
    let delete_slice = self
      .delete_slice
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("document writer delete slice is missing"))?;
    let seq_no: i64 = if let Some(node) = delete_node {
      let node_identity = Arc::as_ptr(&node);
      let seq = self.state.delete_queue.add_with_slice(node, delete_slice)?;
      debug_assert!(
        delete_slice.is_tail(node_identity),
        "expected the delete term as the tail item"
      );
      delete_slice.apply(&mut self.pending_updates, doc_id_upto)?;
      seq
    } else {
      let mut seq = self.state.delete_queue.update_slice(delete_slice)?;
      if seq < 0 {
        seq = -seq;
        delete_slice.apply(&mut self.pending_updates, doc_id_upto)?;
      } else {
        delete_slice.reset();
      }
      seq
    };

    Ok(seq_no)
  }
  // Records the IDs assigned to an incomplete block. A recoverable failure, such as
  // an analysis error, can leave earlier documents in this writer usable. Flush will
  // clear the recorded IDs in the live-docs mask so no part of the failed block is visible.
  fn delete_last_docs(&mut self, doc_count: i32) -> Result<()> {
    let from = self.state.num_docs_in_ram.load(SeqCst) - doc_count;
    let to = self.state.num_docs_in_ram.load(SeqCst);
    let new_len = self.num_deleted_doc_ids + (to - from) as usize;
    ArrayUtil::grow_capacity(&mut self.delete_doc_ids, new_len)?;

    for doc_id in from..to {
      self.delete_doc_ids.push(doc_id);
      self.num_deleted_doc_ids += 1;
    }
    // Avoid starting a flush during error handling, since another failure could
    // obscure the first. Repeated rejected documents can therefore accumulate
    // in memory if no successful operation triggers a flush.
    Ok(())
  }
  /// Returns the number of buffered document IDs, including IDs marked for deletion.
  pub(crate) fn get_num_docs_in_ram(&self) -> i32 {
    self.state.get_num_docs_in_ram()
  }
  /// Freezes the global updates, returning `None` if the buffer is empty. Applies the
  /// private slice through the same queue boundary to all documents in this writer.
  pub(crate) fn prepare_flush(&mut self) -> Result<Option<FrozenBufferedUpdates>> {
    debug_assert!(self.state.num_docs_in_ram.load(SeqCst) > 0);

    let global_updates = self
      .state
      .delete_queue
      .freeze_global_buffer(self.delete_slice.as_mut())?;
    // The writer normally creates its slice at construction, before the first document.
    // Only apply private updates when the writer still holds a slice.
    if let Some(delete_slice) = self.delete_slice.as_mut() {
      // Include every document assigned so far. Resetting the slice releases consumed
      // nodes while retaining the tail as its new head.
      delete_slice.apply(
        &mut self.pending_updates,
        self.state.num_docs_in_ram.load(SeqCst),
      )?;
      debug_assert!(delete_slice.is_empty());
      delete_slice.reset();
    }
    Ok(global_updates)
  }
  /// Flushes the buffered documents into a new segment. An already aborted writer
  /// can return `Ok(None)` without producing a segment.
  pub(crate) fn flush<FN>(
    &mut self,
    flush_notifications: &FN,
    writer: &IndexWriter<D>,
  ) -> Result<Option<FlushedSegment<D>>>
  where
    FN: FlushNotifications,
  {
    #[cfg(test)]
    let _execution_scope = ExecutionScope::enter(
      ExecutionOwner::DocumentsWriterPerThread,
      ExecutionMethod::Flush,
    );
    debug_assert_eq!(self.state.flush_pending.get(), Some(&true));
    debug_assert!(self.state.num_docs_in_ram.load(SeqCst) > 0);
    debug_assert!(
      self.delete_slice.as_ref().is_none_or(|ds| ds.is_empty()),
      "all deletes must be applied in prepareFlush"
    );

    self
      .segment_info
      .set_max_doc(self.state.num_docs_in_ram.load(SeqCst))?;

    let index_writer_config = writer.get_config()?;
    let io_context = IOContext::with_flush(FlushInfo::new(
      self.state.num_docs_in_ram.load(SeqCst),
      self.state.last_committed_bytes_used.load(Ordering::SeqCst),
    ))?;
    let directory = Arc::clone(&self.directory);
    let mut flush_state = SegmentWriteState::new(
      self.info_stream.clone(),
      &directory,
      Arc::new(self.field_infos.finish_and_take_names()?),
      &io_context,
    );

    let start_mb_used =
      self.state.last_committed_bytes_used.load(Ordering::SeqCst) as f64 / 1024.0 / 1024.0;

    // Document processing can fail after assigning an ID, for example if
    // the analyzer rejects the text. Clear those IDs in the segment's live
    // documents before writing the flush result.
    if self.num_deleted_doc_ids > 0 {
      let max_doc = self.state.num_docs_in_ram.load(SeqCst) as usize;
      let mut live_docs = FixedBitSet::with_set_prefix(max_doc, max_doc);

      for &doc_id in &self.delete_doc_ids[..self.num_deleted_doc_ids] {
        live_docs.clear_with_index(doc_id as usize)?;
      }

      flush_state.live_docs = Some(Arc::new(live_docs));
      flush_state.del_count_on_flush = self.num_deleted_doc_ids as i32;
      self.delete_doc_ids.clear();
      self.num_deleted_doc_ids = 0;
    }

    if self.state.aborted.load(Ordering::SeqCst) {
      if self.info_stream.is_enabled("DWPT") {
        self
          .info_stream
          .message("DWPT", "flush: skip because aborting is set")?;
      }
      return Ok(None);
    }

    let t0 = std::time::Instant::now();

    if self.info_stream.is_enabled("DWPT") {
      self.info_stream.message(
        "DWPT",
        &format!(
          "flush postings as segment {} numDocs={}",
          self.segment_info.name,
          self.state.num_docs_in_ram.load(SeqCst)
        ),
      )?;
    }

    let body_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
      || -> Result<Option<FlushedSegment<D>>> {
        // Finish buffering doc values before borrowing an iterator over the soft-delete
        // field. Count soft deletes against live documents after the indexing chain flushes.
        self.indexing_chain.finish_doc_values_writer()?;
        let mut soft_deleted_docs =
          if let Some(field) = index_writer_config.get_soft_deletes_field() {
            self.indexing_chain.get_has_doc_values(field)?
          } else {
            None
          };
        let sort_map = self.indexing_chain.flush(
          &mut flush_state,
          &mut self.segment_info,
          Some(&mut self.pending_updates),
          index_writer_config,
        )?;
        flush_state.soft_del_count_on_flush = if let Some(ref mut iter) = soft_deleted_docs {
          let cnt = count_soft_deletes(Some(iter), flush_state.live_docs.as_ref())?;
          debug_assert!(self.segment_info.max_doc()? >= (cnt + flush_state.del_count_on_flush));
          cnt
        } else {
          0
        };

        // Writing postings resolved the term deletes for this segment. Keep the other
        // pending updates for the segment-specific packet.
        self.pending_updates.clear_delete_terms();
        let files = self.directory.take_created_files();
        self.segment_info.replace_files(files)?;

        // Move the file set into the segment metadata. Leave a mirror in this writer
        // so the failed-flush path can identify files that need cleanup.
        let replacement_segment_info = self.segment_info.flush_failure_mirror()?;
        let segment_info_per_commit = SegmentCommitInfo::new(
          std::mem::replace(&mut self.segment_info, replacement_segment_info),
          0,
          flush_state.soft_del_count_on_flush,
          -1,
          -1,
          -1,
          Some(StringHelper::random_id()),
        );

        if self.info_stream.is_enabled("DWPT") {
          self.info_stream.message(
            "DWPT",
            &format!(
              "new segment has {} deleted docs",
              flush_state.del_count_on_flush
            ),
          )?;
          self.info_stream.message(
            "DWPT",
            &format!(
              "new segment has {} soft-deleted docs",
              flush_state.soft_del_count_on_flush
            ),
          )?;
          self.info_stream.message(
            "DWPT",
            &format!(
              "new segment has {}; {}; {}; {}; {}",
              if flush_state.field_infos.has_term_vectors() {
                "vectors"
              } else {
                "no vectors"
              },
              if flush_state.field_infos.has_norms() {
                "norms"
              } else {
                "no norms"
              },
              if flush_state.field_infos.has_doc_values() {
                "docValues"
              } else {
                "no docValues"
              },
              if flush_state.field_infos.has_prox() {
                "prox"
              } else {
                "no prox"
              },
              if flush_state.field_infos.has_freq() {
                "freqs"
              } else {
                "no freqs"
              }
            ),
          )?;
          self.info_stream.message(
            "DWPT",
            &format!("flushedFiles={:?}", segment_info_per_commit.files()),
          )?;
          self.info_stream.message(
            "DWPT",
            &format!("flushed codec={}", index_writer_config.get_codec()),
          )?;
        }

        let has_segment_updates = !self.pending_updates.delete_queries.is_empty()
          || self
            .pending_updates
            .num_field_updates
            .load(Ordering::SeqCst)
            != 0;
        if !has_segment_updates {
          self.pending_updates.clear();
        }

        if self.info_stream.is_enabled("DWPT") {
          let new_size_mb = segment_info_per_commit.size_in_bytes()? as f64 / 1024.0 / 1024.0;
          self.info_stream.message(
            "DWPT",
            &format!(
              "flushed: segment={} ramUsed={:.2} MB newFlushedSize={:.2} MB docs/MB={:.2}",
              segment_info_per_commit.info.name,
              start_mb_used,
              new_size_mb,
              segment_info_per_commit.info.max_doc()? as f64 / new_size_mb
            ),
          )?;
        }

        let mut fs = FlushedSegment::new(
          self.info_stream.clone(),
          segment_info_per_commit,
          flush_state.field_infos,
          has_segment_updates.then_some(&mut self.pending_updates),
          flush_state.live_docs.take(),
          flush_state.del_count_on_flush,
          sort_map,
        )?;
        if has_segment_updates {
          self.pending_updates.clear();
        }
        self.seal_flushed_segment(&mut fs, flush_notifications, index_writer_config)?;

        if self.info_stream.is_enabled("DWPT") {
          self.info_stream.message(
            "DWPT",
            &format!("flush time {} ms", t0.elapsed().as_millis()),
          )?;
        }

        Ok(Some(fs))
      },
    ));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
      || -> Result<Option<FlushedSegment<D>>> {
        if let Some(throwable) =
          body_result.clone_caught_failure("panic while handling an aborting flush error")
        {
          self.on_aborting_exception(throwable);
        }
        unwrap_caught_result!(body_result)
      },
    ));
    self.maybe_abort("flush", flush_notifications, writer)?;
    self
      .state
      .has_flushed
      .set(true)
      .map_err(|_| LuceneError::illegal_state("flush already called"))?;

    unwrap_caught_result!(result)
  }

  fn maybe_abort<FN>(
    &mut self,
    location: &str,
    flush_notifications: &FN,
    writer: &IndexWriter<D>,
  ) -> Result<()>
  where
    FN: FlushNotifications,
  {
    if self.aborting_exception.get().is_none() || self.state.aborted.load(Ordering::SeqCst) {
      return Ok(());
    }
    // The first fatal failure aborts this writer. Preserve the failure for notification.
    let event = self
      .aborting_exception
      .get()
      .ok_or_else(|| LuceneError::illegal_state("aborting error must be present"))?
      .clone_caught_failure("panic from an aborting error")
      .ok_or_else(|| LuceneError::illegal_state("aborting error must contain a failure"))?;
    let abort_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.abort()));
    // Report the original fatal error even if aborting the writer itself failed.
    flush_notifications.on_tragic_event(&event, location, writer)?;
    unwrap_caught_result!(abort_result)
  }
  pub(crate) fn take_pending_files_to_delete(&mut self) -> HashSet<String> {
    std::mem::take(&mut self.files_to_delete)
  }
  fn sort_live_docs<T, T2>(live_docs: &T, sort_map: &T2) -> Result<FixedBitSet>
  where
    T: Bits,
    T2: DocMap,
  {
    let live_docs_len = live_docs.length();
    let mut sorted_live_docs = FixedBitSet::with_set_prefix(live_docs_len, live_docs_len);

    for i in 0..live_docs_len {
      if !live_docs.get(i)? {
        let v: i32 = i.try_convert()?;
        sorted_live_docs.clear_with_index(sort_map.old_to_new(v)? as usize)?;
      }
    }
    Ok(sorted_live_docs)
  }
  /// Finishes the segment files, writes the segment metadata and then persists any
  /// live-docs mask separately. If indexing reordered the documents, remap the cleared
  /// bits to the final document IDs before writing the mask.
  pub(crate) fn seal_flushed_segment<FN, T>(
    &mut self,
    flushed_segment: &mut FlushedSegment<D>,
    flush_notifications: &FN,
    index_writer_config: &T,
  ) -> Result<()>
  where
    FN: FlushNotifications,
    T: LiveIndexWriterConfig,
  {
    let new_segment = &mut flushed_segment.segment_info;
    let sort_map = flushed_segment.sort_map.as_deref();
    let res: Result<()> = (|| {
      let segment_info = Arc::get_mut(&mut new_segment.info).ok_or_else(|| {
        LuceneError::illegal_state("flushed segment info must be uniquely owned while sealing")
      })?;
      set_diagnostics(segment_info, SOURCE_FLUSH);
      let context = IOContext::with_flush(FlushInfo::new(
        new_segment.info.max_doc()?,
        new_segment.size_in_bytes()?,
      ))?;

      let mut success = false;
      let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
        if index_writer_config.get_use_compound_file() {
          let segment_info = Arc::get_mut(&mut new_segment.info).ok_or_else(|| {
            LuceneError::illegal_state("flushed segment info must be uniquely owned while sealing")
          })?;
          let mut dir = TrackingDirectoryWrapper::new(self.directory.as_ref());
          // As in add_indexes, cleanup of a partially written compound file belongs to
          // create_compound_file.
          let original_files = create_compound_file(
            &self.info_stream,
            &mut dir,
            segment_info,
            &context,
            IOConsumerImpl::new(flush_notifications),
          )?;
          self.files_to_delete.extend(original_files);
          segment_info.set_use_compound_file(true);
        }

        // Write the segment metadata after building the compound file. The .si file must
        // remain separate and must reflect the final compound-file flag.
        let segment_info = Arc::get_mut(&mut new_segment.info).ok_or_else(|| {
          LuceneError::illegal_state("flushed segment info must be uniquely owned while sealing")
        })?;
        let codec = segment_info.get_codec()?;
        // Changes to the segment metadata after this write would be lost on reopen.
        codec
          .segment_info_format()
          .write(self.directory.as_ref(), segment_info, &context)?;

        // Write live docs separately so the compound file never includes a deletion file.
        if let Some(live_docs) = &flushed_segment.live_docs {
          // TODO: A fully deleted segment could be pruned here instead of waiting for a merge.
          // A near-real-time reader could also take the live-docs mask directly to avoid a file
          // round trip.
          let del_count = flushed_segment.del_count;
          debug_assert!(del_count > 0);

          if self.info_stream.is_enabled("DWPT") {
            self.info_stream.message(
              "DWPT",
              &format!(
                "flush: write {} deletes gen={}",
                del_count,
                new_segment.get_del_gen()
              ),
            )?;
          }
          let codec = new_segment.info.get_codec()?;
          match sort_map {
            Some(map) => {
              codec.live_docs_format().write_live_docs(
                &Self::sort_live_docs(live_docs, map)?,
                self.directory.as_ref(),
                new_segment,
                del_count,
                &context,
              )?;
            },
            None => {
              codec.live_docs_format().write_live_docs(
                live_docs,
                self.directory.as_ref(),
                new_segment,
                del_count,
                &context,
              )?;
            },
          }

          new_segment.set_del_count(del_count)?;
          new_segment.advance_del_gen();
        }

        success = true;
        Ok(())
      }));
      // If sealing failed or panicked, copy the current file set back to the mirror
      // for cleanup. The successful path keeps the metadata on the flushed segment.
      let mirror_result = if matches!(&result, Ok(Err(_)) | Err(_)) {
        new_segment
          .info
          .files()
          .and_then(|files| self.segment_info.set_files(files))
      } else {
        Ok(())
      };
      if !success && self.info_stream.is_enabled("DWPT") {
        self.info_stream.message(
          "DWPT",
          &format!(
            "encountered an error creating a compound file for newly flushed segment {}",
            new_segment.info.name
          ),
        )?;
      }
      match unwrap_caught_result!(result) {
        Ok(()) => mirror_result,
        Err(error) => Err(error),
      }
    })();
    res
  }

  /// Borrows the metadata for the segment currently being written.
  #[allow(dead_code)]
  pub(crate) fn get_segment_info(&self) -> &SegmentInfo<D> {
    &self.segment_info
  }

  /// Returns whether this writer has been marked for flushing.
  pub(crate) fn is_flush_pending(&self) -> bool {
    self.state.is_flush_pending()
  }

  /// Sets this DWPT as flush pending. This can only be set once.
  #[allow(dead_code)]
  pub(crate) fn set_flush_pending(&self) -> Result<()> {
    self.state.set_flush_pending()
  }
  /// Loads the last byte count committed to flush control without locking the writer.
  pub(crate) fn get_last_committed_bytes_used(&self) -> i64 {
    self.state.last_committed_bytes_used.load(Ordering::SeqCst)
  }
  /// Adds a previously measured `delta` to the committed byte count. Debug builds
  /// check that the delta still matches [`Self::get_commit_last_bytes_used_delta`].
  /// Read the updated count with [`Self::get_last_committed_bytes_used`].
  pub(crate) fn commit_last_bytes_used(&self, delta: i64) -> Result<()> {
    debug_assert_eq!(
      self.get_commit_last_bytes_used_delta()?,
      delta,
      "delta has changed"
    );
    self
      .state
      .last_committed_bytes_used
      .fetch_add(delta, Ordering::SeqCst);
    Ok(())
  }
  /// Returns current [`Self::ram_bytes_used`] minus the last committed count without
  /// changing it. Pass this delta to [`Self::commit_last_bytes_used`] when updating
  /// flush accounting.
  pub(crate) fn get_commit_last_bytes_used_delta(&self) -> Result<i64> {
    Ok(self.ram_bytes_used()? - self.state.last_committed_bytes_used.load(Ordering::SeqCst))
  }

  /// Returns whether the flush attempt reached its completion marker. The marker
  /// is set before the saved flush result is propagated, so it cannot prove success.
  #[allow(dead_code)]
  pub(crate) fn has_flushed(&self) -> bool {
    self.state.has_flushed()
  }
}

impl<D> Accountable for DocumentsWriterPerThread<D>
where
  D: Directory,
{
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(
      size_of_vec(&self.delete_doc_ids)
        .saturating_add(self.pending_updates.ram_bytes_used()?)
        .saturating_add(self.indexing_chain.ram_bytes_used()?),
    )
  }

  fn get_child_resources(&self) -> Vec<&dyn Accountable> {
    vec![&self.pending_updates, &self.indexing_chain]
  }
}
impl<D> Display for DocumentsWriterPerThread<D>
where
  D: Directory,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "{} [pendingDeletes={}, segment={}, aborted={}, numDocsInRAM={}, deleteQueue={}, {} deleted docIds]",
      std::any::type_name::<Self>(),
      self.pending_updates,
      self.segment_info.name,
      self.state.aborted.load(Ordering::SeqCst),
      self.state.num_docs_in_ram.load(SeqCst),
      self.state.delete_queue,
      self.num_deleted_doc_ids,
    )
  }
}

pub(crate) struct FlushedSegment<D> {
  pub(crate) segment_info: SegmentCommitInfo<D>,
  pub(crate) field_infos: Arc<FieldInfos>,
  pub(crate) segment_updates: Option<FrozenBufferedUpdates>,
  live_docs: Option<Arc<FixedBitSet>>,
  pub(crate) sort_map: Option<Arc<DocMapImpl>>,
  del_count: i32,
}
impl<D> FlushedSegment<D>
where
  D: Directory,
{
  fn new(
    info_stream: InfoStreamMT,
    segment_info: SegmentCommitInfo<D>,
    field_infos: Arc<FieldInfos>,
    segment_updates: Option<&mut BufferedUpdates>,
    live_docs: Option<Arc<FixedBitSet>>,
    del_count: i32,
    sort_map: Option<Arc<DocMapImpl>>,
  ) -> Result<Self> {
    let segment_updates = match segment_updates {
      Some(upd) if upd.any() => Some(FrozenBufferedUpdates::new(
        info_stream,
        upd,
        Some(Arc::clone(&segment_info.info.id_key)),
      )?),
      _ => None,
    };

    Ok(FlushedSegment {
      segment_info,
      field_infos,
      segment_updates,
      live_docs,
      del_count,
      sort_map,
    })
  }
}

pub struct IOConsumerImpl<'a, FN> {
  flush_notifications: &'a FN,
}
impl<'a, FN> IOConsumerImpl<'a, FN> {
  pub(crate) fn new(flush_notifications: &'a FN) -> Self {
    IOConsumerImpl {
      flush_notifications,
    }
  }
}
impl<FN> IOConsumer<HashSet<String>> for IOConsumerImpl<'_, FN>
where
  FN: FlushNotifications,
{
  fn accept(&mut self, input: HashSet<String>) -> Result<()> {
    self.flush_notifications.delete_unused_files(input)
  }
}
