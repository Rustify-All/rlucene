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
use crate::core::index::index_writer::Inner;
use crate::core::index::merge_policy::{
  DefaultMergeSpecification, MergeContext, MergePolicy, MergePolicyBase, MergeSpecification,
  OneMerge, assert_del_count, size,
};
use crate::core::index::merge_trigger::MergeTrigger;
use crate::core::index::segment_commit_info::SegmentCommitInfo;
use crate::core::index::segment_infos::SegmentInfos;
use crate::core::index::tiered_merge_policy::SegmentDocAndID;
use crate::core::store::directory::Directory;
use crate::core::util::TryIntoInt;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;
use std::fmt::{Display, Formatter};

/// Span below the maximum log size used to locate the right edge of a level.
/// The span doubles when that maximum is at or below the configured floor.
pub const LEVEL_LOG_SPAN: f64 = 0.75;
/// Default number of inputs in a full merge group.
pub const DEFAULT_MERGE_FACTOR: usize = 10;
/// Default document-count limit. Equality is allowed.
/// See [`LogMergePolicy::set_max_merge_docs`].
pub const DEFAULT_MAX_MERGE_DOCS: i32 = i32::MAX;
/// A compound file ratio of 10% for logarithmic merge policies. At this
/// ratio a segment of exactly 10% still qualifies, subject to the absolute
/// size limit. The concrete policy constructors currently initialize
/// their base with the general merge policy ratio of `1.0`.
///
/// See [`MergePolicyBase::set_no_cfs_ratio`](crate::core::index::merge_policy::MergePolicyBase::set_no_cfs_ratio).
pub const DEFAULT_NO_CFS_RATIO: f64 = 0.1;

/// Groups adjacent segments into levels of exponentially increasing size.
/// A level with at least a merge factor’s worth of segments can supply one or
/// more natural merges. Size and document budgets can shorten a group, and
/// segments already merging can prevent a group from being selected.
///
/// [`LogDocMergePolicy`](crate::core::index::log_doc_merge_policy::LogDocMergePolicy)
/// measures documents and [`LogByteSizeMergePolicy`](crate::core::index::log_byte_size_merge_policy::LogByteSizeMergePolicy)
/// measures bytes. Both can discount deletions. Use [`Self::set_merge_factor`]
/// and [`Self::get_merge_factor`] to configure the group size.
///
/// [`MergePolicy::find_full_flush_merges`] filters natural merges by testing each
/// input against `max_merge_size`. The minimum size controls level grouping.
#[derive(Clone)]
pub struct LogMergePolicy<T> {
  /// Number of inputs in a full group.
  pub(crate) merge_factor: usize,
  /// Floor at or below which the allowed log-size span doubles.
  pub(crate) min_merge_size: i64,
  /// Inclusive limit on the combined size of a natural merge.
  pub(crate) max_merge_size: i64,
  /// Inclusive size limit for each input to a forced merge.
  pub(crate) max_merge_size_for_forced_merge: i64,
  /// Document limit per natural merge or per input to a forced merge.
  pub(crate) max_merge_docs: i32,
  /// Whether size estimates discount deletions that a merge can reclaim.
  pub(crate) calibrate_size_by_deletes: bool,
  /// Divisor used to derive the document budget for a natural merge.
  pub(crate) target_search_concurrency: i32,
  pub(crate) base: MergePolicyBase,
  pub(crate) sub: T,
}

