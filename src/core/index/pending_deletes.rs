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
use crate::core::codecs::live_docs_format::LiveDocsFormat;
use crate::core::codecs::{Codec, CodecLiveDocsBits};
use crate::core::index::codec_reader::CodecReader;
use crate::core::index::doc_values_field_updates::{DocValuesFieldIteratorEnum, MergedIterator};
use crate::core::index::field_info::FieldInfo;
use crate::core::index::field_infos::FieldInfos;
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::pending_soft_deletes::PendingSoftDeletes;
use crate::core::index::segment_commit_info::SegmentCommitInfo;
use crate::core::index::segment_reader::{DefaultLeafReader, SegmentReader};
use crate::core::store::IO_CONTEXT_DEFAULT;

use crate::core::store::directory::Directory;
use crate::core::store::tracking_directory_wrapper::TrackingDirectoryWrapper;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::{HasIdentity, IOUtils};
use std::fmt;
use std::fmt::{Display, Formatter};
use std::sync::Arc;

pub(crate) type DocBits = Arc<CodecLiveDocsBits>;

enum LiveDocsState {
  // Read-only live bits that can be shared with readers.
  ReadOnly(DocBits),
  // Private bits that can be updated until the next snapshot is taken.
  Writable(FixedBitSet),
}

impl HasIdentity for LiveDocsState {
  fn identity(&self) -> &Identity {
    match self {
      Self::ReadOnly(bits) => bits.identity(),
      Self::Writable(bits) => bits.identity(),
    }
  }
}

impl Bits for LiveDocsState {
  fn get(&self, index: usize) -> Result<bool> {
    match self {
      Self::ReadOnly(bits) => bits.get(index),
      Self::Writable(bits) => bits.get(index),
    }
  }

  fn length(&self) -> usize {
    match self {
      Self::ReadOnly(bits) => bits.length(),
      Self::Writable(bits) => bits.length(),
    }
  }

  fn fixed_bit_set(&self) -> Option<&FixedBitSet> {
    match self {
      Self::ReadOnly(bits) => bits.fixed_bit_set(),
      Self::Writable(bits) => Some(bits),
    }
  }

  fn copy_of(&self) -> Result<FixedBitSet> {
    match self {
      Self::ReadOnly(bits) => bits.copy_of(),
      Self::Writable(bits) => bits.copy_of(),
    }
  }
}

/// Tracks hard deletions for one segment and writes a new live-document generation
/// when there are pending changes.
pub(crate) struct PendingDeletes {
  // Stable segment ID used to find the matching commit metadata.
  pub(crate) info_id: Arc<str>,
  live_docs: Option<LiveDocsState>,
  pub(crate) pending_delete_count: i32,
  pub(crate) live_docs_initialized: bool,
  pub(crate) max_doc: i32,
}
impl PendingDeletes {
  pub(crate) fn from_reader<D>(
    reader: &SegmentReader<D>,
    info: &SegmentCommitInfo<D>,
  ) -> Result<Self>
  where
    D: Directory,
  {
    let mut v = Self::with(
      Arc::clone(&reader.original_si_id),
      reader.get_live_docs()?,
      true,
      info.info.max_doc()?,
    );
    v.pending_delete_count = reader.num_deleted_docs()? - info.get_del_count();
    Ok(v)
  }
  pub(crate) fn new<D>(info: &SegmentCommitInfo<D>) -> Result<Self> {
    // Without existing deletions, all documents are live and no reader is needed
    // to apply deletes carried over to a new merge output. Published segments
    // have a reader opened when their state is collected for buffered updates.
    Ok(PendingDeletes::with(
      Arc::clone(&info.info.id_key),
      None,
      !info.has_deletions(),
      info.info.max_doc()?,
    ))
  }

  pub(crate) fn with(
    info_id: Arc<str>,
    live_docs: Option<DocBits>,
    live_docs_initialized: bool,
    max_doc: i32,
  ) -> Self {
    PendingDeletes {
      info_id,
      live_docs: live_docs.map(LiveDocsState::ReadOnly),
      pending_delete_count: 0,
      live_docs_initialized,
      max_doc,
    }
  }
  pub(crate) fn get_mutable_bits(&mut self) -> Result<&mut FixedBitSet> {
    // Existing deletions must be loaded before the first mutation.
    debug_assert!(
      self.live_docs_initialized,
      "can't delete if liveDocs are not initialized",
    );
    // Copy on the first write so readers sharing the old live docs keep their snapshot. Later
    // deletes can reuse the writable bits.
    let writable_live_docs = match self.live_docs.as_ref() {
      Some(LiveDocsState::ReadOnly(bits)) => Some(bits.copy_of()?),
      Some(LiveDocsState::Writable(_)) => None,
      None => {
        let max_doc = self.max_doc as usize;
        Some(FixedBitSet::with_set_prefix(max_doc, max_doc))
      },
    };
    if let Some(writable_live_docs) = writable_live_docs {
      self.live_docs = Some(LiveDocsState::Writable(writable_live_docs));
    }
    match self.live_docs.as_mut() {
      Some(LiveDocsState::Writable(bits)) => Ok(bits),
      _ => Err(LuceneError::illegal_state(
        "live_docs should be FixedBitSet",
      )),
    }
  }

