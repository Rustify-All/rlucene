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
use crate::core::analysis::analyzer::AnalyzerEnum;
use crate::core::analysis::standard::standard_analyzer::StandardAnalyzer;
use crate::core::codecs::Codecs;
use crate::core::index::flush_policy::FlushPolicyEnum;
use crate::core::index::index_deletion_policy::IndexDeletionPolicyEnum;
use crate::core::index::index_writer::IndexReaderWarmerEnum;
use crate::core::index::index_writer_event_listener::IndexWriterEventListenerEnum;
use crate::core::index::live_index_writer_config::{
  LeafSorter, LiveIndexWriterConfig, LiveIndexWriterConfigBase,
};
use crate::core::index::merge_policy::MergePolicyEnum;
use crate::core::index::merge_scheduler::MergeSchedulerEnum;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::SortFiledBase;
use crate::core::store::directory::Directory;
use crate::core::util::LATEST;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::info_stream::InfoStreamMT;
use std::collections::HashSet;
use std::fmt::{Display, Formatter};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// Holds all configuration that is used to create an [`IndexWriter`](crate::core::index::index_writer::IndexWriter).
///
/// [`IndexWriter::new`](crate::core::index::index_writer::IndexWriter::new)
/// takes ownership of the configuration. To adjust settings that can change
/// while writing, use the [`LiveIndexWriterConfig`] borrowed from
/// [`IndexWriter::get_config`](crate::core::index::index_writer::IndexWriter::get_config).
///
/// Norm computation is selected per write operation with methods such as
/// [`IndexWriter::add_document_with_similarity`](crate::core::index::index_writer::IndexWriter::add_document_with_similarity).
/// The default write methods use the shared BM25 similarity.
///
/// Setters return `&mut Self` or `Result<&mut Self>` so calls can be chained.
pub struct IndexWriterConfig<D>
where
  D: Directory,
{
  pub(crate) base: LiveIndexWriterConfigBase<D>,
}