impl<T> LogMergePolicy<T> {
  /// Returns the number of segments in a full group. It controls how many
  /// segments can accumulate in a level before natural merging begins.
  pub fn get_merge_factor(&self) -> usize {
    self.merge_factor
  }
  /// Sets the merge factor, which must be at least two. Smaller values trigger
  /// merges sooner and tend to reduce the number of segments searched, at the cost
  /// of more merging during indexing. Larger values allow more segments to build
  /// up and can improve throughput during batch indexing.
  pub fn set_merge_factor(&mut self, merge_factor: usize) -> Result<()> {
    if merge_factor < 2 {
      return Err(LuceneError::illegal_argument(
        "mergeFactor cannot be less than 2",
      ));
    }
    self.merge_factor = merge_factor;
    Ok(())
  }
  /// Sets whether the segment size should be calibrated by the number of deletes when choosing
  /// segments for merge.
  pub fn set_calibrate_size_by_deletes(&mut self, calibrate_size_by_deletes: bool) {
    self.calibrate_size_by_deletes = calibrate_size_by_deletes;
  }
  /// Returns true if the segment size should be calibrated by the number of deletes when choosing
  /// segments for merge.
  pub fn get_calibrate_size_by_deletes(&self) -> bool {
    self.calibrate_size_by_deletes
  }
  /// Sets the desired search concurrency, at least one. Natural merges are limited
  /// to the total estimated document count divided by this value, rounded up,
  /// or the configured document limit if smaller. Higher concurrency can leave more
  /// segments available for parallel search and increase write amplification.
  pub fn set_target_search_concurrency(&mut self, target_search_concurrency: i32) -> Result<()> {
    if target_search_concurrency < 1 {
      return Err(LuceneError::illegal_argument(format!(
        "targetSearchConcurrency must be >= 1 (got {})",
        target_search_concurrency
      )));
    }
    self.target_search_concurrency = target_search_concurrency;
    Ok(())
  }

  /// Returns the target search concurrency.
  pub fn get_target_search_concurrency(&self) -> i32 {
    self.target_search_concurrency
  }

  /// Checks the target count among segments marked for this forced merge. A sole
  /// original segment must also satisfy the deletion and compound-file checks.
  pub(crate) fn is_merged<D, MC>(
    &self,
    infos: &SegmentInfos<D>,
    max_num_segments: usize,
    segments_to_merge: &HashMap<String, Option<bool>>,
    merge_context: &MC,
  ) -> Result<bool>
  where
    D: Directory,
    MC: MergeContext<D>,
    T: LogMergePolicyBase,
  {
    let num_segments = infos.size();
    let mut num_to_merge = 0;
    let mut merge_info = None;
    let mut segment_is_original = false;

    let mut i = 0;
    while i < num_segments && num_to_merge <= max_num_segments {
      let info = infos
        .info(i)
        .ok_or_else(|| LuceneError::illegal_state("segment missing?"))?;
      let seg_id = info.info.get_id_key();
      let is_original = segments_to_merge.get(seg_id).copied();
      if let Some(Some(v)) = is_original {
        segment_is_original = v;
        num_to_merge += 1;
        merge_info = Some(info);
      }
      i += 1;
    }

    Ok(
      num_to_merge <= max_num_segments
        && (num_to_merge != 1 || !segment_is_original || {
          let info = merge_info.ok_or_else(|| LuceneError::illegal_state(""))?;
          self.has_merged(infos, info, merge_context)?
        }),
    )
  }