  fn assert_check_live_docs<T>(
    &self,
    bits: &T,
    expected_length: i32,
    expected_delete_count: i32,
  ) -> Result<bool>
  where
    T: Bits,
  {
    debug_assert_eq!(
      bits.length(),
      expected_length as usize,
      "length: {} != expected: {}",
      bits.length(),
      expected_length
    );

    let mut deleted = 0;
    for i in 0..bits.length() {
      if !bits.get(i)? {
        deleted += 1;
      }
    }

    debug_assert_eq!(
      deleted, expected_delete_count,
      "deleted: {deleted} != expected: {expected_delete_count}"
    );

    Ok(true)
  }
}
impl PendingDeletesBase for PendingDeletes {
  fn get_info_id(&self) -> &str {
    &self.info_id
  }

  fn delete<D>(&mut self, doc_id: i32, _info: &SegmentCommitInfo<D>) -> Result<bool> {
    debug_assert!(self.max_doc > 0);

    let mutable_bits = self.get_mutable_bits()?;
    let doc_index = doc_id as usize;
    debug_assert!(mutable_bits.length() > 0);

    debug_assert!(
      (0..mutable_bits.length()).contains(&doc_index),
      "out of bounds: docID={} liveDocsLength={} seg={} maxDoc={}",
      doc_id,
      mutable_bits.length(),
      self.info_id,
      self.max_doc
    );

    let did_delete = mutable_bits.get_and_clear(doc_index);
    if did_delete {
      self.pending_delete_count += 1;
    }
    Ok(did_delete)
  }

  fn get_hard_live_docs(&mut self) -> Option<DocBits> {
    self.get_live_docs()
  }

  fn get_live_docs(&mut self) -> Option<DocBits> {
    // Publish a read-only snapshot. The next mutation will copy these bits.
    self.live_docs.take().map(|live_docs| {
      let bits = match live_docs {
        LiveDocsState::ReadOnly(bits) => bits,
        LiveDocsState::Writable(bits) => {
          #[cfg(not(test))]
          {
            Arc::new(bits.to_read_only_bits())
          }
          #[cfg(test)]
          {
            Arc::new(CodecLiveDocsBits::Lucene90(bits.to_read_only_bits()))
          }
        },
      };
      self.live_docs = Some(LiveDocsState::ReadOnly(bits.clone()));
      bits
    })
  }

  fn num_pending_deletes(&self) -> i32 {
    self.pending_delete_count
  }

  fn on_new_reader<D>(
    &mut self,
    reader: &SegmentReader<D>,
    info: &SegmentCommitInfo<D>,
  ) -> Result<()>
  where
    D: Directory,
  {
    if !self.live_docs_initialized {
      debug_assert!(!matches!(&self.live_docs, Some(LiveDocsState::Writable(_))));
      if reader.has_deletions()? {
        // Initialize from the first reader only if the constructor left live docs unresolved.
        // No in-memory deletes may precede this initial snapshot.
        debug_assert_eq!(
          self.pending_delete_count, 0,
          "pendingDeleteCount: {}",
          self.pending_delete_count
        );
        self.live_docs = reader.get_live_docs()?.map(LiveDocsState::ReadOnly);

        if let Some(bits) = &self.live_docs {
          let max_doc = info.info.max_doc()?;
          let del_count = info.get_del_count();
          debug_assert!(
            self
              .assert_check_live_docs(bits, max_doc, del_count)
              .unwrap_or(false)
          );
        }
      }
      self.live_docs_initialized = true;
    }
    Ok(())
  }
  /// Resets the pending count. The current live-document mask is left in place.
  fn drop_changes(&mut self) {
    self.pending_delete_count = 0;
  }

