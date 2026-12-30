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
use crate::core::codecs::codec::Codec;
use crate::core::codecs::live_docs_format::LiveDocsFormat;
use crate::core::index::segment_info::{SegmentInfo, named_for_this_segment, renamed_segment_file};
use crate::core::store::directory::Directory;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::{StringHelper, TryIntoInt};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

/// Shares a read-only [`SegmentInfo`] and adds fields specific to each commit.
///
/// This API is experimental.
pub struct SegmentCommitInfo<D> {
  /// The segment metadata shared across commits.
  pub info: Arc<SegmentInfo<D>>,
  /// Optional ID for this commit’s version of the segment.
  id: Option<[u8; StringHelper::ID_LENGTH]>,
  /// Number of hard-deleted documents in this segment.
  del_count: i32,
  /// Number of soft-deleted documents, excluding those also hard-deleted.
  soft_del_count: i32,
  /// Generation of the hard live-document file, or `-1` if there is none.
  del_gen: i64,
  /// Starts at 1 and normally follows `del_gen` by one. A failed write
  /// advances this number so that the next attempt uses a fresh file name.
  next_write_del_gen: i64,
  /// Generation number of the FieldInfos (-1 if there are no updates).
  field_infos_gen: i64,
  /// Starts at 1 and normally follows `field_infos_gen` by one. Failed
  /// writes can leave gaps between generations.
  next_write_field_infos_gen: i64,
  /// Generation number of the DocValues (-1 if there are no updates).
  doc_values_gen: i64,
  /// Starts at 1 and normally follows `doc_values_gen` by one. Failed
  /// writes can leave gaps between generations.
  next_write_doc_values_gen: i64,
  /// DocValues update files grouped by field number.
  dv_updates_files: Option<Arc<HashMap<i32, HashSet<String>>>>,
  // TODO: Could FieldInfosFormat list its files as LiveDocsFormat::files does?
  /// FieldInfos update files for this commit.
  field_infos_files: Option<Arc<HashSet<String>>>,
  /// Cached segment size in bytes, or `-1` if unknown.
  size_in_bytes: AtomicI64,
  /// Used only in memory by `IndexWriter` to track buffered deletes.
  /// This generation is never read from or written to the directory.
  buffered_deletes_gen: i64,
}
impl<D> SegmentCommitInfo<D> {
  /// Records a shared [`SegmentInfo`] and the state specific to this commit.
  ///
  /// `del_count` counts hard deletions. `soft_del_count` excludes documents that are
  /// also hard-deleted. `del_gen`, `field_infos_gen` and `doc_values_gen` identify the
  /// live-document, field metadata and DocValues generations. A generation of `-1`
  /// means that no corresponding update file has been written. The first write
  /// uses generation one. `id` is the optional 16-byte segment commit ID.
  /// See [`StringHelper::random_id`].
  pub fn new<T>(
    info: T,
    del_count: i32,
    soft_del_count: i32,
    del_gen: i64,
    field_infos_gen: i64,
    doc_values_gen: i64,
    id: Option<[u8; StringHelper::ID_LENGTH]>,
  ) -> Self
  where
    T: Into<Arc<SegmentInfo<D>>>,
  {
    Self {
      info: info.into(),
      del_count,
      soft_del_count,
      del_gen,
      next_write_del_gen: if del_gen == -1 {
        1
      } else {
        del_gen.wrapping_add(1)
      },
      field_infos_gen,
      next_write_field_infos_gen: if field_infos_gen == -1 {
        1
      } else {
        field_infos_gen.wrapping_add(1)
      },
      doc_values_gen,
      next_write_doc_values_gen: if doc_values_gen == -1 {
        1
      } else {
        doc_values_gen.wrapping_add(1)
      },
      id,
      dv_updates_files: None,
      field_infos_files: None,
      size_in_bytes: AtomicI64::new(-1),
      buffered_deletes_gen: -1,
    }
  }
  /// Returns a reference to the per-field DocValues updates files.
  pub fn get_doc_values_updates_files(&self) -> &HashMap<i32, HashSet<String>> {
    static EMPTY: std::sync::LazyLock<HashMap<i32, HashSet<String>>> =
      std::sync::LazyLock::new(HashMap::new);
    self.dv_updates_files.as_deref().unwrap_or(&EMPTY)
  }

