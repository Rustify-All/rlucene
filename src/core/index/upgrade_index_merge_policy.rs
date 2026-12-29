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
use crate::core::index::codec_reader::CodecReader;
use crate::core::index::index_writer::Inner;
use crate::core::index::merge_policy::{
  DefaultMergeSpecification, MergeContext, MergePolicy, MergePolicyBase, MergePolicyEnum,
  MergeSpecification, OneMerge,
};
use crate::core::index::merge_trigger::MergeTrigger;
use crate::core::index::segment_commit_info::SegmentCommitInfo;
use crate::core::index::segment_infos::SegmentInfos;
use crate::core::index::segment_reader::DefaultLeafReader;
use crate::core::index::tiered_merge_policy::SegmentDocAndID;
use crate::core::store::directory::Directory;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::version::LATEST;
use std::collections::HashMap;
use std::fmt::{Display, Formatter};

/// This [`MergePolicy`] is used for upgrading all existing segments of an index when calling
/// [`IndexWriter::force_merge`](crate::core::index::index_writer::IndexWriter::force_merge).
///
/// All other methods delegate to the base [`MergePolicy`] supplied at creation. This allows
/// for an as-cheap-as possible upgrade of an older index by only upgrading segments that are
/// created by previous Lucene versions. `force_merge` does no longer really merge; it is just
/// used to "force_merge" older segment versions away.
///
/// In general one would use `IndexUpgrader`, but for a fully customizable upgrade, you can use
/// this like any other [`MergePolicy`] and call [`IndexWriter::force_merge`](crate::core::index::index_writer::IndexWriter::force_merge):
///
/// ```ignore
/// let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
/// iwc.set_merge_policy(UpgradeIndexMergePolicy::new(iwc.get_merge_policy().clone()));
/// let w = IndexWriter::new(dir, iwc)?;
/// w.force_merge(1)?;
/// w.close()?;
/// ```
///
/// **Warning:** This merge policy may reorder documents if the index was partially upgraded
/// before calling `force_merge` (e.g., documents were added). If your application relies on
/// "monotonicity" of doc IDs (which means that the order in which the documents were added to
/// the index is preserved), do a `force_merge(1)` instead. Please note, the delegate
/// [`MergePolicy`] may also reorder documents.
///
/// See also `IndexUpgrader`.
pub struct UpgradeIndexMergePolicy<D>
where
  D: Directory,
{
  base: MergePolicyBase,
  inner: Box<MergePolicyEnum<D>>,
}

impl<D> Clone for UpgradeIndexMergePolicy<D>
where
  D: Directory,
{
  fn clone(&self) -> Self {
    Self {
      base: self.base.clone(),
      inner: self.inner.clone(),
    }
  }
}

impl<D> UpgradeIndexMergePolicy<D>
where
  D: Directory,
{
  /// Wrap the given [`MergePolicy`] and intercept `force_merge` requests to only upgrade
  /// segments written with previous Lucene versions.
  pub fn new<M>(inner: M) -> Self
  where
    M: Into<MergePolicyEnum<D>>,
  {
    let inner = inner.into();
    Self {
      base: MergePolicyBase::default(),
      inner: Box::new(inner),
    }
  }

  /// Returns `true` if the given segment should be upgraded.
  ///
  /// The default implementation returns `sci.info.get_version_ref() != Some(&*LATEST)`,
  /// so all segments created with a different version number than this Lucene version will
  /// get upgraded.
  pub fn should_upgrade_segment(sci: &SegmentCommitInfo<D>) -> bool {
    sci.info.get_version_ref() != Some(&*LATEST)
  }
}

impl<D> Display for UpgradeIndexMergePolicy<D>
where
  D: Directory,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