  fn write_live_docs<D1, D2>(&mut self, dir: D1, info: &mut SegmentCommitInfo<D2>) -> Result<bool>
  where
    D1: Directory,
  {
    if self.pending_delete_count == 0 {
      return Ok(false);
    }

    let live_docs = match self.live_docs.as_ref() {
      Some(ld) => ld,
      None => return Err(LuceneError::illegal_state("liveDocs must be initialized")),
    };
    debug_assert!(info.info.max_doc()? == self.max_doc);
    // Pending deletions require an initialized live-document mask.
    debug_assert_eq!(
      live_docs.length(),
      info.info.max_doc()? as usize,
      "liveDocs.length must match maxDoc"
    );
    // Track files here so the caller can clean up a partial write for any codec.
    let tracking_dir = TrackingDirectoryWrapper::new(dir);
    // Write directly to the new generation’s final name. A commit cannot expose it
    // until its segments file references the new generation.
    let mut success = false;
    let write_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      let codec = info.info.get_codec()?;
      codec.live_docs_format().write_live_docs(
        live_docs,
        &tracking_dir,
        info,
        self.pending_delete_count,
        IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?,
      )?;
      success = true;
      Ok(())
    }));

    if !success {
      // Use a fresh file name on retry without changing the current live-docs generation.
      info.advance_next_write_del_gen();
      // Best-effort cleanup of files created by this failed attempt.
      IOUtils::delete_files_ignoring_exceptions(
        &tracking_dir.in_,
        tracking_dir.take_created_files(),
      );
    }
    unwrap_caught_result!(write_res)?;
    // Advance the visible generation only after the write succeeds, so a failed
    // write leaves the previous live-docs file in use.
    info.advance_del_gen();
    let new_del_count = info.get_del_count() + self.pending_delete_count;
    info.set_del_count(new_del_count)?;
    self.drop_changes();

    Ok(true)
  }

  fn is_fully_deleted<D>(
    &mut self,
    info: &SegmentCommitInfo<D>,
    _reader: Option<&DefaultLeafReader<D>>,
    _field_infos: Option<FieldInfos>,
    _on_new_reader: bool,
  ) -> Result<bool>
  where
    D: Directory,
  {
    debug_assert!(info.info.max_doc()? == self.max_doc);
    Ok(self.get_del_count(info) == info.info.max_doc()?)
  }

  fn num_deletes_to_merge<D>(
    &mut self,
    _info: &SegmentCommitInfo<D>,
    _reader: Option<&DefaultLeafReader<D>>,
    _field_infos: Option<FieldInfos>,
    _on_new_reader: bool,
  ) -> Result<()>
  where
    D: Directory,
  {
    Ok(())
  }

  fn max_doc(&self) -> i32 {
    self.max_doc
  }

  fn must_init_on_delete(&self) -> bool {
    false
  }
}
impl fmt::Display for PendingDeletes {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "{}(seg={} numPendingDeletes={} writeable={})",
      std::any::type_name::<Self>(),
      self.info_id,
      self.pending_delete_count,
      matches!(&self.live_docs, Some(LiveDocsState::Writable(_)))
    )
  }
}

pub(crate) trait PendingDeletesBase: Display {
  fn get_info_id(&self) -> &str;
  /// Marks a hard deletion. Returns `true` only when the hard live bit changed.
  /// A soft-deleted document can still be hard-deleted once.
  fn delete<D>(&mut self, doc_id: i32, info: &SegmentCommitInfo<D>) -> Result<bool>;
  /// Returns a snapshot of documents surviving hard deletions, ignoring soft deletes.
  fn get_hard_live_docs(&mut self) -> Option<DocBits>;
  /// Returns the current live-document snapshot, including any soft-delete filtering.
  fn get_live_docs(&mut self) -> Option<DocBits>;
  /// Returns the net deletion count still pending, including adjustments for
  /// soft-deleted documents that have since been hard-deleted.
  fn num_pending_deletes(&self) -> i32;
  /// Supplies a newly opened segment reader so unresolved masks or a newer
  /// soft-delete generation can be incorporated.
  fn on_new_reader<D>(
    &mut self,
    reader: &SegmentReader<D>,
    info: &SegmentCommitInfo<D>,
  ) -> Result<()>
  where
    D: Directory;
  fn drop_changes(&mut self);
  /// Writes pending hard deletions and returns `true` if a new live-document file
  /// was written. Soft-delete count changes alone do not require that file.
  fn write_live_docs<D1, D2>(&mut self, dir: D1, info: &mut SegmentCommitInfo<D2>) -> Result<bool>
  where
    D1: Directory;
  /// Checks whether all documents in this segment are deleted, including pending deletes.
  fn is_fully_deleted<D>(
    &mut self,
    info: &SegmentCommitInfo<D>,
    reader: Option<&DefaultLeafReader<D>>,
    field_infos: Option<FieldInfos>,
    on_new_reader: bool,
  ) -> Result<bool>
  where
    D: Directory;