  /// Plans a round of forced merges when some inputs exceed the size or document
  /// limit. Oversized segments split the eligible runs, so the requested segment
  /// count may be unattainable. This path groups runs independently of that count.
  pub(crate) fn find_forced_merges_size_limit<D, MC>(
    &self,
    infos: &SegmentInfos<D>,
    mut last: i32,
    merge_context: &MC,
  ) -> Result<Option<DefaultMergeSpecification<D>>>
  where
    D: Directory,
    MC: MergeContext<D>,
    T: LogMergePolicyBase,
  {
    debug_assert!(last > 0);
    let mut spec = MergeSpecification::new();
    let segments = infos.iter();

    let mut start = last - 1;
    while start >= 0 {
      let start_idx = start as usize;
      let info = infos
        .info(start_idx)
        .ok_or_else(|| LuceneError::illegal_state("segment missing?"))?;
      if self.size(info, merge_context)? > self.max_merge_size_for_forced_merge
        || size_docs(info, merge_context, self.calibrate_size_by_deletes)?
          > self.max_merge_docs as i64
      {
        // Skip this oversized input and close the run to its right. A single input
        // needs rewriting only when it fails the merged-state check.
        if last - start - 1 > 1
          || (start != last - 1 && {
            let info = infos
              .info(start_idx + 1)
              .ok_or_else(|| LuceneError::illegal_state("segment missing?"))?;
            !self.has_merged(infos, info, merge_context)?
          })
        {
          // Merge the eligible half-open range immediately to the right.
          spec.add(OneMerge::try_from_segments(Self::segment_metadata(
            start_idx + 1,
            last as usize,
            segments,
          ))?);
        }
        last = start;
      } else if last - start == self.merge_factor as i32 {
        // Schedule this full group, then continue to its left.
        spec.add(OneMerge::try_from_segments(Self::segment_metadata(
          start_idx,
          last as usize,
          segments,
        ))?);
        last = start;
      }
      start -= 1;
    }

    // Include the leftmost remainder unless it is a single fully merged segment.
    start += 1;
    if last > 0
      && (start + 1 < last || {
        let info = infos
          .info(start as usize)
          .ok_or_else(|| LuceneError::illegal_state("segment missing?"))?;
        !self.has_merged(infos, info, merge_context)?
      })
    {
      spec.add(OneMerge::try_from_segments(Self::segment_metadata(
        start as usize,
        last as usize,
        segments,
      ))?);
    }

    if spec.merges.is_empty() {
      Ok(None)
    } else {
      Ok(Some(spec))
    }
  }
  /// Plans a round of forced merges when all inputs meet the limits. Schedule full
  /// groups first. A final partial group can reduce the original prefix to the target.
  pub(crate) fn find_forced_merges_max_num_segments<D, MC>(
    &self,
    infos: &SegmentInfos<D>,
    max_num_segments: usize,
    mut last: usize,
    merge_context: &MC,
  ) -> Result<Option<DefaultMergeSpecification<D>>>
  where
    D: Directory,
    MC: MergeContext<D>,
    T: LogMergePolicyBase,
  {
    let mut spec = MergeSpecification::new();
    let segments = infos.iter();

    // Schedule disjoint full groups from right to left for possible parallel execution.
    while last + 1 >= self.merge_factor + max_num_segments {
      let start = last - self.merge_factor;
      spec.add(OneMerge::try_from_segments(Self::segment_metadata(
        start, last, segments,
      ))?);
      last -= self.merge_factor;
    }

    // Wait for the full groups to finish before choosing a final partial group.
    if spec.merges.is_empty() {
      if max_num_segments == 1 {
        // Merge the entire eligible prefix, unless its sole segment is already complete.
        if last > 1 || {
          let info = infos
            .info(0)
            .ok_or_else(|| LuceneError::illegal_state("segment missing?"))?;
          !self.has_merged(infos, info, merge_context)?
        } {
          spec.add(OneMerge::try_from_segments(Self::segment_metadata(
            0, last, segments,
          ))?);
        }
      } else if last > max_num_segments {
        // Start with the leftmost window. Prefer a smaller window of the same length
        // only if its combined size is less than twice the preceding segment’s size.
        // Repeatedly taking the tail could make the index increasingly unbalanced.

        // Replacing this many segments with one leaves the requested count.
        let final_merge_size = last - max_num_segments + 1;

        // Compare all contiguous windows of this length.
        let mut best_size = 0;
        let mut best_start = 0;

        let limit = last - final_merge_size + 1;
        let mut i = 0;
        while i < limit {
          let mut sum_size = 0;
          let mut j = 0;
          while j < final_merge_size {
            let idx = j + i;
            let info = infos
              .info(idx)
              .ok_or_else(|| LuceneError::illegal_state("segment missing?"))?;
            sum_size += self.size(info, merge_context)?;
            j += 1;
          }

          if i == 0
            || (sum_size
              < 2 * {
                let prev = infos
                  .info(i - 1)
                  .ok_or_else(|| LuceneError::illegal_state("segment missing?"))?;
                self.size(prev, merge_context)?
              }
              && sum_size < best_size)
          {
            best_start = i;
            best_size = sum_size;
          }

          i += 1;
        }

        let start = best_start;
        let end = best_start + final_merge_size;
        spec.add(OneMerge::try_from_segments(Self::segment_metadata(
          start, end, segments,
        ))?);
      }
    }

    if spec.merges.is_empty() {
      Ok(None)
    } else {
      Ok(Some(spec))
    }
  }
  /// Sets the inclusive document limit. Natural merges check the sum across inputs.
  /// Forced merges check each input separately. The default is [`i32::MAX`]. Smaller
  /// limits can shorten merges during interactive indexing, while larger limits
  /// allow more consolidation during batch indexing. The byte-based policy also
  /// checks its size limit independently.
  pub fn set_max_merge_docs(&mut self, max_merge_docs: i32) {
    self.max_merge_docs = max_merge_docs;
  }
  /// Returns the configured document limit before any search concurrency adjustment.
  pub fn get_max_merge_docs(&self) -> i32 {
    self.max_merge_docs
  }
  pub fn get_meta<D>(
    start: usize,
    end: usize,
    sci: &[SegmentCommitInfo<D>],
  ) -> Result<Vec<SegmentDocAndID>> {
    let segments = Self::segment_metadata(start, end, sci);
    let mut meta = Vec::with_capacity(segments.len());
    for segment in segments {
      meta.push(segment?);
    }
    Ok(meta)
  }

