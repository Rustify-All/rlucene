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
use crate::core::index::IndexFileNames;
use crate::core::index::base_composite_reader::BaseCompositeReader;
use crate::core::index::composite_reader::CompositeReader;
use crate::core::index::dummy::dummy_index_commit::DummyIndexCommit;
use crate::core::index::index_commit::IndexCommit;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::segment_infos::{SegmentInfos, generation_from_segments_file_name};
use crate::core::store::directory::Directory;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use std::sync::Arc;

use crate::core::index::live_index_writer_config::LeafSorter;
use crate::core::index::standard_directory_reader::{ReaderCommit, StandardDirectoryReader};
/// [`DirectoryReader`] is an implementation of [`CompositeReader`] that can read indexes
/// from a [`Directory`].
///
/// Open a committed index with [`open`], or use [`open_from_writer`] for a
/// near-real-time view of a writer's changes.
///
/// For efficiency, in this API documents are often referred to via *document numbers*,
/// non-negative integers that uniquely identify documents within the index.
/// These document numbers are ephemeral — they may change as documents are added to or
/// deleted from an index. Clients should therefore **not rely** on a document having the
/// same number between sessions.
///
/// ## Thread Safety
///
/// Multiple threads can call shared methods concurrently when the concrete
/// reader is `Sync`. If operations need additional coordination, use a
/// separate application lock and keep it independent of reader internals.
pub trait DirectoryReader:
  BaseCompositeReader<SubReader = <Self as CompositeReader>::LeafReader>
{
  type DirectoryReader: DirectoryReader;
  type Directory: Directory;
  // A reopened reader may still need the original directory after the original reader closes.
  /// Borrows the base that holds a shared handle to the index directory.
  fn directory(&self) -> &DirectoryReaderBase<Self::Directory>;
  /// Reopens this reader if its view has changed. Returns `Ok(Some(reader))` with
  /// the new reader or `Ok(None)` if the current view can be reused. Readers that
  /// cannot reopen should return `Ok(None)` and report [`Self::is_current`] as true.
  /// I/O failures are propagated.
  fn do_open_if_changed(&self) -> Result<Option<Self::DirectoryReader>>;
  /// Reopens at the requested [`IndexCommit`], or checks for changes normally when
  /// `commit` is `None`. Returns the new reader or `Ok(None)` when no replacement is
  /// needed. Implementations that cannot open a specific commit should return an
  /// [`unsupported_operation`](crate::core::util::error::lucene_error::LuceneError::unsupported_operation)
  /// error. I/O failures are propagated.
  fn do_open_if_changed_with_commit<IC>(
    &self,
    commit: Option<&IC>,
  ) -> Result<Option<Self::DirectoryReader>>
  where
    IC: IndexCommit<Directory = Arc<Self::Directory>>;
  /// Requests a near-real-time view of `writer` with the given delete policy.
  /// Returns a new reader or `Ok(None)` when no replacement is needed. Implementations
  /// that cannot reopen from a writer should return an
  /// [`unsupported_operation`](crate::core::util::error::lucene_error::LuceneError::unsupported_operation)
  /// error. I/O failures are propagated.
  fn do_open_if_changed_with_deletes(
    &self,
    writer: &Arc<IndexWriter<Self::Directory>>,
    apply_deletes: bool,
  ) -> Result<Option<Self::DirectoryReader>>;
  /// Returns the segment metadata version captured when this reader opened.
  /// A near-real-time view can include changes that have not been committed.
  fn get_version(&self) -> Result<i64>;
  /// Checks whether this reader still reflects the current index. The standard reader
  /// compares its version with the latest commit when opened from a directory or when
  /// its writer has closed. With an open writer it also checks for pending documents,
  /// buffered updates and doc values changes. A merge alone can make a reader stale.
  ///
  /// Use [`open_if_changed`] to request a new view. Reading the latest commit may
  /// fail if its files are unreadable.
  fn is_current(&self) -> Result<bool>;
  type IndexCommit: IndexCommit;
  /// Returns the [`IndexCommit`] associated with this reader's segment metadata.
  fn get_index_commit(&self) -> Result<Self::IndexCommit>;
}

