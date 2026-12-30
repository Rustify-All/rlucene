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
use crate::core::index::index_commit::{IndexCommit, cmp_commit, is_same_commit};
use crate::core::index::index_deletion_policy::IndexDeletionPolicy;
#[cfg(test)]
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer::IndexWriterDir;
use crate::core::index::segment_infos::SegmentInfos;
use crate::core::index::{CODEC_FILE_PATTERN, IndexFileNames};
use crate::core::store::directory::Directory;
use crate::core::util::IOUtils;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{
  CaughtResult, CaughtResultExt, LuceneError, LuceneErrorKind, Result,
};
use crate::core::util::file_deleter::{FileDeleter, Messenger, MsgType};
use crate::core::util::info_stream::{InfoStream, InfoStreamMT};
#[cfg(test)]
use crate::test_framework::core::util::failure_context::{
  ExecutionMethod, ExecutionOwner, ExecutionScope,
};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fmt::{Display, Formatter};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::SeqCst;

/// Tracks file references from retained commits, the latest non-commit checkpoint
/// and other users of the writer. Several commits can share the same files. A file
/// becomes eligible for deletion when its last reference is released.
///
/// [`IndexDeletionPolicy`] selects commits to retire at initialization, on new
/// commits and when the policy is revisited. The default policy,
/// [`KeepOnlyLastCommitDeletionPolicy`](crate::core::index::keep_only_last_commit_deletion_policy::KeepOnlyLastCommitDeletionPolicy),
/// keeps the newest commit. This deleter releases references for retired commits
/// and delegates physical removal to the file deleter and directory.
///
/// Hold the write lock before constructing the deleter. It reads `segments_N`
/// files directly without retrying failed reads.
pub struct IndexFileDeleter<D>
where
  D: Directory,
{
  /// Known commits in generation order after initialization. A new index can
  /// have none. The default policy retains only the newest commit, while other
  /// policies may retain several.
  commits: Vec<Arc<CommitPoint<D>>>,

  /// Files retained by the latest non-commit checkpoint, also across intervening commits.
  last_files: Option<CheckpointFiles>,

  /// Shared signal that at least one commit has been marked for deletion.
  // Each commit keeps its own deletion flag to identify the entries to remove.
  commits_to_delete: Arc<AtomicBool>,

  info_stream: InfoStreamMT,
  // Commit metadata refers to the original directory.
  directory_orig: Arc<D>,
  directory: Arc<IndexWriterDir<D>>,

  /// Whether the startup policy marked the incoming commit for deletion.
  pub(crate) starting_commit_deleted: bool,

  file_deleter: FileDeleter<D, MessengerImpl>,
}
impl<D> IndexFileDeleter<D>
where
  D: Directory,
{
  /// Finds existing commits and counts references to their files before
  /// applying the deletion policy. This lets the deleter remove unreferenced
  /// files without deleting files still needed by retained commits.
  #[allow(clippy::too_many_arguments)]
  pub fn new<P, I>(
    files: I,
    directory_orig: Arc<D>,
    directory: Arc<IndexWriterDir<D>>,
    policy: &P,
    segment_infos: &mut SegmentInfos<D>,
    info_stream: InfoStreamMT,
    initial_index_exists: bool,
    is_reader_init: bool,
  ) -> Result<Self>
  where
    P: IndexDeletionPolicy<Arc<CommitPoint<D>>>,
    I: IntoIterator<Item = String>,
  {
    // Track the incoming generation independently of the newest listed commit.
    let files = files.into_iter();
    let commits = Vec::new();
    let mut last_segment_infos: Option<SegmentInfos<D>> = None;

    let current_segments_file_opt = segment_infos.get_segments_file_name();
    if info_stream.is_enabled("IFD") {
      info_stream.message(
                "IFD",
                &format!(
                    "init: current segments file is \"{current_segments_file_opt:?}\"; deletionPolicy={policy}"
                ),
            )?;
    }

    // Use the writer directory for file operations and the original directory for commit identity.
    let file_deleter = FileDeleter::new(
      directory.clone(),
      Some(MessengerImpl::new(info_stream.clone(), false)),
    );

    let mut index_file_deleter = Self {
      commits,
      last_files: None,
      commits_to_delete: Arc::new(AtomicBool::new(false)),
      info_stream,
      directory_orig: directory_orig.clone(),
      directory,
      starting_commit_deleted: !initial_index_exists,
      file_deleter,
    };
    let mut current_commit_point = None;
    if current_segments_file_opt.is_some() {
      let current_gen = segment_infos.get_generation();
      for file in files {
        if file.ends_with("write.lock") {
          continue;
        }
        let is_segments = file.starts_with(IndexFileNames::SEGMENTS);
        if CODEC_FILE_PATTERN.is_match(&file)
          || is_segments
          || file.starts_with(IndexFileNames::PENDING_SEGMENTS)
        {
          // Register new names at zero without resetting references already acquired.
          if is_segments {
            index_file_deleter.file_deleter.init_ref_count(&file);
            // Read each segments file as a commit and retain all files it references.
            if index_file_deleter.info_stream.is_enabled("IFD") {
              index_file_deleter
                .info_stream
                .message("IFD", &format!("init: load commit \"{file}\""))?;
            }
            let sis = SegmentInfos::read_commit(directory_orig.clone(), &file)?;
            let commit_point = Arc::new(CommitPoint::new(
              index_file_deleter.commits_to_delete.clone(),
              directory_orig.clone(),
              &sis,
              None,
            )?);
            if sis.get_generation() == current_gen {
              current_commit_point = Some(Arc::clone(&commit_point));
            }
            index_file_deleter.commits.push(Arc::clone(&commit_point));
            index_file_deleter.inc_ref_files(commit_point.files.iter())?;

            if last_segment_infos
              .as_ref()
              .is_none_or(|last| sis.get_generation() > last.get_generation())
            {
              last_segment_infos = Some(sis);
            }
          } else {
            index_file_deleter.file_deleter.init_ref_count_owned(file);
          }
        }
      }
    }
    if let Some(file) = current_segments_file_opt
      && current_commit_point.is_none()
      && initial_index_exists
    {
      // A stale listing, for example on NFS, can omit the incoming commit. The
      // write lock protects it, so try opening its known file name directly.
      let sis = SegmentInfos::read_commit(directory_orig.clone(), &file);
      let sis = sis.map_err(|e| {
        if e.is_io_error() {
          let mut error = LuceneError::corrupt_index(format!(
            "unable to read current segments_N file (resource={file})"
          ));
          error.add_suppressed(e);
          error
        } else {
          e
        }
      })?;
      if index_file_deleter.info_stream.is_enabled("IFD") {
        index_file_deleter.info_stream.message(
          "IFD",
          &format!(
            "forced open of current segments file {:?}",
            segment_infos.get_segments_file_name()
          ),
        )?;
      }
      let commit_point = Arc::new(CommitPoint::new(
        index_file_deleter.commits_to_delete.clone(),
        directory_orig.clone(),
        &sis,
        None,
      )?);
      current_commit_point = Some(Arc::clone(&commit_point));
      index_file_deleter.commits.push(Arc::clone(&commit_point));
      index_file_deleter.inc_ref_files(commit_point.files.iter())?;
    }

    if is_reader_init {
      // A near-real-time reader can reference uncommitted files. Protect those
      // files before collecting abandoned ones.
      index_file_deleter.checkpoint(segment_infos, false, policy)?;
    }

    // Present commits to the deletion policy from oldest to newest.
    index_file_deleter.commits.sort_unstable();

    let pending = directory_orig.get_pending_deletions()?;
    // Include pending deletions when reserving generations. Those names may
    // still be in use even though they no longer appear in directory listings.
    let relevant_files = index_file_deleter.file_deleter.get_all_files();
    if !pending.is_empty() {
      let relevant_files = relevant_files.chain(pending.iter());
      inflate_gens(
        segment_infos,
        relevant_files,
        &index_file_deleter.info_stream,
      )?;
    } else {
      inflate_gens(
        segment_infos,
        relevant_files,
        &index_file_deleter.info_stream,
      )?;
    }

    // Only after reserving generations can we discard abandoned files. Every
    // commit file discovered above should already have a positive count.
    let unrefed = index_file_deleter.file_deleter.get_unrefed_files()?;
    for file in &unrefed {
      if file.starts_with(IndexFileNames::SEGMENTS) {
        return Err(LuceneError::illegal_state(
          "file \"{file}\" has refCount=0, which should never happen on init",
        ));
      }
      if index_file_deleter.info_stream.is_enabled("IFD") {
        index_file_deleter.info_stream.message(
          "IFD",
          &format!("init: removing unreferenced file \"{file}\""),
        )?;
      }
    }
    index_file_deleter
      .file_deleter
      .delete_owned_files_if_no_ref(unrefed)?;
    // Let the policy mark obsolete commits before releasing their references.
    policy.on_init(&index_file_deleter.commits)?;
    // Protect the incoming state even if the writer opened an older commit.
    index_file_deleter.checkpoint(segment_infos, false, policy)?;

    index_file_deleter.starting_commit_deleted = match current_commit_point {
      Some(commit) => commit.is_deleted(),
      None => false,
    };

    index_file_deleter.delete_commits()?;
    Ok(index_file_deleter)
  }
  #[cfg(test)]
  fn ensure_open(&self, index_writer: &IndexWriter<D>) -> Result<()> {
    index_writer.do_ensure_open(false)?;

    // Closing is allowed here, so the open check alone cannot rule out a tragic failure.
    let tragic_arc = index_writer.get_tragic_exception();
    let error = tragic_arc.get();
    if let Some(e) = error {
      let mut error = LuceneError::already_closed(
        "refusing to delete any files: this IndexWriter encountered an unrecoverable error",
      );
      error.add_suppressed(e.clone());
      return Err(error);
    }

    Ok(())
  }
  #[cfg(test)]
  pub(crate) fn is_closed(&self, index_writer: &IndexWriter<D>) -> Result<bool> {
    match self.ensure_open(index_writer) {
      Ok(_) => Ok(false),
      Err(e) => {
        if matches!(e.kind(), LuceneErrorKind::AlreadyClosed(_)) {
          Ok(true)
        } else {
          Err(e)
        }
      },
    }
  }
  /// Releases file references for commits marked by the policy and removes them
  /// from the ordered list. Other commits or checkpoints may still use the files.
  fn delete_commits(&mut self) -> Result<()> {
    #[cfg(test)]
    let _execution_scope = ExecutionScope::enter(
      ExecutionOwner::IndexFileDeleter,
      ExecutionMethod::DeleteCommits,
    );
    if !self.commits_to_delete.load(SeqCst) {
      return Ok(());
    }
    let mut removed = smallvec::SmallVec::<_, 2>::new();
    // Borrow the marked entries. The commits vector owns them until compaction.
    for commit in &self.commits {
      if commit.is_deleted() {
        removed.push(commit);
      }
    }

    // Continue releasing other commits after a decrement error or panic. Keep
    // the first failure and attach subsequent failures to it.
    let mut first_failure: Option<CaughtResult> = None;
    for commit in removed {
      if self.info_stream.is_enabled("IFD") {
        self.info_stream.message(
          "IFD",
          &format!(
            "deleteCommits: now decRef commit \"{}\"",
            commit.get_segments_file_name()
          ),
        )?;
      }
      let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        #[cfg(test)]
        let _execution_scope =
          ExecutionScope::enter(ExecutionOwner::IndexFileDeleter, ExecutionMethod::DecRef);
        self.file_deleter.dec_ref(commit.files.iter())
      }));
      if !matches!(&failure, Ok(Ok(()))) {
        match first_failure.as_mut() {
          Some(first_failure) => {
            first_failure.add_suppressed(failure, "panic while decrementing file references")
          },
          None => first_failure = Some(failure),
        }
      }
    }
    self.commits_to_delete.store(false, SeqCst);

    // Preserve generation order when compacting the list before reporting a failure.
    self.commits.retain(|commit| !commit.is_deleted());

    if let Some(first_failure) = first_failure {
      return IOUtils::rethrow_always(first_failure);
    }
    Ok(())
  }

  /// Rescans the entire directory during rollback. Remove unreferenced codec,
  /// commit and pending commit files, excluding the writer lock.
  pub(crate) fn refresh(&self) -> Result<()> {
    // The writer holds its inner lock across the rescan and deletion.
    let mut to_delete = HashSet::new();

    let files = self.directory.list_all()?;

    for file_name in files {
      let is_lock_file = file_name.ends_with("write.lock");
      let is_codec_match = CODEC_FILE_PATTERN.is_match(&file_name);
      let is_segments = file_name.starts_with(IndexFileNames::SEGMENTS);
      let is_pending_segments = file_name.starts_with(IndexFileNames::PENDING_SEGMENTS);

      // A pending commit file has no normal checkpoint reference. Include it
      // in this rollback scan so an interrupted commit can be cleaned up.
      if !is_lock_file
        && !self.file_deleter.exists(&file_name)
        && (is_codec_match || is_segments || is_pending_segments)
      {
        if self.info_stream.is_enabled("IFD") {
          self.info_stream.message(
            "IFD",
            &format!("refresh: removing newly created unreferenced file \"{file_name}\""),
          )?;
        }
        // No live commit or checkpoint references this file.
        to_delete.insert(file_name);
      }
    }

    self.file_deleter.delete_owned_files_if_no_ref(to_delete)
  }
  fn assert_commits_are_not_deleted(&self, commits: &[Arc<CommitPoint<D>>]) -> bool {
    for commit in commits {
      debug_assert!(
        !commit.is_deleted(),
        "Commit [{commit}] was deleted already"
      );
    }
    true
  }
  /// Runs [`IndexDeletionPolicy::on_commit`] again if there are known commits.
  /// [`IndexWriter::delete_unused_files`](crate::core::index::index_writer::IndexWriter::delete_unused_files)
  /// uses this path to reconsider commits after a policy stops protecting them.
  pub(crate) fn revisit_policy<P>(&mut self, policy: &P) -> Result<()>
  where
    P: IndexDeletionPolicy<Arc<CommitPoint<D>>>,
  {
    {
      if self.info_stream.is_enabled("IFD") {
        self.info_stream.message("IFD", "now revisitPolicy")?;
      }
    }

    if !self.commits.is_empty() {
      debug_assert!(self.assert_commits_are_not_deleted(&self.commits));
      policy.on_commit(&self.commits)?;
      self.delete_commits()?;
    }

    Ok(())
  }
  /// Records a consistent [`SegmentInfos`] state after its files have been written.
  ///
  /// A commit takes its own references, including `segments_N`, appends a commit
  /// point and runs the deletion policy. It leaves the non-commit checkpoint intact.
  ///
  /// A non-commit checkpoint acquires the new file references before releasing the
  /// previous checkpoint so files present in both stay protected. It excludes
  /// `segments_N` and does not call the policy.
  pub fn checkpoint<P>(
    &mut self,
    segment_infos: &SegmentInfos<D>,
    is_commit: bool,
    policy: &P,
  ) -> Result<()>
  where
    P: IndexDeletionPolicy<Arc<CommitPoint<D>>>,
  {
    #[cfg(test)]
    let _execution_scope = ExecutionScope::enter(
      ExecutionOwner::IndexFileDeleter,
      ExecutionMethod::Checkpoint,
    );
    // Writer operations serialize checkpoints under the inner mutex. Initialization
    // can also checkpoint the incoming state before the writer is published.
    let t0 = std::time::Instant::now();

    {
      if self.info_stream.is_enabled("IFD") {
        // TODO: Log the checkpoint details here. Elapsed time is reported below.
      }
    }
    if is_commit {
      let files = segment_infos.files(true)?;
      self.inc_ref_files(files.iter())?;
      // The commit point takes ownership of the file set just counted.
      self.commits.push(Arc::new(CommitPoint::new(
        Arc::clone(&self.commits_to_delete),
        Arc::clone(&self.directory_orig),
        segment_infos,
        Some(files),
      )?));

      debug_assert!(self.assert_commits_are_not_deleted(&self.commits));
      // Let the deletion policy choose which commits to retire.
      policy.on_commit(&self.commits)?;
      // Release the references of commits marked by the policy.
      self.delete_commits()?;
    } else {
      // A single segment with only base files can share its immutable file set.
      // Otherwise collect all files referenced by the current segment list.
      let new_files = if let [info] = segment_infos.iter()
        && info.has_only_base_files()
      {
        CheckpointFiles::Shared(Arc::clone(info.info.files_snapshot()?))
      } else {
        CheckpointFiles::Owned(segment_infos.files(false)?)
      };
      self.inc_ref_files(new_files.as_set().iter())?;
      // Release the previous non-commit checkpoint after protecting its replacement.
      let old_files = self.last_files.take();
      self.dec_ref(old_files.iter().flat_map(|files| files.as_set().iter()))?;
      drop(old_files);
      self.last_files = Some(new_files);
    }

    {
      if self.info_stream.is_enabled("IFD") {
        let elapsed_ms = t0.elapsed().as_millis();
        self
          .info_stream
          .message("IFD", &format!("{elapsed_ms} ms to checkpoint"))?;
      }
    }

    Ok(())
  }
  pub fn inc_ref_from_segment(
    &mut self,
    segment_infos: &SegmentInfos<D>,
    is_commit: bool,
  ) -> Result<()> {
    // Only a commit checkpoint also takes a reference to the segments_N file.
    let files = segment_infos.files_for_read(is_commit)?;
    self.inc_ref_files(files.iter())
  }

  pub fn inc_ref_files<I>(&mut self, files: I) -> Result<()>
  where
    I: IntoIterator,
    I::Item: AsRef<str>,
  {
    self.file_deleter.inc_ref(files)
  }

  /// Attempts all decrements and deletion of files whose counts reach zero.
  /// Reports the first failure, retaining later failures as suppressed errors.
  pub(crate) fn dec_ref<'a, I>(&mut self, files: I) -> Result<()>
  where
    I: IntoIterator<Item = &'a String>,
  {
    #[cfg(test)]
    let _execution_scope =
      ExecutionScope::enter(ExecutionOwner::IndexFileDeleter, ExecutionMethod::DecRef);
    self.file_deleter.dec_ref(files)
  }
  pub(crate) fn dec_ref_from_segment(&mut self, segment_infos: &SegmentInfos<D>) -> Result<()> {
    let files = segment_infos.files_for_read(false)?;
    self.dec_ref(files.iter())
  }
  pub fn exists(&self, file_name: &str) -> bool {
    self.file_deleter.exists(file_name)
  }
  /// Deletes candidate files with no positive reference count, including names
  /// already registered with a count of zero.
  pub(crate) fn delete_new_files<'a, I>(&self, files: I) -> Result<()>
  where
    I: IntoIterator<Item = &'a String>,
  {
    self.file_deleter.delete_files_if_no_ref(files)
  }
}
pub(crate) enum CheckpointFiles {
  Shared(Arc<HashSet<String>>),
  Owned(HashSet<String>),
}