  fn segment_metadata<D>(
    start: usize,
    end: usize,
    segments: &[SegmentCommitInfo<D>],
  ) -> impl ExactSizeIterator<Item = Result<SegmentDocAndID>> + '_ {
    segments.iter().take(end).skip(start).map(|segment| {
      Ok(SegmentDocAndID::new(
        segment.info.id_key.clone(),
        segment.info.max_doc()?,
      ))
    })
  }
}
/// Returns `max_doc`, subtracting the deletions to be reclaimed when calibration is enabled.
pub(crate) fn size_docs<D, MC>(
  info: &SegmentCommitInfo<D>,
  merge_context: &MC,
  calibrate_size_by_deletes: bool,
) -> Result<i64>
where
  D: Directory,
  MC: MergeContext<D>,
{
  if calibrate_size_by_deletes {
    let del_count = merge_context.num_deletes_to_merge(info)?;
    debug_assert!(assert_del_count(del_count, info)?);
    Ok((info.info.max_doc()? - del_count) as i64)
  } else {
    Ok(info.info.max_doc()? as i64)
  }
}
/// Return the byte size of the provided [`SegmentCommitInfo`], pro-rated by percentage of
/// non-deleted documents if [`LogMergePolicy::set_calibrate_size_by_deletes`]
/// is set.
pub(crate) fn size_bytes<D, MC>(
  info: &SegmentCommitInfo<D>,
  merge_context: &MC,
  calibrate_size_by_deletes: bool,
) -> Result<i64>
where
  D: Directory,
  MC: MergeContext<D>,
{
  if calibrate_size_by_deletes {
    size(info, merge_context)
  } else {
    Ok(info.size_in_bytes()?)
  }
}

impl<T> Display for LogMergePolicy<T>
where
  T: LogMergePolicyBase,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "[{}: minMergeSize={}, mergeFactor={}, maxMergeSize={}, maxMergeSizeForForcedMerge={}, calibrateSizeByDeletes={}, maxMergeDocs={}, maxCFSSegmentSizeMB={}, noCFSRatio={}]",
      std::any::type_name::<Self>()
        .rsplit("::")
        .next()
        .unwrap_or("LogMergePolicy"),
      self.min_merge_size,
      self.merge_factor,
      self.max_merge_size,
      self.max_merge_size_for_forced_merge,
      self.calibrate_size_by_deletes,
      self.max_merge_docs,
      self.base.get_max_cfs_segment_size_mb(),
      self.base.no_cfs_ratio,
    )
  }
}

