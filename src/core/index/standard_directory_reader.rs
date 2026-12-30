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
use crate::core::index::base_composite_reader::{
  BCRStoredFieldsImpl, BCRTermVectorsImpl, BaseCompositeReader, BaseCompositeReaderBase,
};
use crate::core::index::composite_reader::CompositeReader;
use crate::core::index::directory_reader::{DirectoryReader, DirectoryReaderBase};
use crate::core::index::dummy::dummy_index_commit::DummyIndexCommit;
use crate::core::index::index_commit::{IndexCommit, cmp_commit, is_same_commit};
use crate::core::index::index_reader::{
  CacheHelper, CacheKey, ClosedListener, CompositeReaderContextKind, IndexReader, IndexReaderBase,
  ReaderClosedListenerList,
};
use crate::core::index::index_writer::{IndexWriter, Inner};
use crate::core::index::leaf_reader::LeafReader;
pub use crate::core::index::live_index_writer_config::LeafSorter;
use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::index::merge_policy::MergePolicy;
use crate::core::index::segment_commit_info::SegmentCommitInfo;
use crate::core::index::segment_infos::{FindSegmentsFile, SegmentInfos};
use crate::core::index::segment_reader::{DefaultLeafReader, SegmentReader};
use crate::core::index::term::Term;
use crate::core::store::IO_CONTEXT_DEFAULT;
use crate::core::store::IOContext;
use crate::core::store::directory::Directory;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::io_function::IOFunction;
use crate::core::util::io_utils::IOUtils;
use crate::core::util::{LATEST, MIN_SUPPORTED_MAJOR};
use parking_lot::Mutex;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt::{Display, Formatter, Write};
use std::sync::Arc;
use std::sync::atomic::Ordering as AtomicOrdering;