impl CheckpointFiles {
  pub(crate) fn as_set(&self) -> &HashSet<String> {
    match self {
      Self::Shared(files) => files,
      Self::Owned(files) => files,
    }
  }
}

impl<D> Closeable for IndexFileDeleter<D>
where
  D: Directory,
{
  fn close(&mut self) -> Result<()> {
    // Release the files retained by the last non-commit checkpoint.
    if let Some(files) = self.last_files.take()
      && !files.as_set().is_empty()
    {
      self.dec_ref(files.as_set().iter())?;
    }
    Ok(())
  }
}
/// Snapshot of a commit passed to the deletion policy. Equality includes the
/// identity of the original directory and the generation. Ordering compares
/// generations and requires both commits to belong to the same directory.
pub struct CommitPoint<D> {
  pub(crate) files: Vec<String>,
  pub(crate) segments_file_name: String,
  pub(crate) deleted: AtomicBool,
  pub(crate) directory_orig: Arc<D>,
  pub(crate) generation: i64,
  pub(crate) user_data: HashMap<String, String>,
  pub(crate) segment_count: usize,
  pub(crate) commits_to_delete: Arc<AtomicBool>,
}
impl<D> CommitPoint<D>
where
  D: Directory,
{
  pub(crate) fn new(
    commits_to_delete: Arc<AtomicBool>,
    directory_orig: Arc<D>,
    segment_infos: &SegmentInfos<D>,
    referenced_files: Option<HashSet<String>>,
  ) -> Result<Self> {
    // TODO: Investigate sharing commit metadata to reduce copying. A retained
    // commit must still expose its own user data and complete set of file names.
    let user_data = segment_infos.get_user_data().clone();
    let segments_file_name = segment_infos
      .get_segments_file_name()
      .ok_or_else(|| LuceneError::illegal_state("segment_N file is none"))?;
    let generation = segment_infos.get_generation();
    let files = match referenced_files {
      Some(files) => files,
      None => segment_infos.files(true)?,
    }
    .into_iter()
    .collect();
    let segment_count = segment_infos.size();

    Ok(CommitPoint {
      files,
      segments_file_name,
      deleted: AtomicBool::new(false),
      directory_orig,
      generation,
      user_data,
      segment_count,
      commits_to_delete,
    })
  }
}