  fn num_deletes_to_merge<D>(
    &mut self,
    info: &SegmentCommitInfo<D>,
    reader: Option<&DefaultLeafReader<D>>,
    field_infos: Option<FieldInfos>,
    on_new_reader: bool,
  ) -> Result<()>
  where
    D: Directory;

  /// Checks whether the mask identity or total deletion count has changed since
  /// this reader was opened.
  fn needs_refresh<D>(
    &mut self,
    reader: &SegmentReader<D>,
    info: &SegmentCommitInfo<D>,
  ) -> Result<bool>
  where
    D: Directory,
  {
    let live_docs_changed = match (reader.get_live_docs()?, self.get_live_docs()) {
      (None, None) => false,
      (Some(reader_bits), Some(current_bits)) => reader_bits.identity() != current_bits.identity(),
      _ => true,
    };
    Ok(live_docs_changed || reader.num_deleted_docs()? != self.get_del_count(info))
  }
  /// Adds recorded hard and soft deletions to the net pending change.
  fn get_del_count<D>(&self, info: &SegmentCommitInfo<D>) -> i32 {
    info.get_del_count() + info.get_soft_del_count() + self.num_pending_deletes()
  }
  /// Returns `max_doc` minus all recorded and pending deletions.
  fn num_docs<D>(&self, info: &SegmentCommitInfo<D>) -> Result<i32> {
    debug_assert!(info.info.max_doc()? == self.max_doc());
    let max_doc = info.info.max_doc()?;
    Ok(max_doc - self.get_del_count(info))
  }
  // For debug assertions, count live bits and compare the result with both the
  // pending state and the reader’s document counts.
  fn verify_doc_counts<D, T>(&mut self, reader: &T, info: &SegmentCommitInfo<D>) -> Result<bool>
  where
    T: CodecReader,
  {
    debug_assert!(info.info.max_doc()? == self.max_doc());
    let max_doc = info.info.max_doc()?;
    let mut count = 0;
    match self.get_live_docs() {
      Some(bits) => {
        for doc_id in 0..max_doc {
          if bits.get(doc_id as usize)? {
            count += 1;
          }
        }
      },
      _ => {
        count = max_doc;
      },
    }

    debug_assert_eq!(
      self.num_docs(info)?,
      count,
      "info.maxDoc={} info.getDelCount={} info.getSoftDelCount={} pendingDeletes={} count={} numDocs={}",
      max_doc,
      info.get_del_count(),
      info.get_soft_del_count(),
      self.num_pending_deletes(),
      count,
      self.num_docs(info)?
    );

    debug_assert_eq!(
      reader.num_docs()?,
      self.num_docs(info)?,
      "reader.numDocs={} numDocs={}",
      reader.num_docs()?,
      self.num_docs(info)?
    );

    debug_assert!(
      reader.num_deleted_docs()? <= max_doc,
      "delCount={} info.maxDoc={} pendingDeleteCount={} info.getDelCount={}",
      reader.num_deleted_docs()?,
      max_doc,
      self.num_pending_deletes(),
      info.get_del_count()
    );
    Ok(true)
  }
  fn max_doc(&self) -> i32;
  /// Called for each field update. Implementations that track soft deletes can
  /// use the updates to revise the live documents. The default does nothing.
  fn on_doc_values_update<D>(
    &mut self,
    _field_info: &FieldInfo,
    _iterator: Option<MergedIterator<DocValuesFieldIteratorEnum>>,
    _info: &mut SegmentCommitInfo<D>,
  ) -> Result<()> {
    Ok(())
  }
  /// Returns whether this implementation requests reader initialization through
  /// [`Self::on_new_reader`] before deletion. Soft deletes can require a combined mask.
  fn must_init_on_delete(&self) -> bool;
}

pub(crate) enum PendingDeletesEnum {
  PD(PendingDeletes),
  Soft(PendingSoftDeletes),
}
impl PendingDeletesEnum {
  pub(crate) fn dv_gen(&self) -> Result<i64> {
    match self {
      PendingDeletesEnum::PD(_a) => Err(LuceneError::unsupported_operation("no dvGen for PD")),
      PendingDeletesEnum::Soft(b) => Ok(b.dv_generation),
    }
  }
  pub(crate) fn field(&self) -> Result<&str> {
    match self {
      PendingDeletesEnum::PD(_a) => Err(LuceneError::unsupported_operation("no dvGen for PD")),
      PendingDeletesEnum::Soft(b) => Ok(&b.field),
    }
  }
}