/// Default implementation of DirectoryReader.
pub struct StandardDirectoryReader<D>
where
  D: Directory,
{
  pub(crate) writer: Option<Arc<IndexWriter<D>>>,
  pub(crate) segment_infos: SegmentInfos<D>,
  apply_all_deletes: bool,
  write_all_deletes: bool,
  base_composite_reader_base: BaseCompositeReaderBase<DefaultLeafReader<D>>,
  directory_reader_base: DirectoryReaderBase<D>,
  sub_reader_sorter: Option<LeafSorter<D>>,
  index_base: IndexReaderBase,
  cache_helper: CacheHelperImpl,
}
impl<D> StandardDirectoryReader<D>
where
  D: Directory + 'static,
{
  pub(crate) fn new(
    directory: Arc<D>,
    readers: Vec<DefaultLeafReader<D>>,
    writer: Option<Arc<IndexWriter<D>>>,
    segment_infos: SegmentInfos<D>,
    leaf_sorter: Option<LeafSorter<D>>,
    apply_all_deletes: bool,
    write_all_deletes: bool,
  ) -> Result<Self> {
    let index_base = IndexReaderBase::new();
    let base_composite_reader_base =
      BaseCompositeReaderBase::new(readers, leaf_sorter.as_ref(), &index_base)?;
    let directory_reader_base = DirectoryReaderBase::new(directory);
    let cache_helper = CacheHelperImpl::new(&index_base);
    Ok(StandardDirectoryReader {
      writer,
      segment_infos,
      apply_all_deletes,
      write_all_deletes,
      base_composite_reader_base,
      directory_reader_base,
      sub_reader_sorter: leaf_sorter,
      index_base,
      cache_helper,
    })
  }

  /// Opens the requested commit, or the latest one, using the minimum supported index version.
  pub(crate) fn open<IC>(
    directory: Arc<D>,
    commit: Option<&IC>,
    leaf_sorter: Option<LeafSorter<D>>,
  ) -> Result<StandardDirectoryReader<D>>
  where
    D: Directory,
    IC: IndexCommit<Directory = Arc<D>>,
  {
    Self::open_with_version(directory, *MIN_SUPPORTED_MAJOR, commit, leaf_sorter)
  }
  /// Opens a commit with the minimum permitted index creation version.
  pub(crate) fn open_with_version<IC>(
    directory: Arc<D>,
    min_supported_major_version: i32,
    commit: Option<&IC>,
    leaf_sorter: Option<LeafSorter<D>>,
  ) -> Result<StandardDirectoryReader<D>>
  where
    D: Directory,
    IC: IndexCommit<Directory = Arc<D>>,
  {
    let mut finder =
      FindSegmentsFileImpl1::new(min_supported_major_version, directory, leaf_sorter);
    match commit {
      Some(c) => finder.run_with_commit(c),
      None => finder.run(),
    }
  }

  fn do_open_from_commit<IC>(&self, commit: Option<&IC>) -> Result<Self>
  where
    IC: IndexCommit<Directory = Arc<D>>,
  {
    let leaf_reads = self.get_sequential_sub_readers();
    let mut finder = FindSegmentsFileImpl2::new(
      self.directory().directory.clone(),
      leaf_reads,
      self.sub_reader_sorter.clone(),
    );

    match commit {
      Some(commit) => finder.run_with_commit(commit),
      None => finder.run(),
    }
  }

  fn do_open_from_writer<IC>(&self, commit: Option<&IC>) -> Result<Option<Self>>
  where
    IC: IndexCommit<Directory = Arc<D>>,
  {
    if let Some(commit) = commit {
      return Ok(Some(self.do_open_from_commit(Some(commit))?));
    }

    let writer = self
      .writer
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("reader was not opened from an IndexWriter"))?;

    if writer.nrt_is_current(self.segment_infos.get_version())? {
      return Ok(None);
    }

    let reader = writer.get_reader(self.apply_all_deletes, self.write_all_deletes)?;

    // The new snapshot may still have the same version. Release it before returning None.
    if reader.get_version()? == self.segment_infos.get_version() {
      reader.dec_ref()?;
      return Ok(None);
    }

    Ok(Some(reader))
  }

  fn do_open_no_writer<IC>(&self, commit: Option<&IC>) -> Result<Option<Self>>
  where
    IC: IndexCommit<Directory = Arc<D>>,
  {
    if commit.is_none() {
      if self.is_current()? {
        return Ok(None);
      }
    } else if let Some(commit) = commit {
      if !self
        .directory()
        .directory
        .is_same_identity(&*commit.get_directory())
      {
        return Err(
          std::io::Error::other("the specified commit does not match the specified Directory")
            .into(),
        );
      }
      if let Some(segments_file_name) = self.segment_infos.get_segments_file_name()
        && commit.get_segments_file_name() == segments_file_name
      {
        return Ok(None);
      }
    }

    Ok(Some(self.do_open_from_commit(commit)?))
  }

  /// Returns the segment metadata associated with this reader for internal use.
  pub(crate) fn get_segment_infos(&self) -> &SegmentInfos<D> {
    &self.segment_infos
  }
}
pub(crate) fn open_with_reader_function<D, IO>(
  writer: &Arc<IndexWriter<D>>,
  reader_function: &mut IO,
  infos: Option<&SegmentInfos<D>>,
  inner: &mut Inner<D>, // hold IndexWriter lock
  apply_all_deletes: bool,
  write_all_deletes: bool,
) -> Result<StandardDirectoryReader<D>>
where
  D: Directory + 'static,
  IO: IOFunction<SegmentCommitInfo<D>, Inner<D>, DefaultLeafReader<D>>,
{
  let mut segment_infos = infos.unwrap_or(&inner.segment_infos).try_clone()?;
  // The caller holds the writer lock, so segment order is stable. Iterate forward and
  // defer pruning the cloned metadata until all readers have been acquired.
  let num_segments = segment_infos.size();
  let mut readers = Vec::with_capacity(num_segments);
  let dir = writer.get_directory();
  let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
    let mut dropped = Vec::new();
    let infos = infos.unwrap_or(&segment_infos);
    for i in 0..num_segments {
      // Use the supplied snapshot when available. Otherwise the unpruned clone still
      // preserves the segment identity used for reader-pool lookups.
      let info = match infos.info(i) {
        Some(info) => info,
        None => {
          return Err(LuceneError::illegal_argument(
            "SegmentInfoPerCommit at index {} is None".to_string(),
          ));
        },
      };
      debug_assert!(info.info.dir.is_same_identity(&dir));
      let reader = reader_function.apply(info, inner)?;
      if reader.num_docs()? > 0
        || writer
          .get_config()?
          .get_merge_policy()
          .keep_fully_deleted_segment(|| Ok(reader.clone()))?
      {
        // Transfer the acquired reader reference to the directory reader’s list.
        readers.push(reader);
      } else {
        reader.dec_ref()?;
        dropped.push(i);
      }
    }
    match dropped.as_slice() {
      [] => {},
      [index] => segment_infos.remove(*index),
      [first, .., last] => {
        let mut index = *first;
        let range = index..=*last;
        let mut dropped = dropped.into_iter().peekable();
        let removed = segment_infos.segments.extract_if(range, |_| {
          let remove = dropped.next_if_eq(&index).is_some();
          index += 1;
          remove
        });
        for info in removed {
          segment_infos
            .dropped_segment_commit_infos
            .insert(Arc::clone(&info.info.id_key), info);
        }
      },
    }
    let leaf_sorter = writer.get_config()?.get_leaf_sorter().cloned();
    writer.inc_ref_deleter(&segment_infos, Some(inner))?;
    let reader = StandardDirectoryReader::new(
      dir,
      readers.clone(),
      Some(writer.clone()),
      segment_infos,
      leaf_sorter,
      apply_all_deletes,
      write_all_deletes,
    )?;
    readers.clear();
    Ok(reader)
  }));
  let close_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
    IOUtils::apply_to_all(readers.iter().map(Some), IndexReader::dec_ref)
  }));
  IOUtils::use_or_suppress_caught_result(result, close_result)
}
pub(crate) fn open_with_leaf_sorter<D>(
  directory: Arc<D>,
  infos: SegmentInfos<D>,
  old_readers: &[DefaultLeafReader<D>],
  leaf_sorter: Option<LeafSorter<D>>,
) -> Result<StandardDirectoryReader<D>>
where
  D: Directory + 'static,
{
  // Index the old leaves by segment name to find candidates for reuse.
  let mut segment_readers = HashMap::with_capacity(old_readers.len());
  for (i, sr) in old_readers.iter().enumerate() {
    segment_readers.insert(sr.get_segment_name(), i);
  }

  let mut new_readers: Vec<Option<DefaultLeafReader<D>>> =
    (0..infos.size()).map(|_| None).collect();
  let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
    for i in (0..infos.size()).rev() {
      let commit_info = infos
        .info(i)
        .ok_or_else(|| LuceneError::illegal_state("segment info is missing"))?;

      // A name match is only a candidate. Check the segment ID and file layout below.
      let old_reader = segment_readers
        .get(commit_info.info.name.as_ref())
        .map(|old_reader_index| &old_readers[*old_reader_index]);

      // A matching name with a different segment ID can reveal that the index was
      // deleted and rebuilt while the old reader was open.
      if let Some(old_reader) = old_reader
        && commit_info.info.get_id() != old_reader.get_segment_info().info.get_id()
      {
        return Err(LuceneError::illegal_state(format!(
          "same segment {} has invalid doc count change; likely you are re-opening a reader after illegally removing index files yourself and building a new index in their place. Use IndexWriter::delete_all or open a new IndexWriter using OpenMode::Create instead",
          commit_info.info.name
        )));
      }

      // Reuse a segment only when the old reader can still read its files. A change in
      // compound-file layout requires a fresh reader.
      let new_reader = match old_reader {
        None => Arc::new(SegmentReader::new(
          commit_info,
          infos.get_index_created_version_major(),
          IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?,
        )?),
        Some(old_reader)
          if commit_info.info.get_use_compound_file()
            != old_reader.get_segment_info().info.get_use_compound_file() =>
        {
          Arc::new(SegmentReader::new(
            commit_info,
            infos.get_index_created_version_major(),
            IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?,
          )?)
        },
        Some(old_reader) => {
          if old_reader.is_nrt {
            // An NRT view can include uncommitted deletes and DocValues updates. Use the
            // commit’s live docs and reopen the segment against the committed generations.
            let (live_docs, hard_live_docs) = if commit_info.has_deletions() {
              let live_docs = Arc::new(
                commit_info
                  .info
                  .get_codec()?
                  .live_docs_format()
                  .read_live_docs(
                    commit_info.info.dir.as_ref(),
                    commit_info,
                    &IOContext::read_once_io_context()?,
                  )?,
              );
              (Some(live_docs.clone()), Some(live_docs))
            } else {
              (None, None)
            };
            Arc::new(SegmentReader::new_from_reader(
              commit_info,
              old_reader,
              live_docs,
              hard_live_docs,
              commit_info.info.max_doc()? - commit_info.get_del_count(),
              false,
            )?)
          } else if old_reader.get_segment_info().get_del_gen() == commit_info.get_del_gen()
            && old_reader.get_segment_info().get_field_infos_gen()
              == commit_info.get_field_infos_gen()
          {
            // Both generations are unchanged. Retain a reader reference
            // before sharing the handle with the reopened directory reader.
            old_reader.inc_ref()?;
            old_reader.clone()
          } else if old_reader.get_segment_info().get_del_gen() == commit_info.get_del_gen() {
            // Only the field-infos generation changed. Reopen for DocValues updates and
            // reuse both live-docs masks and the live count.
            Arc::new(SegmentReader::new_from_reader(
              commit_info,
              old_reader,
              old_reader.get_live_docs()?,
              old_reader.get_hard_live_docs()?,
              old_reader.num_docs()?,
              false,
            )?)
          } else {
            // The deletion generation changed. Reload the committed mask whether or not
            // there are also DocValues updates.
            let (live_docs, hard_live_docs) = if commit_info.has_deletions() {
              let live_docs = Arc::new(
                commit_info
                  .info
                  .get_codec()?
                  .live_docs_format()
                  .read_live_docs(
                    commit_info.info.dir.as_ref(),
                    commit_info,
                    &IOContext::read_once_io_context()?,
                  )?,
              );
              (Some(live_docs.clone()), Some(live_docs))
            } else {
              (None, None)
            };
            // Use the committed delete count and mark the new reader as a disk view.
            Arc::new(SegmentReader::new_from_reader(
              commit_info,
              old_reader,
              live_docs,
              hard_live_docs,
              commit_info.info.max_doc()? - commit_info.get_del_count(),
              false,
            )?)
          }
        },
      };
      // Keep each acquired reference in the cleanup list until the new directory reader takes
      // ownership.
      new_readers[i] = Some(new_reader);
    }

    let readers = new_readers
      .iter()
      .map(|reader| {
        reader
          .clone()
          .ok_or_else(|| LuceneError::illegal_state("segment reader is missing"))
      })
      .collect::<Result<Vec<_>>>()?;
    let reader =
      StandardDirectoryReader::new(directory, readers, None, infos, leaf_sorter, false, false)?;
    // Release the temporary handles only after the directory reader was constructed
    // successfully.
    new_readers.clear();
    Ok::<_, LuceneError>(reader)
  }));
  dec_ref_while_handling_exception(&new_readers);
  unwrap_caught_result!(result)
}