impl<D> MergePolicy<D> for UpgradeIndexMergePolicy<D>
where
  D: Directory,
{
  fn get_base(&self) -> &MergePolicyBase {
    &self.base
  }

  fn get_base_mut(&mut self) -> &mut MergePolicyBase {
    &mut self.base
  }

  fn find_merges<MC>(
    &self,
    merge_trigger: MergeTrigger,
    segment_infos: &SegmentInfos<D>,
    inner: Option<&Inner<D>>,
    merge_context: &MC,
  ) -> Result<Option<DefaultMergeSpecification<D>>>
  where
    MC: MergeContext<D>,
  {
    self
      .inner
      .find_merges(merge_trigger, segment_infos, inner, merge_context)
  }

  fn find_merges_readers<CR>(&self, readers: Vec<CR>) -> Result<Option<MergeSpecification<D, CR>>>
  where
    CR: CodecReader,
  {
    self.inner.find_merges_readers(readers)
  }

  fn find_forced_merges<MC>(
    &self,
    segment_infos: &SegmentInfos<D>,
    max_segment_count: usize,
    segments_to_merge: &HashMap<String, Option<bool>>,
    inner: Option<&Inner<D>>,
    merge_context: &MC,
  ) -> Result<Option<DefaultMergeSpecification<D>>>
  where
    MC: MergeContext<D>,
  {
    // first find all old segments
    let mut old_segments: HashMap<String, Option<bool>> =
      HashMap::with_capacity(segments_to_merge.len());
    for i in 0..segment_infos.size() {
      if let Some(sci) = segment_infos.info(i) {
        let seg_key = sci.info.get_id_key();
        if let Some(v) = segments_to_merge.get(seg_key)
          && Self::should_upgrade_segment(sci)
        {
          old_segments.insert(seg_key.to_string(), *v);
        }
      }
    }

    if old_segments.is_empty() {
      return Ok(None);
    }

    let mut spec = self.inner.find_forced_merges(
      segment_infos,
      max_segment_count,
      &old_segments,
      inner,
      merge_context,
    )?;

    // remove segments that the inner policy decided to merge
    if let Some(ref spec_inner) = spec {
      for om in &spec_inner.merges {
        // Remove by key. Searching the selected segments for every map entry could take
        // quadratic time.
        for seg_key in om.stat.segments.iter() {
          old_segments.remove(seg_key.as_ref());
        }
      }
    }

    // merge any remaining old segments that the inner policy didn't handle
    if !old_segments.is_empty() {
      let mut new_infos: Vec<SegmentDocAndID> = Vec::with_capacity(old_segments.len());
      for i in 0..segment_infos.size() {
        if let Some(sci) = segment_infos.info(i) {
          let seg_key = sci.info.get_id_key();
          if old_segments.contains_key(seg_key) {
            new_infos.push(SegmentDocAndID::new(
              sci.info.id_key.clone(),
              sci.info.max_doc()?,
            ));
          }
        }
      }
      if !new_infos.is_empty() {
        let merge = OneMerge::new(new_infos)?;
        spec
          .get_or_insert_with(DefaultMergeSpecification::new)
          .add(merge);
      }
    }

    Ok(spec)
  }

  fn find_forced_deletes_merges<MC>(
    &self,
    segment_infos: &SegmentInfos<D>,
    inner: Option<&Inner<D>>,
    merge_context: &MC,
  ) -> Result<Option<DefaultMergeSpecification<D>>>
  where
    MC: MergeContext<D>,
  {
    self
      .inner
      .find_forced_deletes_merges(segment_infos, inner, merge_context)
  }

  fn find_full_flush_merges<MC>(
    &self,
    merge_trigger: MergeTrigger,
    segment_infos: &SegmentInfos<D>,
    inner: Option<&Inner<D>>,
    merge_context: &MC,
  ) -> Result<Option<DefaultMergeSpecification<D>>>
  where
    MC: MergeContext<D>,
  {
    self
      .inner
      .find_full_flush_merges(merge_trigger, segment_infos, inner, merge_context)
  }

  fn use_compound_file<MC>(
    &self,
    infos: &SegmentInfos<D>,
    merged_info: &SegmentCommitInfo<D>,
    merge_context: &MC,
  ) -> Result<bool>
  where
    MC: MergeContext<D>,
  {
    self
      .inner
      .use_compound_file(infos, merged_info, merge_context)
  }

  fn size<MC>(&self, info: &SegmentCommitInfo<D>, merge_context: &MC) -> Result<i64>
  where
    MC: MergeContext<D>,
  {
    self.inner.size(info, merge_context)
  }

  fn max_full_flush_merge_size(&self) -> i64 {
    self.inner.max_full_flush_merge_size()
  }

  fn has_merged<MC>(
    &self,
    infos: &SegmentInfos<D>,
    info: &SegmentCommitInfo<D>,
    merge_context: &MC,
  ) -> Result<bool>
  where
    MC: MergeContext<D>,
  {
    self.inner.has_merged(infos, info, merge_context)
  }

  fn keep_fully_deleted_segment<F>(&self, reader_supplier: F) -> Result<bool>
  where
    F: Fn() -> Result<DefaultLeafReader<D>>,
  {
    self.inner.keep_fully_deleted_segment(reader_supplier)
  }

  fn num_deletes_to_merge<F>(
    &self,
    info: &SegmentCommitInfo<D>,
    del_count: i32,
    reader_supplier: &F,
  ) -> Result<i32>
  where
    F: Fn() -> Result<DefaultLeafReader<D>>,
  {
    self
      .inner
      .num_deletes_to_merge(info, del_count, reader_supplier)
  }

  fn seg_string<MC>(&self, merge_context: &MC, infos: &[SegmentCommitInfo<D>]) -> Result<String>
  where
    MC: MergeContext<D>,
  {
    self.inner.seg_string(merge_context, infos)
  }

  fn message<MC>(&self, message: &str, merge_context: &MC) -> Result<()>
  where
    MC: MergeContext<D>,
  {
    self.inner.message(message, merge_context)
  }

  fn verbose<MC>(&self, merge_context: &MC) -> bool
  where
    MC: MergeContext<D>,
  {
    self.inner.verbose(merge_context)
  }
}