impl<D> PartialEq for CommitPoint<D>
where
  D: Directory,
{
  fn eq(&self, other: &Self) -> bool {
    is_same_commit(self, other)
  }
}

impl<D> Eq for CommitPoint<D> where D: Directory {}

impl<D> PartialOrd for CommitPoint<D>
where
  D: Directory,
{
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}

impl<D> Ord for CommitPoint<D>
where
  D: Directory,
{
  fn cmp(&self, other: &Self) -> Ordering {
    cmp_commit(self, other)
  }
}

impl<D> Display for CommitPoint<D> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "{}({})",
      std::any::type_name::<Self>(),
      self.segments_file_name
    )
  }
}

impl<D> IndexCommit for CommitPoint<D>
where
  D: Directory,
{
  fn get_segments_file_name(&self) -> &str {
    &self.segments_file_name
  }

  fn get_file_names(&self) -> Result<&[String]> {
    Ok(self.files.as_slice())
  }

  type Directory = Arc<D>;

  fn get_directory(&self) -> Self::Directory {
    self.directory_orig.clone()
  }

  /// Marks this commit once and signals the deleter. The policy callback does
  /// not release any files directly.
  fn delete(&self) -> Result<()> {
    if !self.deleted.swap(true, SeqCst) {
      self
        .commits_to_delete
        .store(true, std::sync::atomic::Ordering::SeqCst);
    }
    Ok(())
  }

  fn is_deleted(&self) -> bool {
    self.deleted.load(SeqCst)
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

pub(crate) struct MessengerImpl {
  info_stream: InfoStreamMT,
  /// Include reference count changes in diagnostics when the information stream is enabled.
  verbose_ref_counts: bool,
}
impl MessengerImpl {
  pub(crate) fn new(info_stream: InfoStreamMT, verbose_ref_counts: bool) -> Self {
    MessengerImpl {
      info_stream,
      verbose_ref_counts,
    }
  }
}
impl Messenger for MessengerImpl {
  fn accept(&self, msg_type: MsgType, msg: &str) -> Result<()> {
    if msg_type == MsgType::Ref && !self.verbose_ref_counts {
      return Ok(());
    }
    if self.info_stream.is_enabled("IFD") {
      self.info_stream.message("IFD", msg)?;
    }
    Ok(())
  }

  fn accept_formatted(&self, msg_type: MsgType, msg: std::fmt::Arguments<'_>) -> Result<()> {
    if msg_type == MsgType::Ref && !self.verbose_ref_counts {
      return Ok(());
    }
    if self.info_stream.is_enabled("IFD") {
      self.info_stream.message("IFD", &msg.to_string())?;
    }
    Ok(())
  }
}

use crate::core::index::index_writer::WRITE_LOCK_NAME;
use crate::core::index::segment_infos::generation_from_segments_file_name;

/// Reserves names seen in the directory, including files left by an interrupted
/// write. Advance the segment counter and per-segment update generations past
/// observed values. The commit generation itself is incremented at write time.
pub(crate) fn inflate_gens<'a, D, I>(
  infos: &mut SegmentInfos<D>,
  files: I,
  info_stream: &InfoStreamMT,
) -> Result<()>
where
  I: IntoIterator<Item = &'a String>,
{
  let mut max_segment_gen = i64::MIN;
  let mut max_segment_name = i64::MIN;
  // A codec cannot identify the kind of update from the file name here.
  // Track the highest generation across live documents, field metadata
  // and doc values together. A doc values update may therefore skip ahead
  // to the generation after a live documents file.
  let mut max_per_segment_gen = HashMap::with_capacity(infos.size());

  for file_name in files {
    if file_name == WRITE_LOCK_NAME {
      continue;
    } else if file_name.starts_with(IndexFileNames::SEGMENTS) {
      let v = generation_from_segments_file_name(file_name);
      match v {
        Ok(gen_) => {
          max_segment_gen = max_segment_gen.max(gen_);
        },
        Err(e) => {
          // The prefix check also accepts unrelated names. Ignore invalid numbers
          // but propagate other errors.
          if !matches!(e.kind(), LuceneErrorKind::NumberFormat(_)) {
            return Err(e);
          }
        },
      }
    } else if file_name.starts_with(IndexFileNames::PENDING_SEGMENTS) {
      let v = generation_from_segments_file_name(&file_name[8..]);
      match v {
        Ok(gen_) => {
          max_segment_gen = max_segment_gen.max(gen_);
        },
        Err(e) => {
          // A pending prefix alone does not guarantee a numeric generation.
          if !matches!(e.kind(), LuceneErrorKind::NumberFormat(_)) {
            return Err(e);
          }
        },
      }
    } else {
      let segment_name = IndexFileNames::parse_segment_name(file_name);
      debug_assert!(segment_name.starts_with('_'), "wtf? file={file_name}");
      let is_temp_file = if file_name.is_ascii() {
        file_name
          .get(file_name.len().saturating_sub(4)..)
          .is_some_and(|suffix| suffix.eq_ignore_ascii_case(".tmp"))
      } else {
        file_name.to_lowercase().ends_with(".tmp")
      };
      if is_temp_file {
        // Temporary files reserve neither segment numbers nor update generations here.
        continue;
      }
      max_segment_name = max_segment_name.max(i64::from_str_radix(&segment_name[1..], 36)?);

      let mut cur_gen = *max_per_segment_gen.get(segment_name).unwrap_or(&0i64);

      let v = IndexFileNames::parse_generation(file_name);
      match v {
        Ok(gen_) => {
          cur_gen = cur_gen.max(gen_);
        },
        Err(e) => {
          // A codec-like name can have a nonnumeric generation. Ignore that parse
          // failure and propagate errors of other kinds.
          if !matches!(e.kind(), LuceneErrorKind::NumberFormat(_)) {
            return Err(e);
          }
        },
      }
      max_per_segment_gen.insert(segment_name, cur_gen);
    }
  }

  // Keep the highest commit generation as the base for the next increment.
  let next_gen = infos.get_generation().max(max_segment_gen);
  infos.set_next_write_generation(next_gen)?;

  let desired = 1 + max_segment_name;
  if infos.counter < desired {
    if info_stream.is_enabled("IFD") {
      info_stream.message(
        "IFD",
        &format!(
          "init: inflate infos.counter to {} vs current={}",
          desired, infos.counter
        ),
      )?;
    }
    infos.counter = desired;
  }
  for info in infos.iter_mut() {
    let gen_long = *max_per_segment_gen
      .get(info.info.name.as_ref())
      .ok_or_else(|| {
        LuceneError::illegal_state(format!(
          "missing maximum generation for segment {}",
          info.info.name
        ))
      })?;

    let next_del = info.get_next_write_del_gen();
    if next_del < gen_long + 1 {
      if info_stream.is_enabled("IFD") {
        info_stream.message(
          "IFD",
          &format!(
            "init: seg={} set nextWriteDelGen={} vs current={}",
            info.info.name,
            gen_long + 1,
            next_del
          ),
        )?;
      }
      info.set_next_write_del_gen(gen_long + 1);
    }

    let next_fi = info.get_next_write_field_infos_gen();
    if next_fi < gen_long + 1 {
      if info_stream.is_enabled("IFD") {
        info_stream.message(
          "IFD",
          &format!(
            "init: seg={} set nextWriteFieldInfosGen={} vs current={}",
            info.info.name,
            gen_long + 1,
            next_fi
          ),
        )?;
      }
      info.set_next_write_field_infos_gen(gen_long + 1);
    }

    let next_dv = info.get_next_write_doc_values_gen();
    if next_dv < gen_long + 1 {
      if info_stream.is_enabled("IFD") {
        info_stream.message(
          "IFD",
          &format!(
            "init: seg={} set nextWriteDocValuesGen={} vs current={}",
            info.info.name,
            gen_long + 1,
            next_dv
          ),
        )?;
      }
      info.set_next_write_doc_values_gen(gen_long + 1);
    }
  }
  Ok(())
}