fn dec_ref_while_handling_exception<D>(readers: &[Option<DefaultLeafReader<D>>])
where
  D: Directory,
{
  // Suppress cleanup failures so the original open error survives.
  for reader in readers.iter().flatten() {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reader.dec_ref()));
  }
}

impl<D> BaseCompositeReader for StandardDirectoryReader<D> where D: Directory {}

impl<D> CompositeReader for StandardDirectoryReader<D>
where
  D: Directory,
{
  type LeafReader = DefaultLeafReader<D>;

  type SubReader = DefaultLeafReader<D>;

  fn get_sequential_sub_readers(&self) -> &[Self::SubReader] {
    self.base_composite_reader_base.get_sequential_sub_readers()
  }

  fn visit_leaves<F>(&self, visitor: &mut F) -> Result<()>
  where
    F: FnMut(&Self::LeafReader) -> Result<()>,
  {
    for leaf_reader in self.get_sequential_sub_readers() {
      visitor(leaf_reader)?;
    }
    Ok(())
  }

  fn to_string(&self) -> String {
    let mut buffer = String::new();
    buffer.push_str("StandardDirectoryReader");
    buffer.push('(');
    if let Some(segments_file) = self.segment_infos.get_segments_file_name() {
      buffer.push_str(&segments_file);
      buffer.push(':');
      let _ = write!(buffer, "{}", self.segment_infos.get_version());
    }
    if self.writer.is_some() {
      buffer.push_str(":nrt");
    }
    for r in self.get_sequential_sub_readers() {
      buffer.push(' ');
      buffer.push_str(&r.to_string());
    }
    buffer.push(')');
    buffer
  }
}