pub trait LogMergePolicyBase {
  fn size<D, MC>(
    &self,
    info: &SegmentCommitInfo<D>,
    merge_context: &MC,
    calibrate_size_by_deletes: bool,
  ) -> Result<i64>
  where
    D: Directory,
    MC: MergeContext<D>;
}

impl<D, T> MergePolicy<D> for LogMergePolicy<T>
where
  D: Directory,
  T: LogMergePolicyBase,
{
  fn get_base(&self) -> &MergePolicyBase {
    &self.base
  }

  fn get_base_mut(&mut self) -> &mut MergePolicyBase {
    &mut self.base
  }
  /// Selects natural merges in segment order. A level must contain at least
  /// `merge_factor` remaining inputs to start a group. Stop a group before it exceeds
  /// either budget, and skip singleton groups or groups with a merge in progress.
  /// The scheduler can run independent groups concurrently.
  fn find_merges<MC>(
    &self,
    _merge_trigger: MergeTrigger,
    infos: &SegmentInfos<D>,
    inner: Option<&Inner<D>>,
    merge_context: &MC,
  ) -> Result<Option<DefaultMergeSpecification<D>>>
  where
    MC: MergeContext<D>,
  {
    let num_segments = infos.size();

    // Measure levels as the logarithm of segment size in base merge_factor.

    let norm: f32 = (self.merge_factor as f64).ln() as f32;

    let merging_segments = merge_context.get_merging_segments(inner);

    let mut total_doc_count: i64 = 0;
    let mut levels =
      smallvec::SmallVec::<SegmentInfoAndLevel<'_, D>, 4>::with_capacity(num_segments);

    for i in 0..num_segments {
      let info = infos
        .info(i)
        .ok_or_else(|| LuceneError::illegal_state("segment missing?"))?;

      total_doc_count += size_docs(info, merge_context, self.calibrate_size_by_deletes)?;
      let mut size = self.size(info, merge_context)?;

      // Clamp to one before taking the logarithm, even for a fully deleted segment.
      if size < 1 {
        size = 1;
      }

      let level = ((size as f64).ln() as f32) / norm;
      levels.push(SegmentInfoAndLevel::new(info, level));
    }

    let level_floor: f32 = if self.min_merge_size <= 0 {
      0.0
    } else {
      ((self.min_merge_size as f64).ln() / norm as f64) as f32
    };

    // Group segments by log size. A level extends through the rightmost segment
    // within the allowed span of the remaining maximum, including smaller segments
    // in between. Repeat with the maximum of the unassigned suffix.

    let mut spec = None;

    let num_mergeable_segments = levels.len();

    // Precompute the maximum level to the right. The extra entry also covers
    // the case where there are no mergeable segments.
    let mut max_levels: smallvec::SmallVec<f32, 16> =
      smallvec::SmallVec::from_iter(std::iter::repeat_n(0.0, num_mergeable_segments + 1));
    // All levels are nonnegative, so -1 is a sentinel below every real level.
    max_levels[num_mergeable_segments] = -1.0;
    for i in (0..num_mergeable_segments).rev() {
      max_levels[i] = CoreHelper::max_f32(levels[i].level, max_levels[i + 1]);
    }

    let mut start = 0;
    while start < num_mergeable_segments {
      // Take the maximum over the unassigned suffix.
      let max_level = max_levels[start];

      // Find the cutoff for the backward search for the rightmost qualifying segment.
      let level_bottom: f32 = if max_level > level_floor {
        // With a merge factor of 10 the cutoff is about 1/5.6 of the largest remaining size.
        (max_level as f64 - LEVEL_LOG_SPAN) as f32
      } else {
        // Allow more imbalance below the floor but keep a finite span to avoid quadratic
        // merging. A merge factor of 10 puts the cutoff at about 1/31.6 of the maximum.
        (max_level as f64 - 2.0 * LEVEL_LOG_SPAN) as f32
      };

      let mut upto = num_mergeable_segments - 1;
      while upto >= start {
        if levels[upto].level >= level_bottom {
          break;
        }
        upto -= 1;
      }

      let max_merge_docs: i64 = {
        let tsc = self.target_search_concurrency as i64;
        let ceil_div = (total_doc_count + tsc - 1) / tsc;
        (self.max_merge_docs as i64).min(ceil_div)
      };

      // Consider full windows in this level. A budget can shorten the current window.
      let mut end = start + self.merge_factor;
      while end <= 1 + upto {
        let mut any_merging = false;
        let mut merge_size = 0;
        let mut merge_docs = 0;

        let mut i = start;
        while i < end {
          let seg_level = &levels[i];
          let info = seg_level.info;

          if merging_segments.contains(info.info.get_id_key()) {
            any_merging = true;
            break;
          }

          let segment_size = self.size(info, merge_context)?;
          let segment_docs = size_docs(info, merge_context, self.calibrate_size_by_deletes)?;

          if merge_size + segment_size > self.max_merge_size
            || merge_docs + segment_docs > max_merge_docs
          {
            // Adding this segment would exceed the size or document budget.
            if i == start {
              // Skip this oversized segment by advancing past a one-segment candidate.
              end = i + 1;
            } else {
              // Leave this input for the next window and consider the prefix that fits.
              end = i;
            }
            break;
          }

          merge_size += segment_size;
          merge_docs += segment_docs;

          i += 1;
        }

        if any_merging || end - start <= 1 {
          // Skip only this window. Natural merges require at least two available inputs.
        } else {
          let v = spec.get_or_insert_with(MergeSpecification::new);

          let meta = levels.iter().take(end).skip(start).map(|level| {
            let info = level.info;
            debug_assert!(infos.contains(info.info.get_id_key()));
            Ok(SegmentDocAndID::new(
              info.info.id_key.clone(),
              info.info.max_doc()?,
            ))
          });
          v.add(OneMerge::try_from_segments(meta)?);
        }

        start = end;
        end = start + self.merge_factor;
      }

      start = 1 + upto;
    }

    Ok(spec)
  }
  /// Plans forced merges up to the newest segment included in the original request.
  /// If any input exceeds the forced size or document limit, merge eligible runs
  /// around those inputs. Otherwise work toward the requested segment count.
  /// A single original segment can still need rewriting to reclaim deletions or
  /// match the compound-file policy. Disjoint groups can run concurrently.
  fn find_forced_merges<MC>(
    &self,
    segment_infos: &SegmentInfos<D>,
    max_segment_count: usize,
    segments_to_merge: &HashMap<String, Option<bool>>,
    _inner: Option<&Inner<D>>,
    merge_context: &MC,
  ) -> Result<Option<DefaultMergeSpecification<D>>>
  where
    MC: MergeContext<D>,
  {
    debug_assert!(max_segment_count > 0);

    // Check both the target count and the special case of a single original segment.
    if self.is_merged(
      segment_infos,
      max_segment_count,
      segments_to_merge,
      merge_context,
    )? {
      return Ok(None);
    }

    // Exclude newer segments flushed after the forced merge began.
    let mut last = segment_infos.size();
    while last > 0 {
      last -= 1;
      let info = segment_infos
        .info(last)
        .ok_or_else(|| LuceneError::illegal_state("segment missing?"))?;
      if segments_to_merge.get(info.info.get_id_key()).is_some() {
        last += 1;
        break;
      }
    }

    if last == 0 {
      return Ok(None);
    }

    // There is only one segment already, and it is merged
    if max_segment_count == 1 && last == 1 && {
      let info0 = segment_infos
        .info(0)
        .ok_or_else(|| LuceneError::illegal_state("segment missing?"))?;
      self.has_merged(segment_infos, info0, merge_context)?
    } {
      return Ok(None);
    }

    // A single oversized input switches selection to the size-limited strategy.
    let mut any_too_large = false;
    let mut i = 0;
    while i < last {
      let info = segment_infos
        .info(i)
        .ok_or_else(|| LuceneError::illegal_state("segment missing?"))?;
      if self.size(info, merge_context)? > self.max_merge_size_for_forced_merge
        || size_docs(info, merge_context, self.calibrate_size_by_deletes)?
          > self.max_merge_docs as i64
      {
        any_too_large = true;
        break;
      }
      i += 1;
    }

    if any_too_large {
      self.find_forced_merges_size_limit(segment_infos, last.try_convert()?, merge_context)
    } else {
      self.find_forced_merges_max_num_segments(
        segment_infos,
        max_segment_count,
        last,
        merge_context,
      )
    }
  }
  /// Groups consecutive segments with reclaimable deletions in runs of at most
  /// `merge_factor`. A run can consist of just one segment. Returns a specification
  /// even when no segment needs rewriting.
  fn find_forced_deletes_merges<MC>(
    &self,
    segment_infos: &SegmentInfos<D>,
    _inner: Option<&Inner<D>>,
    merge_context: &MC,
  ) -> Result<Option<DefaultMergeSpecification<D>>>
  where
    MC: MergeContext<D>,
  {
    let segments = segment_infos.iter();
    let num_segments = segments.len();

    let mut spec = MergeSpecification::new();
    let mut first_segment_with_deletions: Option<usize> = None;

    let merge_factor = self.merge_factor;

    let mut i: usize = 0;
    while i < num_segments {
      let info = segment_infos
        .info(i)
        .ok_or_else(|| LuceneError::illegal_state("segment missing?"))?;
      let del_count = merge_context.num_deletes_to_merge(info)?;
      debug_assert!(assert_del_count(del_count, info)?);

      if del_count > 0 {
        match first_segment_with_deletions {
          None => {
            first_segment_with_deletions = Some(i);
          },
          Some(first) => {
            if i == first + merge_factor {
              // Close the preceding full group. This input starts the next group.
              spec.add(OneMerge::try_from_segments(Self::segment_metadata(
                first, i, segments,
              ))?);
              first_segment_with_deletions = Some(i);
            }
          },
        }
      } else if let Some(first) = first_segment_with_deletions {
        // A clean segment ends the preceding run, even if that run is short.
        spec.add(OneMerge::try_from_segments(Self::segment_metadata(
          first, i, segments,
        ))?);
        first_segment_with_deletions = None;
      }

      i += 1;
    }

    if let Some(first) = first_segment_with_deletions {
      spec.add(OneMerge::try_from_segments(Self::segment_metadata(
        first,
        num_segments,
        segments,
      ))?);
    }

    Ok(Some(spec))
  }

  fn size<MC>(&self, info: &SegmentCommitInfo<D>, merge_context: &MC) -> Result<i64>
  where
    MC: MergeContext<D>,
  {
    self
      .sub
      .size(info, merge_context, self.calibrate_size_by_deletes)
  }

  // Lucene 10.1 uses the minimum here. This implementation uses the natural merge
  // maximum as a strict per-input cutoff during a full flush.
  fn max_full_flush_merge_size(&self) -> i64 {
    self.max_merge_size
  }
}
#[derive(Clone)]
pub(crate) struct SegmentInfoAndLevel<'a, D> {
  pub(crate) info: &'a SegmentCommitInfo<D>,
  pub(crate) level: f32,
}
impl<'a, D> SegmentInfoAndLevel<'a, D> {
  /// Pairs a segment with its logarithmic size while preserving segment order.
  fn new(info: &'a SegmentCommitInfo<D>, level: f32) -> Self {
    Self { info, level }
  }
}

impl<D> Ord for SegmentInfoAndLevel<'_, D> {
  fn cmp(&self, other: &Self) -> std::cmp::Ordering {
    // Compare in reverse order so larger levels come first.
    CoreHelper::compare_f32(other.level, self.level)
  }
}

impl<D> PartialOrd for SegmentInfoAndLevel<'_, D> {
  fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
    Some(self.cmp(other))
  }
}

impl<D> PartialEq for SegmentInfoAndLevel<'_, D> {
  fn eq(&self, other: &Self) -> bool {
    CoreHelper::compare_f32(self.level, other.level).is_eq()
  }
}

impl<D> Eq for SegmentInfoAndLevel<'_, D> {}