/// Opens the latest committed index in `directory`. Propagates failures to locate
/// or read the commit or its segments.
pub fn open<D>(directory: Arc<D>) -> Result<StandardDirectoryReader<D>>
where
  D: Directory + 'static,
{
  StandardDirectoryReader::open::<DummyIndexCommit<D>>(directory, None, None)
}

/// Opens the latest commit with an optional comparator for ordering leaves. The
/// comparator determines the order in which document ID ranges are assigned to
/// segments. For frequently used sorts such as descending timestamp, visiting the
/// most promising leaves first can help collectors terminate early. Opening can
/// fail on I/O or comparison errors.
pub fn open_with_sorter<D>(
  directory: Arc<D>,
  leaf_sorter: Option<LeafSorter<D>>,
) -> Result<StandardDirectoryReader<D>>
where
  D: Directory + 'static,
{
  StandardDirectoryReader::open::<DummyIndexCommit<D>>(directory, None, leaf_sorter)
}
/// Opens a near-real-time reader on `writer`, applying buffered deletes without
/// requiring them all to be written to disk. Propagates errors such as index
/// corruption or I/O failures. See [`open_with_writer_deletes`] for other policies.
pub fn open_from_writer<D>(writer: &Arc<IndexWriter<D>>) -> Result<StandardDirectoryReader<D>>
where
  D: Directory + 'static,
{
  open_with_writer_deletes(writer, true, false)
}

/// Opens a near-real-time view of [`IndexWriter`] with explicit delete handling.
///
/// Set `apply_all_deletes` to apply all buffered deletes before returning the reader.
/// Leaving it false can save work when the application tolerates seeing documents
/// whose deletes are still pending. Set `write_all_deletes` to write deletions to
/// index files instead of carrying them in memory. Writing all deletes requires
/// `apply_all_deletes` to be true, otherwise the writer returns an argument error.
///
/// This API is experimental. See [`open_from_writer`] for the default policy.
pub fn open_with_writer_deletes<D>(
  writer: &Arc<IndexWriter<D>>,
  apply_all_deletes: bool,
  write_all_deletes: bool,
) -> Result<StandardDirectoryReader<D>>
where
  D: Directory + 'static,
{
  writer.get_reader(apply_all_deletes, write_all_deletes)
}

/// Opens the specified [`IndexCommit`] in its own directory. I/O failures are propagated.
pub fn open_from_commit<D, IC>(commit: &IC) -> Result<StandardDirectoryReader<D>>
where
  D: Directory + 'static,
  IC: IndexCommit<Directory = Arc<D>>,
{
  StandardDirectoryReader::open(commit.get_directory(), Some(commit), None)
}

/// Opens `commit` using the requested minimum major version for index creation.
/// The minimum must be between zero and the current major version, inclusive.
/// A lower minimum can admit indexes older than the preceding major release,
/// but the commit format must still be readable and every codec must be available.
/// This reader accepts segments file format versions `VERSION_74` through
/// `VERSION_CURRENT`. Semantic compatibility with older indexes is best effort.
///
/// The optional `leaf_sorter` orders the leaf readers as in [`open_with_sorter`].
/// For example, ordering leaves by descending timestamp may enable earlier
/// termination for queries sorted that way. Version, format and I/O errors are
/// propagated.
pub fn open_with_version<D, IC>(
  commit: &IC,
  min_supported_major_version: i32,
  leaf_sorter: Option<LeafSorter<D>>,
) -> Result<StandardDirectoryReader<D>>
where
  D: Directory + 'static,
  IC: IndexCommit<Directory = Arc<D>>,
{
  StandardDirectoryReader::open_with_version(
    commit.get_directory(),
    min_supported_major_version,
    Some(commit),
    leaf_sorter,
  )
}

/// Returns a new reader when the index view has changed, or `Ok(None)` if the current
/// view can be reused. The new reader can share unchanged leaves and other resources
/// with `old_reader`. A near-real-time reader checks its writer for a new view.
///
/// This call leaves `old_reader` open. The caller must eventually close both the
/// original and any returned reader. Corruption and I/O failures are propagated.
pub fn open_if_changed<DR>(old_reader: &DR) -> Result<Option<DR::DirectoryReader>>
where
  DR: DirectoryReader,
{
  old_reader.do_open_if_changed()
}