impl<D> IndexReader for StandardDirectoryReader<D>
where
  D: Directory,
{
  type ContextKind = CompositeReaderContextKind;

  type TermVectors = BCRTermVectorsImpl<DefaultLeafReader<D>>;

  fn term_vectors(&self) -> Result<Self::TermVectors> {
    self.base_composite_reader_base.term_vector(self)
  }

  fn max_doc(&self) -> Result<i32> {
    Ok(self.base_composite_reader_base.max_doc())
  }

  fn num_docs(&self) -> Result<i32> {
    self.base_composite_reader_base.num_docs()
  }

  type StoredFields = BCRStoredFieldsImpl<DefaultLeafReader<D>>;

  fn stored_fields(&self) -> Result<Self::StoredFields> {
    self.base_composite_reader_base.stored_fields(self)
  }

  fn do_close(&self) -> Result<()> {
    // Try to close each reader, even if one returns an error.
    let sequential_sub_readers = self.get_sequential_sub_readers();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      IOUtils::apply_to_all(
        sequential_sub_readers.iter().map(Some),
        IndexReader::dec_ref,
      )
    }));
    let dec_ref_deleter_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      match &self.writer {
        Some(writer) => match writer.dec_ref_deleter(&self.segment_infos, None) {
          // The original writer may have closed first. A later writer can reclaim files
          // that are no longer referenced.
          Err(error) if matches!(error.kind(), LuceneErrorKind::AlreadyClosed(_)) => Ok(()),
          result => result,
        },
        None => Ok(()),
      }
    }));
    IOUtils::use_or_suppress_caught_result(result, dec_ref_deleter_result)
  }

  fn notify_reader_closed_listeners(&self) -> Result<()> {
    self.cache_helper.notify_reader_closed_listeners()
  }

  type ReaderCacheHelper = CacheHelperImpl;

  fn get_reader_cache_helper(&self) -> Result<Option<Self::ReaderCacheHelper>> {
    Ok(Some(self.cache_helper.clone()))
  }

  fn doc_freq(&self, term: &Term) -> Result<i32> {
    self.base_composite_reader_base.doc_freq(term, self)
  }

  fn total_term_freq(&self, term: &Term) -> Result<i64> {
    self.base_composite_reader_base.total_term_freq(term, self)
  }

  fn get_sum_doc_freq(&self, field: &str) -> Result<i64> {
    self
      .base_composite_reader_base
      .get_sum_doc_freq(field, self)
  }

  fn get_doc_count(&self, field: &str) -> Result<i32> {
    self.base_composite_reader_base.get_doc_count(field, self)
  }

  fn get_sum_total_term_freq(&self, field: &str) -> Result<i64> {
    self
      .base_composite_reader_base
      .get_sum_total_term_freq(field, self)
  }

  fn index_base(&self) -> &IndexReaderBase {
    &self.index_base
  }
}