  /// Takes the per-field file map, cloning it only if another commit still shares it.
  pub(crate) fn take_doc_values_updates_files(&mut self) -> HashMap<i32, HashSet<String>> {
    self
      .dv_updates_files
      .take()
      .map(Arc::unwrap_or_clone)
      .unwrap_or_default()
  }

  /// Sets the DocValues update file names by field number. Borrowed maps
  /// are copied into renamed sets. Owned maps are renamed in place.
  pub fn set_doc_values_updates_files<'a>(
    &mut self,
    dv_updates_files: Cow<'a, HashMap<i32, HashSet<String>>>,
  ) {
    let old_files = self.dv_updates_files.take();
    match dv_updates_files {
      Cow::Borrowed(files) => {
        if files.is_empty() {
          return;
        }
        let mut renamed = old_files.and_then(Arc::into_inner).unwrap_or_default();
        renamed.clear();
        renamed.reserve(files.len());
        let renamed = self.dv_updates_files.insert(Arc::new(renamed));
        let renamed = Arc::make_mut(renamed);
        for (key, file_set) in files {
          // Rewrite each field's file names to use this segment's name.
          let mut renamed_set = HashSet::with_capacity(file_set.len());
          for file in file_set {
            renamed_set.insert(renamed_segment_file(&self.info.name, file));
          }
          renamed.insert(*key, renamed_set);
        }
      },
      Cow::Owned(mut files) => {
        for file_set in files.values_mut() {
          // Reuse the set when all its files already belong to this segment.
          if file_set.iter().all(|file| {
            let suffix = crate::core::index::IndexFileNames::strip_segment_name(file);
            file.len() == self.info.name.len() + suffix.len()
              && file.starts_with(self.info.name.as_ref())
          }) {
            continue;
          }
          let previous_files = std::mem::replace(file_set, HashSet::with_capacity(file_set.len()));
          for file in previous_files {
            file_set.insert(named_for_this_segment(&self.info.name, file));
          }
        }
        self.dv_updates_files = (!files.is_empty()).then(|| Arc::new(files));
      },
    }
  }
  pub(crate) fn set_imported_field_infos_files(&mut self, source: &HashSet<String>) {
    self.set_field_infos_files(std::iter::empty::<String>());
    if source.is_empty() {
      return;
    }
    let files = self.field_infos_files.get_or_insert_with(Arc::default);
    let files = Arc::make_mut(files);
    files.reserve(source.len());
    for file in source {
      files.insert(renamed_segment_file(&self.info.name, file));
    }
  }

  pub(crate) fn set_owned_field_infos_files(&mut self, files: HashSet<String>) {
    if files.iter().all(|file| {
      let suffix = crate::core::index::IndexFileNames::strip_segment_name(file);
      file.len() == self.info.name.len() + suffix.len() && file.starts_with(self.info.name.as_ref())
    }) {
      self.field_infos_files = (!files.is_empty()).then(|| Arc::new(files));
    } else {
      self.set_field_infos_files(files);
    }
  }

  /// Borrows the [`FieldInfos`](crate::core::index::field_infos::FieldInfos) file names.
  pub fn get_field_infos_files(&self) -> &HashSet<String> {
    static EMPTY: std::sync::LazyLock<HashSet<String>> = std::sync::LazyLock::new(HashSet::new);
    self.field_infos_files.as_deref().unwrap_or(&EMPTY)
  }

  /// Sets the [`FieldInfos`](crate::core::index::field_infos::FieldInfos) file names.
  pub fn set_field_infos_files<I, S>(&mut self, field_infos_files: I)
  where
    I: IntoIterator<Item = S>,
    S: AsRef<str> + Into<String>,
  {
    if let Some(current) = &mut self.field_infos_files {
      if let Some(set) = Arc::get_mut(current) {
        set.clear();
      } else {
        self.field_infos_files = None;
      }
    }
    for file in field_infos_files {
      let files = self.field_infos_files.get_or_insert_with(Arc::default);
      Arc::make_mut(files).insert(named_for_this_segment(&self.info.name, file));
    }
  }

  /// Called when we succeed in writing deletes.
  pub fn advance_del_gen(&mut self) {
    self.del_gen = self.next_write_del_gen;
    self.next_write_del_gen = self.del_gen.wrapping_add(1);
    self.generation_advanced();
  }

  /// Called if there was an error while writing deletes, so that we don't
  /// try to write to the same file more than once.
  pub fn advance_next_write_del_gen(&mut self) {
    self.next_write_del_gen = self.next_write_del_gen.wrapping_add(1);
  }

  /// Gets the `next_write_del_gen`.
  pub fn get_next_write_del_gen(&self) -> i64 {
    self.next_write_del_gen
  }

  /// Sets the `next_write_del_gen`.
  pub fn set_next_write_del_gen(&mut self, v: i64) {
    self.next_write_del_gen = v;
  }

  /// Called when we succeed in writing a new FieldInfos generation.
  pub fn advance_field_infos_gen(&mut self) {
    self.field_infos_gen = self.next_write_field_infos_gen;
    self.next_write_field_infos_gen = self.field_infos_gen.wrapping_add(1);
    self.generation_advanced();
  }

  /// Called if there was an error while writing a new generation of
  /// FieldInfos, so that we don't try to write to the same file more than
  /// once.
  pub fn advance_next_write_field_infos_gen(&mut self) {
    self.next_write_field_infos_gen = self.next_write_field_infos_gen.wrapping_add(1);
  }

  /// Gets the `next_write_field_infos_gen`.
  pub fn get_next_write_field_infos_gen(&self) -> i64 {
    self.next_write_field_infos_gen
  }

  /// Sets the `next_write_field_infos_gen`.
  pub fn set_next_write_field_infos_gen(&mut self, v: i64) {
    self.next_write_field_infos_gen = v;
  }

  /// Called when we succeed in writing a new DocValues generation.
  pub fn advance_doc_values_gen(&mut self) {
    self.doc_values_gen = self.next_write_doc_values_gen;
    self.next_write_doc_values_gen = self.doc_values_gen.wrapping_add(1);
    self.generation_advanced();
  }

  /// Called if there was an error while writing a new generation of
  /// DocValues, so that we don't try to write to the same file more than
  /// once.
  pub fn advance_next_write_doc_values_gen(&mut self) {
    self.next_write_doc_values_gen = self.next_write_doc_values_gen.wrapping_add(1);
  }

  /// Gets the `next_write_doc_values_gen`.
  pub fn get_next_write_doc_values_gen(&self) -> i64 {
    self.next_write_doc_values_gen
  }

  /// Sets the `next_write_doc_values_gen`.
  pub fn set_next_write_doc_values_gen(&mut self, v: i64) {
    self.next_write_doc_values_gen = v;
  }

  /// Returns the cached byte size or sums the lengths of the current segment files
  /// and caches the result.
  pub fn size_in_bytes(&self) -> Result<i64>
  where
    D: Directory,
  {
    let current_size = self.size_in_bytes.load(Ordering::SeqCst);
    if current_size != -1 {
      return Ok(current_size);
    }
    let mut sum = 0;
    let files = self.files_for_read()?;
    for file_name in files.iter() {
      sum += self.info.dir.file_length(file_name)?;
    }
    let v: i64 = sum.try_convert()?;
    self.size_in_bytes.store(v, Ordering::SeqCst);

    Ok(v)
  }
  pub(crate) fn has_only_base_files(&self) -> bool {
    !self.has_deletions()
      && self.get_field_infos_files().is_empty()
      && self
        .dv_updates_files
        .as_ref()
        .is_none_or(|files| files.is_empty())
  }

  pub(crate) fn files_for_read(&self) -> Result<Cow<'_, HashSet<String>>> {
    if self.has_only_base_files() {
      Ok(Cow::Borrowed(self.info.files()?))
    } else {
      Ok(Cow::Owned(self.files()?))
    }
  }

  pub(crate) fn append_files_to(&self, files: &mut HashSet<String>) -> Result<()> {
    // Start with the base files recorded in SegmentInfo.
    let info_files = self.info.files()?;
    files.reserve(info_files.len() + self.update_file_count() + usize::from(self.has_deletions()));
    files.extend(info_files.iter().cloned());
    // The codec lists live docs files separately for this deletion generation.
    // TODO: Tracking the files created for live docs, as we do for updates
    // with TrackingDirectoryWrapper::take_created_files, might let us remove
    // LiveDocsFormat::files.
    if self.has_deletions() {
      self
        .info
        .get_codec()?
        .live_docs_format()
        .files(self, files)?;
    }
    self.append_update_files(files);
    Ok(())
  }

  fn update_file_count(&self) -> usize {
    self
      .get_doc_values_updates_files()
      .values()
      .map(HashSet::len)
      .sum::<usize>()
      + self.get_field_infos_files().len()
  }

  fn append_update_files(&self, files: &mut HashSet<String>) {
    // Add each field's DocValues updates separately from the base files.
    for update_files in self.get_doc_values_updates_files().values() {
      files.extend(update_files.iter().cloned());
    }
    // FieldInfos updates have their own file set.
    files.extend(self.get_field_infos_files().iter().cloned());
  }

  /// Returns all files in use by this segment.
  pub fn files(&self) -> Result<HashSet<String>> {
    let mut files = HashSet::new();
    self.append_files_to(&mut files)?;
    Ok(files)
  }

  /// Returns the buffered deletes generation number.
  pub fn get_buffered_deletes_gen(&self) -> i64 {
    self.buffered_deletes_gen
  }

  /// Sets the buffered deletion generation while the current value is `-1`. Once set
  /// to a different value, a further assignment fails. A successful assignment also
  /// invalidates the size cache and refreshes the segment commit ID.
  pub fn set_buffered_deletes_gen(&mut self, v: i64) -> Result<()> {
    if self.buffered_deletes_gen == -1 {
      self.buffered_deletes_gen = v;
      self.generation_advanced();
      Ok(())
    } else {
      Err(LuceneError::illegal_state(
        "buffered deletes gen should only be set once",
      ))
    }
  }
  /// Returns whether this commit references a hard live-document generation.
  /// Soft deletions alone do not establish one.
  pub fn has_deletions(&self) -> bool {
    self.del_gen != -1
  }
  /// Returns whether this commit references an updated FieldInfos generation.
  pub fn has_field_updates(&self) -> bool {
    self.field_infos_gen != -1
  }

  /// Returns the next available generation number of the FieldInfos files.
  pub fn get_next_field_infos_gen(&self) -> i64 {
    self.next_write_field_infos_gen
  }

  /// Returns the generation number of the field infos file, or `-1` if there
  /// are no field updates yet.
  pub fn get_field_infos_gen(&self) -> i64 {
    self.field_infos_gen
  }

  /// Returns the next available generation number of the DocValues files.
  pub fn get_next_doc_values_gen(&self) -> i64 {
    self.next_write_doc_values_gen
  }

  /// Returns the generation number of the DocValues file or `-1` if there are
  /// no doc-values updates yet.
  pub fn get_doc_values_gen(&self) -> i64 {
    self.doc_values_gen
  }

  /// Returns the next available generation number of the live docs file.
  pub fn get_next_del_gen(&self) -> i64 {
    self.next_write_del_gen
  }

  /// Returns the live-document file generation or `-1` when no such file is recorded.
  pub fn get_del_gen(&self) -> i64 {
    self.del_gen
  }

  /// Returns the recorded hard deletion count, excluding soft-only deletions.
  pub fn get_del_count(&self) -> i32 {
    self.del_count
  }

  /// Returns the number of soft-deleted documents that have no hard deletion.
  pub fn get_soft_del_count(&self) -> i32 {
    self.soft_del_count
  }

  pub fn set_del_count(&mut self, del_count: i32) -> Result<()> {
    let max_doc = self.info.max_doc()?;
    if del_count < 0 || del_count > max_doc {
      return Err(LuceneError::illegal_argument(format!(
        "invalid delCount={del_count} (maxDoc={max_doc})"
      )));
    }

    debug_assert!(
      self.soft_del_count + del_count <= max_doc,
      "maxDoc={}, delCount={}, softDelCount={}",
      max_doc,
      del_count,
      self.soft_del_count
    );

    self.del_count = del_count;
    Ok(())
  }

  pub fn set_soft_del_count(&mut self, soft_del_count: i32) -> Result<()> {
    let max_doc = self.info.max_doc()?;
    validate_soft_del_count(self.del_count, max_doc, soft_del_count)?;
    self.soft_del_count = soft_del_count;
    Ok(())
  }
  pub fn set_soft_del_count_without_check(&mut self, soft_del_count: i32) {
    self.soft_del_count = soft_del_count;
  }

  /// Formats the segment with the supplied pending deletions added to the hard
  /// count, followed by any recorded generations, soft deletions and commit ID.
  pub fn to_string_with_pending_del_count(
    &self,
    pending_del_count: i32,
  ) -> std::result::Result<String, std::fmt::Error> {
    let mut description = String::new();
    self.write_description(&mut description, pending_del_count)?;
    Ok(description)
  }

  fn write_description(&self, output: &mut impl Write, pending_del_count: i32) -> std::fmt::Result {
    self
      .info
      .write_description(output, self.del_count + pending_del_count)?;

    if self.del_gen != -1 {
      write!(output, ":delGen={}", self.del_gen)?;
    }
    if self.field_infos_gen != -1 {
      write!(output, ":fieldInfosGen={}", self.field_infos_gen)?;
    }
    if self.doc_values_gen != -1 {
      write!(output, ":dvGen={}", self.doc_values_gen)?;
    }
    if self.soft_del_count > 0 {
      write!(output, " :softDel={}", self.soft_del_count)?;
    }
    if self.id.is_some() {
      write!(
        output,
        " :id={}",
        StringHelper::id_to_string(self.id.as_ref())
      )?;
    }
    Ok(())
  }
  /// Returns the number of deleted documents in the segment.
  /// If `include_soft_deletes` is `true`, it includes soft-deleted documents.
  pub fn get_del_count_with_soft_deletes(&self, include_soft_deletes: bool) -> i32 {
    if include_soft_deletes {
      self.get_del_count() + self.get_soft_del_count()
    } else {
      self.get_del_count()
    }
  }

  /// Invalidates the cached size and assigns a new ID after a generation advances.
  pub fn generation_advanced(&mut self) {
    self.size_in_bytes.store(-1, Ordering::SeqCst);
    self.id = Option::from(StringHelper::random_id());
  }

  /// Borrows the optional segment commit ID. Advancing the live-document, FieldInfos
  /// or DocValues generation refreshes it, as does setting the buffered deletion
  /// generation. Advancing only a retry counter leaves the ID unchanged.
  pub fn get_id(&self) -> Option<&[u8; StringHelper::ID_LENGTH]> {
    if self.id.is_none() {
      None
    } else {
      self.id.as_ref()
    }
  }
}
pub fn validate_soft_del_count(del_count: i32, max_doc: i32, soft_del_count: i32) -> Result<()> {
  if soft_del_count < 0 || soft_del_count > max_doc {
    return Err(LuceneError::illegal_argument(format!(
      "invalid softDelCount={soft_del_count} (maxDoc={max_doc})"
    )));
  }

  debug_assert!(
    del_count + soft_del_count <= max_doc,
    "maxDoc={}, delCount={}, softDelCount={}",
    max_doc,
    del_count,
    soft_del_count
  );
  Ok(())
}
/// Formats this commit without adding any pending deletions.
impl<D> std::fmt::Display for SegmentCommitInfo<D> {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    self.write_description(f, 0)
  }
}
impl<D> Clone for SegmentCommitInfo<D> {
  fn clone(&self) -> Self {
    let mut other = SegmentCommitInfo::new(
      self.info.clone(),
      self.del_count,
      self.soft_del_count,
      self.del_gen,
      self.field_infos_gen,
      self.doc_values_gen,
      self.get_id().copied(),
    );

    // A clone made between a failed write and the next successful one
    // must skip the same file names as the original.
    other.next_write_del_gen = self.next_write_del_gen;
    other.next_write_field_infos_gen = self.next_write_field_infos_gen;
    other.next_write_doc_values_gen = self.next_write_doc_values_gen;

    // Share the file collections until a change requires an independent copy.
    // The clone starts with an unknown size and an unset buffered deletion generation.
    other.dv_updates_files = self.dv_updates_files.clone();

    other.field_infos_files = self.field_infos_files.clone();

    other
  }
}
impl<D> PartialEq for SegmentCommitInfo<D> {
  fn eq(&self, other: &Self) -> bool {
    std::ptr::eq(self, other)
  }
}