impl Display for PendingDeletesEnum {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    match self {
      PendingDeletesEnum::PD(a) => a.fmt(f),
      PendingDeletesEnum::Soft(b) => b.fmt(f),
    }
  }
}

impl PendingDeletesBase for PendingDeletesEnum {
  fn get_info_id(&self) -> &str {
    match self {
      PendingDeletesEnum::PD(a) => a.get_info_id(),
      PendingDeletesEnum::Soft(b) => b.get_info_id(),
    }
  }

  fn delete<D>(&mut self, doc_id: i32, info: &SegmentCommitInfo<D>) -> Result<bool> {
    match self {
      PendingDeletesEnum::PD(a) => a.delete(doc_id, info),
      PendingDeletesEnum::Soft(b) => b.delete(doc_id, info),
    }
  }

  fn get_hard_live_docs(&mut self) -> Option<DocBits> {
    match self {
      PendingDeletesEnum::PD(a) => a.get_hard_live_docs(),
      PendingDeletesEnum::Soft(b) => b.get_hard_live_docs(),
    }
  }

  fn get_live_docs(&mut self) -> Option<DocBits> {
    match self {
      PendingDeletesEnum::PD(a) => a.get_live_docs(),
      PendingDeletesEnum::Soft(b) => b.get_live_docs(),
    }
  }

  fn num_pending_deletes(&self) -> i32 {
    match self {
      PendingDeletesEnum::PD(a) => a.num_pending_deletes(),
      PendingDeletesEnum::Soft(b) => b.num_pending_deletes(),
    }
  }

  fn on_new_reader<D>(
    &mut self,
    reader: &SegmentReader<D>,
    info: &SegmentCommitInfo<D>,
  ) -> Result<()>
  where
    D: Directory,
  {
    match self {
      PendingDeletesEnum::PD(a) => a.on_new_reader(reader, info),
      PendingDeletesEnum::Soft(b) => b.on_new_reader(reader, info),
    }
  }

  fn drop_changes(&mut self) {
    match self {
      PendingDeletesEnum::PD(a) => a.drop_changes(),
      PendingDeletesEnum::Soft(b) => b.drop_changes(),
    }
  }

  fn write_live_docs<D1, D2>(&mut self, dir: D1, info: &mut SegmentCommitInfo<D2>) -> Result<bool>
  where
    D1: Directory,
  {
    match self {
      PendingDeletesEnum::PD(a) => a.write_live_docs(dir, info),
      PendingDeletesEnum::Soft(b) => b.write_live_docs(dir, info),
    }
  }

  fn is_fully_deleted<D>(
    &mut self,
    info: &SegmentCommitInfo<D>,
    reader: Option<&DefaultLeafReader<D>>,
    field_infos: Option<FieldInfos>,
    on_new_reader: bool,
  ) -> Result<bool>
  where
    D: Directory,
  {
    match self {
      PendingDeletesEnum::PD(a) => a.is_fully_deleted(info, reader, field_infos, on_new_reader),
      PendingDeletesEnum::Soft(b) => b.is_fully_deleted(info, reader, field_infos, on_new_reader),
    }
  }

  fn num_deletes_to_merge<D>(
    &mut self,
    info: &SegmentCommitInfo<D>,
    reader: Option<&DefaultLeafReader<D>>,
    field_infos: Option<FieldInfos>,
    on_new_reader: bool,
  ) -> Result<()>
  where
    D: Directory,
  {
    match self {
      PendingDeletesEnum::PD(a) => a.num_deletes_to_merge(info, reader, field_infos, on_new_reader),
      PendingDeletesEnum::Soft(b) => {
        b.num_deletes_to_merge(info, reader, field_infos, on_new_reader)
      },
    }
  }

  fn max_doc(&self) -> i32 {
    match self {
      PendingDeletesEnum::PD(a) => a.max_doc(),
      PendingDeletesEnum::Soft(b) => b.max_doc(),
    }
  }

  fn on_doc_values_update<D>(
    &mut self,
    info: &FieldInfo,
    iterator: Option<MergedIterator<DocValuesFieldIteratorEnum>>,
    segment_info: &mut SegmentCommitInfo<D>,
  ) -> Result<()> {
    match self {
      PendingDeletesEnum::PD(a) => a.on_doc_values_update(info, iterator, segment_info),
      PendingDeletesEnum::Soft(b) => b.on_doc_values_update(info, iterator, segment_info),
    }
  }

  fn must_init_on_delete(&self) -> bool {
    match self {
      PendingDeletesEnum::PD(a) => a.must_init_on_delete(),
      PendingDeletesEnum::Soft(b) => b.must_init_on_delete(),
    }
  }
}