impl<D> Display for StandardDirectoryReader<D>
where
  D: Directory,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", CompositeReader::to_string(&self))
  }
}

impl<D> DirectoryReader for StandardDirectoryReader<D>
where
  D: Directory + 'static,
{
  type DirectoryReader = StandardDirectoryReader<D>;

  fn do_open_if_changed(&self) -> Result<Option<Self::DirectoryReader>> {
    self.do_open_if_changed_with_commit::<DummyIndexCommit<D>>(None)
  }

  fn do_open_if_changed_with_commit<IC>(
    &self,
    commit: Option<&IC>,
  ) -> Result<Option<Self::DirectoryReader>>
  where
    IC: IndexCommit<Directory = Arc<D>>,
  {
    self.ensure_open()?;
    // For writer-backed readers honor an explicit commit first. Without one, ask the
    // writer for an updated near-real-time view.
    if self.writer.is_some() {
      self.do_open_from_writer(commit)
    } else {
      self.do_open_no_writer(commit)
    }
  }

  fn do_open_if_changed_with_deletes(
    &self,
    writer: &Arc<IndexWriter<Self::Directory>>,
    apply_deletes: bool,
  ) -> Result<Option<Self::DirectoryReader>> {
    self.ensure_open()?;
    if self
      .writer
      .as_ref()
      .is_some_and(|current_writer| Arc::ptr_eq(current_writer, writer))
      && apply_deletes == self.apply_all_deletes
    {
      self.do_open_from_writer::<DummyIndexCommit<D>>(None)
    } else {
      Ok(Some(
        writer.get_reader(apply_deletes, self.write_all_deletes)?,
      ))
    }
  }

  fn get_version(&self) -> Result<i64> {
    self.ensure_open()?;
    Ok(self.segment_infos.get_version())
  }

  fn is_current(&self) -> Result<bool> {
    self.ensure_open()?;

    match &self.writer {
      Some(writer) if !writer.is_closed() => {
        writer.nrt_is_current(self.segment_infos.get_version())
      },
      _ => {
        // Read the entire latest commit to validate it before comparing versions.
        let latest = SegmentInfos::read_latest_commit(self.directory().directory.clone())?;
        let version = self.segment_infos.get_version();
        Ok(latest.get_version() == version)
      },
    }
  }

  type IndexCommit = ReaderCommit<D>;

  fn get_index_commit(&self) -> Result<Self::IndexCommit> {
    self.ensure_open()?;
    ReaderCommit::new(&self.segment_infos, self.directory().directory.clone())
  }

  type Directory = D;

  fn directory(&self) -> &DirectoryReaderBase<Self::Directory> {
    // A reopened reader may need this directory even after its original reader has closed.
    &self.directory_reader_base
  }
}
#[derive(Clone)]
pub struct CacheHelperImpl {
  cache_key: CacheKey,
  reader_closed_listeners: ReaderClosedListenerList,
}
impl CacheHelperImpl {
  fn new(index_base: &IndexReaderBase) -> Self {
    Self {
      cache_key: CacheKey::new(),
      reader_closed_listeners: Arc::new((index_base.clone(), Mutex::new(Some(Vec::new())))),
    }
  }