/// Requests a view at `commit`, or a normal refresh when `commit` is `None`. A standard
/// reader opened on the same commit can return `Ok(None)`. A writer-backed reader
/// opens an explicit commit as a separate view. Directory and I/O errors propagate.
pub fn open_if_changed_with_commit<DR, IC>(
  old_reader: &DR,
  commit: Option<&IC>,
) -> Result<Option<DR::DirectoryReader>>
where
  DR: DirectoryReader,
  IC: IndexCommit<Directory = Arc<DR::Directory>>,
{
  old_reader.do_open_if_changed_with_commit(commit)
}

/// Requests a near-real-time view of [`IndexWriter`], including uncommitted changes
/// and applying buffered deletes. Returns `Ok(None)` when the old view can be reused.
/// There is no need to commit or close the writer first.
///
/// Opening a writer view enables reader pooling for operations such as merges and
/// deletes. This can consume additional memory, file descriptors and CPU time.
/// Existing readers remain usable after the writer closes, but reopening through
/// that writer can fail with an already-closed error. I/O failures propagate.
///
/// This API is experimental.
pub fn open_if_changed_with_writer<DR>(
  old_reader: &DR,
  writer: &Arc<IndexWriter<DR::Directory>>,
) -> Result<Option<DR::DirectoryReader>>
where
  DR: DirectoryReader,
{
  open_if_changed_with_writer_deletes(old_reader, writer, true)
}

/// Requests a near-real-time view with the given delete policy. Applying all deletes
/// can be costly. Passing `false` allows some deleted documents to remain visible
/// until their buffered deletes are applied.
///
/// A standard reader can return `Ok(None)` for the same writer and delete policy.
/// Changing either requests a new view, even if the index version has not changed.
/// The reader keeps its write-all-deletes setting, which requires `apply_all_deletes`
/// to be true when enabled. Writer and I/O errors are propagated.
///
/// This API is experimental.
pub fn open_if_changed_with_writer_deletes<DR>(
  old_reader: &DR,
  writer: &Arc<IndexWriter<DR::Directory>>,
  apply_all_deletes: bool,
) -> Result<Option<DR::DirectoryReader>>
where
  DR: DirectoryReader,
{
  old_reader.do_open_if_changed_with_deletes(writer, apply_all_deletes)
}

/// Lists commit points from oldest to newest. The default
/// [`KeepOnlyLastCommitDeletionPolicy`](crate::core::index::keep_only_last_commit_deletion_policy::KeepOnlyLastCommitDeletionPolicy)
/// normally leaves one commit. A custom [`IndexDeletionPolicy`](crate::core::index::index_deletion_policy::IndexDeletionPolicy)
/// can retain more. Use [`open_from_commit`] to open a particular result.
///
/// At least one commit is required or the reader reports an index-not-found error.
/// A concurrent commit may or may not appear in the returned list.
pub fn list_commits<D>(dir: Arc<D>) -> Result<Vec<ReaderCommit<D>>>
where
  D: Directory,
{
  let files = dir.list_all()?;

  let latest = SegmentInfos::read_latest_commit(dir.clone())?;
  let current_gen = latest.get_generation();

  let commit_capacity = 1
    + files
      .iter()
      .filter(|file_name| file_name.starts_with(IndexFileNames::SEGMENTS))
      .count();
  let mut commits = Vec::with_capacity(commit_capacity);

  commits.push(ReaderCommit::new(&latest, dir.clone())?);

  for file_name in files {
    if file_name.starts_with(IndexFileNames::SEGMENTS)
      && generation_from_segments_file_name(&file_name)? < current_gen
    {
      // Propagate errors from a corrupt segments file. Only a file that disappeared after
      // listing can be skipped.
      let sis = match SegmentInfos::read_commit(dir.clone(), &file_name) {
        Ok(sis) => Some(sis),
        Err(error) => match error.kind() {
          LuceneErrorKind::Io { source, .. } | LuceneErrorKind::IoWithPath { source, .. }
            if source.kind() == std::io::ErrorKind::NotFound =>
          {
            // LUCENE-948: A stale directory listing, for example on NFS, can still include a
            // commit that another writer has removed.
            None
          },
          _ => return Err(error),
        },
      };

      if let Some(sis) = sis {
        commits.push(ReaderCommit::new(&sis, dir.clone())?);
      }
    }
  }

  // Return commit points in ascending generation order regardless of directory listing order.
  commits.sort();

  Ok(commits)
}
/// Returns `Ok(true)` if the directory listing contains a name beginning with
/// `segments_`. This conservative test does not open or validate the commit.
/// An incomplete or corrupt index can therefore give a positive result. Returns
/// `Ok(false)` if there is no matching name and propagates directory listing errors.
pub fn index_exists<D>(directory: &D) -> Result<bool>
where
  D: Directory,
{
  // Err on the side of preserving a possible index (LUCENE-2812, LUCENE-2727,
  // LUCENE-4738). Probing readability could mistake an access failure or exhausted
  // file descriptors for an absent index, putting existing data at risk when a
  // writer opens it. Leave validation of matching files to the reader or writer.
  let files = directory.list_all()?; // returns Vec<String>

  for file in files {
    if file
      .strip_prefix(IndexFileNames::SEGMENTS)
      .is_some_and(|suffix| suffix.starts_with('_'))
    {
      return Ok(true);
    }
  }
  Ok(false)
}
pub struct DirectoryReaderBase<D> {
  /// Shared handle to the index directory.
  pub directory: Arc<D>,
}
impl<D> DirectoryReaderBase<D> {
  /// Stores a shared handle to the directory backing this reader.
  pub fn new(directory: Arc<D>) -> Self {
    Self { directory }
  }
}