impl<D> IndexWriterConfig<D>
where
  D: Directory,
{
  /// Creates a configuration with [`StandardAnalyzer`] and
  /// [`TieredMergePolicy`](crate::core::index::tiered_merge_policy::TieredMergePolicy).
  /// Tiered merging can select noncontiguous segments and change relative document
  /// order. Consider a log merge policy if merges must select adjacent segments.
  pub fn new() -> Result<Self> {
    Self::with_analyzer(StandardAnalyzer::new())
  }

  /// Creates a configuration with the supplied analyzer and the same tiered
  /// merge policy as [`Self::new`]. It can select noncontiguous segments.
  /// A log merge policy restricts selection to adjacent segments.
  pub fn with_analyzer<T>(analyzer: T) -> Result<Self>
  where
    T: Into<AnalyzerEnum>,
  {
    Ok(Self {
      base: LiveIndexWriterConfigBase::with_analyzer(analyzer)?,
    })
  }

  /// Sets the RAM budget in MiB for automatic flushing. The default policy counts
  /// queued deletes as well as active indexing buffers.
  pub fn set_ram_buffer_size_mb(&mut self, ram_buffer_size_mb: f64) -> &mut Self {
    LiveIndexWriterConfig::set_ram_buffer_size_mb(&self.base, ram_buffer_size_mb);
    self
  }

  /// Sets the per-thread document limit for automatic flushing. The default is
  /// [`DISABLE_AUTO_FLUSH`] for this trigger.
  pub fn set_max_buffered_docs(&mut self, max_buffered_docs: i32) -> &mut Self {
    LiveIndexWriterConfig::set_max_buffered_docs(&self.base, max_buffered_docs);
    self
  }

  /// Sets whether newly flushed segments use compound files. The merge policy
  /// decides the layout for merged segments.
  pub fn set_use_compound_file(&mut self, use_compound_file: bool) -> &mut Self {
    LiveIndexWriterConfig::set_use_compound_file(&self.base, use_compound_file);
    self
  }

  /// Sets the policy that selects segments to merge.
  pub fn set_merge_policy<T>(&mut self, merge_policy: T) -> &mut Self
  where
    T: Into<MergePolicyEnum<D>>,
  {
    LiveIndexWriterConfig::set_merge_policy(&self.base, merge_policy);
    self
  }

  /// Selects the policy that marks per-thread writers for flushing and requests
  /// application of buffered deletes.
  pub fn set_flush_policy<T>(&mut self, flush_policy: T) -> &mut Self
  where
    T: Into<FlushPolicyEnum>,
  {
    self.base.set_flush_policy(flush_policy);
    self
  }

  /// Sets the stream used for debugging messages.
  pub fn set_info_stream<T>(&mut self, info_stream: T) -> &mut Self
  where
    T: Into<InfoStreamMT>,
  {
    self.base.set_info_stream(info_stream);
    self
  }

  /// Controls [`IndexWriter::close`](crate::core::index::index_writer::IndexWriter::close).
  /// The default, `true`, commits pending changes before shutdown. With `false`,
  /// close rolls back uncommitted changes.
  pub fn set_commit_on_close(&mut self, commit_on_close: bool) -> &mut Self {
    self.base.commit_on_close = commit_on_close;
    self
  }

  /// Sets the wait in milliseconds for selected merges during commit preparation
  /// and near-real-time reader creation. A nonpositive value skips this optional
  /// merge work. When the wait expires, the snapshot uses outputs collected so far.
  /// Later completions can still update the live index.
  ///
  /// The wait starts after scheduling. A serial scheduler runs its merges inline,
  /// so this setting does not bound the total time spent in the call.
  pub fn set_max_full_flush_merge_wait_millis(
    &mut self,
    max_full_flush_merge_wait_millis: i64,
  ) -> &mut Self {
    self
      .base
      .max_full_flush_merge_wait_millis
      .store(max_full_flush_merge_wait_millis, Ordering::SeqCst);
    self
  }

  /// Set the [`Codec`](crate::core::codecs::Codec).
  ///
  /// Only takes effect when [`IndexWriter`](crate::core::index::index_writer::IndexWriter) is first created.
  pub fn set_codec<T>(&mut self, codec: T) -> &mut Self
  where
    T: Into<Codecs>,
  {
    self.base.codec = codec.into();
    self
  }

  /// Specifies [`OpenMode`] of the index.
  ///
  /// Only takes effect when IndexWriter is first created.
  pub fn set_open_mode(&mut self, open_mode: OpenMode) -> &mut Self {
    self.base.open_mode = open_mode;
    self
  }

  /// Sets the creation major version for a new index. Accepts the current major
  /// version (the default) or the preceding one. Appending preserves the existing
  /// index creation version. Importing indexes requires matching creation versions.
  /// Choosing an earlier version affects future compatibility.
  ///
  /// # Errors
  ///
  /// Returns an error if the requested major version is outside the supported range.
  pub fn set_index_created_version_major(
    &mut self,
    index_created_version_major: i32,
  ) -> Result<&mut Self> {
    if index_created_version_major > LATEST.major {
      return Err(LuceneError::illegal_argument(format!(
        "indexCreatedVersionMajor may not be in the future: current major version is {}, but got: {}",
        LATEST.major, index_created_version_major
      )));
    }

    if index_created_version_major < LATEST.major - 1 {
      return Err(LuceneError::illegal_argument(format!(
        "indexCreatedVersionMajor may not be less than the minimum supported version: {}, but got: {}",
        LATEST.major - 1,
        index_created_version_major
      )));
    }

    self.base.created_version_major = index_created_version_major;
    Ok(self)
  }

  /// Selects the commit retention policy when creating the writer. The default
  /// retains only the newest commit. Keeping older snapshots for a grace period
  /// can give readers time to refresh on filesystems without deletion on last
  /// close. Actual file removal depends on the remaining references.
  pub fn set_index_deletion_policy<T>(&mut self, deletion_policy: T) -> &mut Self
  where
    T: Into<IndexDeletionPolicyEnum<D>>,
  {
    self.base.index_deletion_policy = deletion_policy.into();
    self
  }

  /// Sets the [`Sort`] for flushed and merged segments. Every field must supply
  /// an index sorter. The configuration records the named sort fields for update
  /// validation after all sorters have been checked.
  pub fn set_index_sort<T>(&mut self, sort: T) -> Result<&mut Self>
  where
    T: Into<Arc<Sort>>,
  {
    let sort = sort.into();
    for sort_field in sort.get_sort() {
      if sort_field.get_index_sorter()?.is_none() {
        return Err(LuceneError::illegal_argument(format!(
          "Cannot sort index with sort field {}",
          sort_field
        )));
      }
    }
    let index_sort_fields: HashSet<String> = sort
      .get_sort()
      .iter()
      .filter_map(|f| f.get_field())
      .map(str::to_string)
      .collect();
    self.base.index_sort_fields = index_sort_fields;
    self.base.index_sort = Some(sort);
    Ok(self)
  }

  /// Expert: sets the merge scheduler used by this writer.
  ///
  /// Only takes effect when [`IndexWriter`](crate::core::index::index_writer::IndexWriter) is first created.
  pub fn set_merge_scheduler<T>(&mut self, merge_scheduler: T) -> &mut Self
  where
    T: Into<MergeSchedulerEnum>,
  {
    let v = merge_scheduler.into();
    self.base.merge_scheduler = v;
    self
  }

  /// Names the doc values field whose presence marks a document as soft-deleted.
  /// The default `None` disables this feature. Once applied, the marker hides the
  /// document from the writer’s live view. A merge policy can retain marked
  /// documents by changing the live-docs mask used for merging.
  ///
  /// While the document is still present, a document-ID update can clear the
  /// marker with [`IndexWriter::try_update_doc_value`](crate::core::index::index_writer::IndexWriter::try_update_doc_value).
  /// A hard deletion takes precedence when counting deletions, even when a marker
  /// is present. Removed documents must be indexed again.
  pub fn set_soft_deletes_field<T>(&mut self, soft_deletes_field: T) -> &mut Self
  where
    T: Into<String>,
  {
    let v = soft_deletes_field.into();
    self.base.soft_deletes_field = Some(v);
    self
  }

  /// Sets the listener for the start and end of the commit-time full-flush merge wait.
  pub fn set_index_writer_event_listener<T>(&mut self, event_listener: T) -> &mut Self
  where
    T: Into<IndexWriterEventListenerEnum>,
  {
    self.base.event_listener = event_listener.into();
    self
  }

  /// Sets the optional warmer used when a merge opens a pooled reader before
  /// publishing its output. Passing `None` disables warming.
  pub fn set_merged_segment_warmer(
    &mut self,
    merge_segment_warmer: Option<IndexReaderWarmerEnum<D>>,
  ) -> &mut Self {
    LiveIndexWriterConfig::set_merged_segment_warmer(&self.base, merge_segment_warmer);
    self
  }

  /// Returns the current merged segment warmer.
  pub fn get_merged_segment_warmer(&self) -> Option<Arc<IndexReaderWarmerEnum<D>>> {
    self.base.merged_segment_warmer.read().clone()
  }

  /// Names the internal field marking the last document in each block. A document
  /// added on its own also receives the marker. The marker allows index sorting
  /// to preserve document order within a block. For indexes created with major
  /// version 10 or later, adding a multi-document block with index sorting enabled
  /// requires a parent field.
  pub fn set_parent_field<T>(&mut self, parent_field: T) -> &mut Self
  where
    T: Into<String>,
  {
    let v = parent_field.into();
    self.base.parent_field = Some(v);
    self
  }

  /// Controls pooling from writer startup. Opening a near-real-time reader enables
  /// pooling even if it was disabled at construction.
  pub fn set_reader_pooling(&mut self, reader_pooling: bool) -> &mut Self {
    self.base.reader_pooling = reader_pooling;
    self
  }
  /// Sets an optional comparator for the leaves of directory readers opened from
  /// this writer. Leaf order determines document bases in the composite reader.
  pub fn set_leaf_sorter(&mut self, leaf_sorter: Option<LeafSorter<D>>) -> &mut Self {
    self.base.leaf_sorter = leaf_sorter;
    self
  }

  /// Returns the comparator for sorting leaf readers, or `None` if no leaf
  /// sorter is set.
  pub fn get_leaf_sorter(&self) -> Option<&LeafSorter<D>> {
    self.base.leaf_sorter.as_ref()
  }
}