  fn notify_reader_closed_listeners(&self) -> Result<()> {
    let listeners = {
      let mut reader_closed_listeners = self.reader_closed_listeners.1.lock();
      reader_closed_listeners.take().unwrap_or_default()
    };
    IOUtils::apply_to_all(listeners.iter().map(Some), |listener| {
      listener.on_close(&self.cache_key)
    })
  }
}
impl CacheHelper for CacheHelperImpl {
  fn get_key(&self) -> CacheKey {
    self.cache_key.clone()
  }

  fn add_closed_listener(&self, listener: Arc<dyn ClosedListener>) -> Result<()> {
    let base = &self.reader_closed_listeners.0;
    if base.state.ref_count.load(AtomicOrdering::SeqCst) <= 0 {
      return Err(LuceneError::already_closed(
        "this IndexReader is closed".to_string(),
      ));
    }
    if base.state.closed_by_child.load(AtomicOrdering::Relaxed) {
      return Err(LuceneError::already_closed(
        "this IndexReader cannot be used anymore as one of its child readers was closed"
          .to_string(),
      ));
    }
    let mut reader_closed_listeners = self.reader_closed_listeners.1.lock();
    let Some(reader_closed_listeners) = reader_closed_listeners.as_mut() else {
      return Err(LuceneError::already_closed(
        "this IndexReader is closed".to_string(),
      ));
    };
    if !reader_closed_listeners
      .iter()
      .any(|existing| Arc::ptr_eq(existing, &listener))
    {
      reader_closed_listeners.push(listener);
    }
    Ok(())
  }
}
pub struct FindSegmentsFileImpl1<D>
where
  D: Directory,
{
  min_supported_major_version: i32,
  directory: Arc<D>,
  leaf_sorter: Option<LeafSorter<D>>,
}
impl<D> FindSegmentsFileImpl1<D>
where
  D: Directory + 'static,
{
  pub fn new(
    min_supported_major_version: i32,
    directory: Arc<D>,
    leaf_sorter: Option<LeafSorter<D>>,
  ) -> Self {
    FindSegmentsFileImpl1 {
      min_supported_major_version,
      directory,
      leaf_sorter,
    }
  }
}
impl<D> FindSegmentsFile for FindSegmentsFileImpl1<D>
where
  D: Directory + 'static,
{
  type V = StandardDirectoryReader<D>;
  type D = D;

  fn get_directory_point(&self) -> Arc<Self::D> {
    self.directory.clone()
  }

  fn do_body(&mut self, segment_file_name: &str) -> Result<Self::V> {
    if self.min_supported_major_version > LATEST.major || self.min_supported_major_version < 0 {
      return Err(LuceneError::illegal_argument(format!(
        "minSupportedMajorVersion must be positive and <= {} but was: {}",
        LATEST.major, self.min_supported_major_version
      )));
    }

    let sis = SegmentInfos::read_commit_with_file_min_version(
      self.directory.clone(),
      segment_file_name,
      self.min_supported_major_version,
    )?;

    let mut readers: Vec<Option<DefaultLeafReader<D>>> = (0..sis.size()).map(|_| None).collect();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      for i in (0..sis.size()).rev() {
        let info = sis
          .info(i)
          .ok_or_else(|| LuceneError::illegal_state("segment info is missing"))?;
        readers[i] = Some(Arc::new(SegmentReader::new(
          info,
          sis.get_index_created_version_major(),
          IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?,
        )?));
      }
      let opened_readers = readers
        .iter()
        .map(|reader| {
          reader
            .clone()
            .ok_or_else(|| LuceneError::illegal_state("segment reader is missing"))
        })
        .collect::<Result<Vec<_>>>()?;
      // Construction can fail with CorruptIndex if the total document count is too large.
      // Keep it inside the guarded operation so the acquired references are released on failure.
      let reader = StandardDirectoryReader::new(
        self.directory.clone(),
        opened_readers,
        None,
        sis,
        self.leaf_sorter.clone(),
        false,
        false,
      )?;
      readers.clear();
      Ok(reader)
    }));
    IOUtils::close_while_handling_exception_with(readers.iter().flatten(), IndexReader::dec_ref);
    unwrap_caught_result!(result)
  }
}