impl<T> BaseCompositeReader for &T where T: DirectoryReader {}

impl<T> DirectoryReader for &T
where
  T: DirectoryReader,
{
  type DirectoryReader = T::DirectoryReader;
  type Directory = T::Directory;

  fn directory(&self) -> &DirectoryReaderBase<Self::Directory> {
    (**self).directory()
  }

  fn do_open_if_changed(&self) -> Result<Option<Self::DirectoryReader>> {
    (**self).do_open_if_changed()
  }

  fn do_open_if_changed_with_commit<IC>(
    &self,
    commit: Option<&IC>,
  ) -> Result<Option<Self::DirectoryReader>>
  where
    IC: IndexCommit<Directory = Arc<Self::Directory>>,
  {
    (**self).do_open_if_changed_with_commit(commit)
  }

  fn do_open_if_changed_with_deletes(
    &self,
    writer: &Arc<IndexWriter<Self::Directory>>,
    apply_deletes: bool,
  ) -> Result<Option<Self::DirectoryReader>> {
    (**self).do_open_if_changed_with_deletes(writer, apply_deletes)
  }

  fn get_version(&self) -> Result<i64> {
    (**self).get_version()
  }

  fn is_current(&self) -> Result<bool> {
    (**self).is_current()
  }

  type IndexCommit = T::IndexCommit;

  fn get_index_commit(&self) -> Result<Self::IndexCommit> {
    (**self).get_index_commit()
  }
}

impl<T> BaseCompositeReader for Arc<T> where T: DirectoryReader {}

impl<T> DirectoryReader for Arc<T>
where
  T: DirectoryReader,
{
  type DirectoryReader = T::DirectoryReader;
  type Directory = T::Directory;

  fn directory(&self) -> &DirectoryReaderBase<Self::Directory> {
    (**self).directory()
  }

  fn do_open_if_changed(&self) -> Result<Option<Self::DirectoryReader>> {
    (**self).do_open_if_changed()
  }

  fn do_open_if_changed_with_commit<IC>(
    &self,
    commit: Option<&IC>,
  ) -> Result<Option<Self::DirectoryReader>>
  where
    IC: IndexCommit<Directory = Arc<Self::Directory>>,
  {
    (**self).do_open_if_changed_with_commit(commit)
  }

  fn do_open_if_changed_with_deletes(
    &self,
    writer: &Arc<IndexWriter<Self::Directory>>,
    apply_deletes: bool,
  ) -> Result<Option<Self::DirectoryReader>> {
    (**self).do_open_if_changed_with_deletes(writer, apply_deletes)
  }

  fn get_version(&self) -> Result<i64> {
    (**self).get_version()
  }

  fn is_current(&self) -> Result<bool> {
    (**self).is_current()
  }

  type IndexCommit = T::IndexCommit;

  fn get_index_commit(&self) -> Result<Self::IndexCommit> {
    (**self).get_index_commit()
  }
}