impl<D: Directory> Deref for IndexWriterConfig<D> {
  type Target = LiveIndexWriterConfigBase<D>;

  fn deref(&self) -> &Self::Target {
    &self.base
  }
}

impl<D: Directory> DerefMut for IndexWriterConfig<D> {
  fn deref_mut(&mut self) -> &mut Self::Target {
    &mut self.base
  }
}

impl<D> Display for IndexWriterConfig<D>
where
  D: Directory,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

/// Specifies the open mode for [`IndexWriter`](crate::core::index::index_writer::IndexWriter).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenMode {
  /// Creates a new index or overwrites an existing one.
  Create,

  /// Opens an existing index.
  Append,

  /// Creates a new index if one does not exist, otherwise it opens the index
  /// and documents will be appended.
  CreateOrAppend,
}

/// Disables an individual automatic flush trigger.
pub const DISABLE_AUTO_FLUSH: i32 = -1;

/// Legacy count limit for buffered delete terms. The default flush policy uses
/// the memory occupied by the queue and does not consult this constant.
pub const DEFAULT_MAX_BUFFERED_DELETE_TERMS: i32 = DISABLE_AUTO_FLUSH;

/// The default policy starts with the per-thread document count trigger disabled.
pub const DEFAULT_MAX_BUFFERED_DOCS: i32 = DISABLE_AUTO_FLUSH;

/// Default automatic flush budget of 16 MiB for active buffers and queued deletes.
pub const DEFAULT_RAM_BUFFER_SIZE_MB: f64 = 16.0;

/// Reader pooling is enabled by default (LUCENE-7868). Reusing readers avoids
/// repeated opens, closes and writes of pending state during concurrent deletes
/// and updates. A near-real-time open also enables pooling.
pub const DEFAULT_READER_POOLING: bool = true;

/// Per-thread RAM limit in MiB. Flush control checks this independently of the
/// normal automatic flush thresholds.
pub const DEFAULT_RAM_PER_THREAD_HARD_LIMIT_MB: i32 = 1945;

/// Newly flushed segments use compound files by default. Disabling conversion
/// can reduce extra I/O when bulk indexing with large buffers.
pub const DEFAULT_USE_COMPOUND_FILE_SYSTEM: bool = true;

/// Default value for whether calls to [`IndexWriter::close`](crate::core::index::index_writer::IndexWriter::close) include a commit.
pub const DEFAULT_COMMIT_ON_CLOSE: bool = true;

/// Default time in milliseconds to wait for merges on commit or when opening a near-real-time reader (with a
/// [`MergePolicy`](crate::core::index::merge_policy::MergePolicy) that implements [`MergePolicy::find_full_flush_merges`](crate::core::index::merge_policy::MergePolicy::find_full_flush_merges)).
pub const DEFAULT_MAX_FULL_FLUSH_MERGE_WAIT_MILLIS: i64 = 500;