pub struct FindSegmentsFileImpl2<D, R = Vec<DefaultLeafReader<D>>>
where
  D: Directory,
  R: AsRef<[DefaultLeafReader<D>]>,
{
  directory: Arc<D>,
  old_readers: R,
  leaf_sorter: Option<LeafSorter<D>>,
}
impl<D, R> FindSegmentsFileImpl2<D, R>
where
  D: Directory + 'static,
  R: AsRef<[DefaultLeafReader<D>]>,
{
  pub fn new(directory: Arc<D>, old_readers: R, leaf_sorter: Option<LeafSorter<D>>) -> Self {
    FindSegmentsFileImpl2 {
      directory,
      old_readers,
      leaf_sorter,
    }
  }
}
impl<D, R> FindSegmentsFile for FindSegmentsFileImpl2<D, R>
where
  D: Directory + 'static,
  R: AsRef<[DefaultLeafReader<D>]>,
{
  type V = StandardDirectoryReader<D>;
  type D = D;

  fn get_directory_point(&self) -> Arc<Self::D> {
    self.directory.clone()
  }

  fn do_body(&mut self, segment_file_name: &str) -> Result<Self::V> {
    let infos = SegmentInfos::read_commit(self.directory.clone(), segment_file_name)?;
    do_open_if_changed(
      infos,
      self.directory.clone(),
      self.old_readers.as_ref(),
      self.leaf_sorter.clone(),
    )
  }
}
pub(crate) fn do_open_if_changed<D>(
  infos: SegmentInfos<D>,
  directory: Arc<D>,
  old_readers: &[DefaultLeafReader<D>],
  sub_readers_sorter: Option<LeafSorter<D>>,
) -> Result<StandardDirectoryReader<D>>
where
  D: Directory + 'static,
{
  open_with_leaf_sorter(directory, infos, old_readers, sub_readers_sorter)
}

pub struct ReaderCommit<D> {
  segments_file_name: String,
  files: Box<[String]>,
  dir: Arc<D>,
  generation: i64,
  user_data: HashMap<String, String>,
  segment_count: usize,
}

impl<D> Clone for ReaderCommit<D> {
  fn clone(&self) -> Self {
    Self {
      segments_file_name: self.segments_file_name.clone(),
      files: self.files.clone(),
      dir: self.dir.clone(),
      generation: self.generation,
      user_data: self.user_data.clone(),
      segment_count: self.segment_count,
    }
  }
}

impl<D> ReaderCommit<D> {
  pub(crate) fn new(infos: &SegmentInfos<D>, dir: Arc<D>) -> Result<Self> {
    let segments_file_name = infos
      .get_segments_file_name()
      .ok_or_else(|| LuceneError::illegal_state("segments file name is None"))?;
    let mut files: Vec<String> = infos.files(true)?.into_iter().collect();
    files.sort_unstable();
    let user_data = infos.get_user_data().clone();
    let generation = infos.get_generation();
    let segment_count = infos.size();

    // Snapshot the commit metadata without retaining the reader, so the commit
    // owns no reader reference that a caller would need to release.
    Ok(Self {
      segments_file_name,
      files: files.into_boxed_slice(),
      dir,
      generation,
      user_data,
      segment_count,
    })
  }
}

impl<D> Display for ReaderCommit<D> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "StandardDirectoryReader.ReaderCommit({} files={:?})",
      self.segments_file_name, self.files
    )
  }
}

impl<D> PartialEq for ReaderCommit<D>
where
  D: Directory,
{
  fn eq(&self, other: &Self) -> bool {
    is_same_commit(self, other)
  }
}

impl<D> Eq for ReaderCommit<D> where D: Directory {}

impl<D> PartialOrd for ReaderCommit<D>
where
  D: Directory,
{
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}

impl<D> Ord for ReaderCommit<D>
where
  D: Directory,
{
  fn cmp(&self, other: &Self) -> Ordering {
    cmp_commit(self, other)
  }
}

impl<D> IndexCommit for ReaderCommit<D>
where
  D: Directory,
{
  fn get_segments_file_name(&self) -> &str {
    &self.segments_file_name
  }

  fn get_file_names(&self) -> Result<&[String]> {
    Ok(&self.files)
  }

  type Directory = Arc<D>;

  fn get_directory(&self) -> Self::Directory {
    self.dir.clone()
  }

  fn delete(&self) -> Result<()> {
    Err(LuceneError::unsupported_operation(
      "This IndexCommit does not support deletions",
    ))
  }

  fn is_deleted(&self) -> bool {
    false
  }

  fn get_segment_count(&self) -> usize {
    self.segment_count
  }

  fn get_generation(&self) -> i64 {
    self.generation
  }

  fn get_user_data(&self) -> &HashMap<String, String> {
    &self.user_data
  }
}
