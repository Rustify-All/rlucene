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
  DEFAULT_MAX_CFS_SEGMENT_SIZE, DefaultMergeSpecification, MergeContext, MergePolicy,
  MergePolicyBase, MergeSpecification, OneMerge, assert_del_count, size,
};
use crate::core::index::merge_trigger::MergeTrigger;
use crate::core::index::segment_commit_info::SegmentCommitInfo;
use crate::core::index::segment_infos::SegmentInfos;
use crate::core::store::directory::Directory;
use crate::core::util::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::collections::{HashMap, HashSet};
use std::fmt::{Display, Formatter};
use std::sync::Arc;

/// Default compound-file ratio. A merge above 10% of the index fails the ratio check.
/// A merge at exactly 10% still passes that check.
pub const DEFAULT_NO_CFS_RATIO: f64 = 0.1;
/// Merges similarly sized segments under a per-tier segment budget. Unlike
/// [`LogByteSizeMergePolicy`](crate::core::index::log_byte_size_merge_policy::LogByteSizeMergePolicy),
/// this policy can combine nonadjacent segments. Use
/// [`LogMergePolicy`](crate::core::index::log_merge_policy::LogMergePolicy) if adjacency matters.
/// [`Self::set_max_merge_at_once`] limits the number of inputs independently of the tier
/// budget set by [`Self::set_segments_per_tier`].
///
/// For natural merges, sort segments by decreasing estimated bytes after reclaiming deletes.
/// While the remaining segments exceed the count or deletion budget, choose the lowest-cost
/// eligible candidate. Skew normally measures the largest input’s share of the total, after
/// rounding each input up to the floor size. Balanced inputs, smaller outputs and a larger
/// fraction of reclaimed bytes improve the score. The growth test discourages repeatedly
/// rewriting the largest input for very little gain.
///
/// The policy skips inputs that would push an existing candidate over the estimated size
/// limit and tries smaller inputs. It can rewrite one segment to reclaim deletions, even
/// when that first input alone exceeds the limit. Forced deletion merges use the normal
/// size target. For full-flush merges, each input of the selected natural merge must be
/// smaller than the [floor size](Self::set_floor_segment_mb).
///
/// Since Lucene 7.5, an explicit
/// [`force_merge`](crate::core::index::index_writer::IndexWriter::force_merge) target takes
/// precedence over [`Self::set_max_merged_segment_mb`]. A target of one removes the ordinary
/// byte limit. For other finite targets, take the larger of the configured limit and the
/// estimated average output size, then add 25% for uneven packing. For example, reducing
/// fifty 1 GiB segments to ten with a 1 GiB normal limit gives a 6.25 GiB packing target.
/// This is an estimate. A pair may be combined even when its bytes exceed that target.
#[derive(Clone)]
pub struct TieredMergePolicy {
  // Configured input limit. Natural merges at or above the floor also apply the smaller
  // of this limit and the integer part of the per-tier allowance.
  max_merge_at_once: i32,
  max_merged_segment_bytes: i64,
  floor_segment_bytes: i64,
  segs_per_tier: f64,
  force_merge_deletes_pct_allowed: f64,
  deletes_pct_allowed: f64,
  target_search_concurrency: i32,
  base: MergePolicyBase,
}
impl Default for TieredMergePolicy {
  fn default() -> Self {
    Self::new()
  }
}

impl TieredMergePolicy {
  pub fn new() -> Self {
    let base = MergePolicyBase::new(DEFAULT_NO_CFS_RATIO, DEFAULT_MAX_CFS_SEGMENT_SIZE);
    Self {
      max_merge_at_once: 10,
      max_merged_segment_bytes: 5 * 1024 * 1024 * 1024,
      floor_segment_bytes: 2 * 1024 * 1024,
      segs_per_tier: 10.0,
      force_merge_deletes_pct_allowed: 10.0,
      deletes_pct_allowed: 20.0,
      target_search_concurrency: 1,
      base,
    }
  }
  /// Sets the maximum number of inputs in a normal merge. The default is 10 and the
  /// minimum is 2. Once the candidate reaches the [floor](Self::set_floor_segment_mb),
  /// [`Self::set_segments_per_tier`] can further limit the number of inputs.
  pub fn set_max_merge_at_once(&mut self, v: i32) -> Result<&mut Self> {
    if v < 2 {
      return Err(LuceneError::illegal_argument(format!(
        "maxMergeAtOnce must be > 1 (got {})",
        v
      )));
    }
    self.max_merge_at_once = v;
    Ok(self)
  }

  /// Returns the current `max_merge_at_once` setting.
  pub fn get_max_merge_at_once(&self) -> i32 {
    self.max_merge_at_once
  }

  /// Sets the estimated output size limit in MiB for normal merges. The estimate sums
  /// input sizes adjusted for the fraction of documents to reclaim. Defaults to 5120 MiB
  /// (5 GiB). Negative values are rejected.
  pub fn set_max_merged_segment_mb(&mut self, mut v: f64) -> Result<&mut Self> {
    if v < 0.0 {
      return Err(LuceneError::illegal_argument(format!(
        "maxMergedSegmentMB must be >=0 (got {})",
        v
      )));
    }
    v *= 1024.0 * 1024.0;
    self.max_merged_segment_bytes = if v > i64::MAX as f64 {
      i64::MAX
    } else {
      v as i64
    };
    Ok(self)
  }
  /// Returns the maximum merged segment size in MiB.
  pub fn get_max_merged_segment_mb(&self) -> f64 {
    self.max_merged_segment_bytes as f64 / 1024.0 / 1024.0
  }

  /// Sets the tolerated percentage of deleted documents. The default is 20. The range
  /// check accepts values from 5 through 50 and also permits `NaN`. Lower thresholds
  /// can save disk space by triggering more merges, increasing write amplification
  /// (the number of times each document is written) and therefore CPU and I/O costs.
  pub fn set_deletes_pct_allowed(&mut self, v: f64) -> Result<&mut Self> {
    // NaN passes this range check.
    if !v.is_nan() && !(5.0..=50.0).contains(&v) {
      return Err(LuceneError::illegal_argument(format!(
        "indexPctDeletedTarget must be >= 5.0 and <= 50 (got {})",
        v
      )));
    }
    self.deletes_pct_allowed = v;
    Ok(self)
  }

  /// Returns the current `deletes_pct_allowed` setting.
  pub fn get_deletes_pct_allowed(&self) -> f64 {
    self.deletes_pct_allowed
  }

  /// Sets the floor in MiB, defaulting to 2 MiB. Frequent flushes can create a long tail
  /// of small segments. Normal merges round small inputs up to this size for scoring and
  /// can gather extra inputs below the floor. Full-flush merges require every input to
  /// be smaller than the floor, reducing the segment count before a new point-in-time view.
  pub fn set_floor_segment_mb(&mut self, mut v: f64) -> Result<&mut Self> {
    if v <= 0.0 {
      return Err(LuceneError::illegal_argument(format!(
        "floorSegmentMB must be > 0.0 (got {})",
        v
      )));
    }
    v *= 1024.0 * 1024.0;
    self.floor_segment_bytes = if v > i64::MAX as f64 {
      i64::MAX
    } else {
      v as i64
    };
    Ok(self)
  }

  /// Returns the segment size floor in MiB.
  ///
  /// See also [`TieredMergePolicy::set_floor_segment_mb`].
  pub fn get_floor_segment_mb(&self) -> f64 {
    self.floor_segment_bytes as f64 / (1024.0 * 1024.0)
  }
  /// Sets the deletion threshold for `force_merge_deletes`. An idle segment qualifies only
  /// when its reclaimable percentage is strictly above the threshold. The default is 10%.
  pub fn set_force_merge_deletes_pct_allowed(&mut self, v: f64) -> Result<&mut Self> {
    // NaN passes this range check.
    if !v.is_nan() && !(0.0..=100.0).contains(&v) {
      return Err(LuceneError::illegal_argument(format!(
        "forceMergeDeletesPctAllowed must be between 0.0 and 100.0 inclusive (got {})",
        v
      )));
    }
    self.force_merge_deletes_pct_allowed = v;
    Ok(self)
  }

  /// Returns the current `force_merge_deletes_pct_allowed` setting.
  ///
  /// See also [`TieredMergePolicy::set_force_merge_deletes_pct_allowed`].
  pub fn force_merge_deletes_pct_allowed(&self) -> f64 {
    self.force_merge_deletes_pct_allowed
  }

  /// Sets the segment allowance per tier. Lower values favor more merges and fewer
  /// segments. The default is 10.0. Values below 2.0 are rejected.
  pub fn set_segments_per_tier(&mut self, v: f64) -> Result<&mut Self> {
    if v < 2.0 {
      return Err(LuceneError::illegal_argument(format!(
        "segmentsPerTier must be >= 2.0 (got {})",
        v
      )));
    }
    self.segs_per_tier = v;
    Ok(self)
  }

  /// Returns the permitted number of segments per tier.
  ///
  /// See also [`TieredMergePolicy::set_segments_per_tier`].
  pub fn get_segments_per_tier(&self) -> f64 {
    self.segs_per_tier
  }

  /// Sets the target search concurrency, at least one. The policy aims for comparable
  /// live-document counts across search slices by budgeting more segments and using the
  /// live-document count divided by the target, rounded up, as a merge guideline. Small
  /// candidates can cross this count while growing to the floor size.
  pub fn set_target_search_concurrency(
    &mut self,
    target_search_concurrency: i32,
  ) -> Result<&mut Self> {
    if target_search_concurrency < 1 {
      return Err(LuceneError::illegal_argument(format!(
        "targetSearchConcurrency must be >= 1 (got {})",
        target_search_concurrency
      )));
    }
    self.target_search_concurrency = target_search_concurrency;
    Ok(self)
  }

  /// Returns the target search concurrency.
  pub fn get_target_search_concurrency(&self) -> i32 {
    self.target_search_concurrency
  }
  // Concurrent deletions can change segment sizes during selection. Compute each
  // size once before sorting so every comparison uses the same snapshot.
  fn get_sorted_by_segment_size<'a, D, MC>(
    &self,
    infos: &'a SegmentInfos<D>,
    merge_context: &MC,
  ) -> Result<Vec<SegmentSizeAndDocs<'a, D>>>
  where
    D: Directory,
    MC: MergeContext<D>,
  {
    let mut sorted_by_size = Vec::with_capacity(infos.size());

    for info in infos.iter() {
      sorted_by_size.push(SegmentSizeAndDocs::new(
        info,
        self.size(info, merge_context)?,
        merge_context.num_deletes_to_merge(info)?,
      )?);
    }

    sorted_by_size.sort_by(|o1, o2| {
      // Sort by decreasing adjusted size, then by increasing segment name to break ties.
      let mut cmp = o2.size_in_bytes.cmp(&o1.size_in_bytes);
      if cmp == std::cmp::Ordering::Equal {
        cmp = o1.seg_info.info.name.cmp(&o2.seg_info.info.name);
      }
      cmp
    });

    Ok(sorted_by_size)
  }
  #[allow(clippy::too_many_arguments)]
  fn do_find_merges<MC, D>(
    &self,
    mut sorted_eligible: Vec<SegmentSizeAndDocs<'_, D>>,
    max_merged_segment_bytes: i64,
    merge_factor: i32,
    allowed_seg_count: usize,
    allowed_del_count: i32,
    allowed_doc_count: i32,
    merge_type: MergeType,
    merge_context: &MC,
    max_merge_is_running: bool,
  ) -> Result<Option<DefaultMergeSpecification<D>>>
  where
    MC: MergeContext<D>,
    D: Directory,
  {
    let original_sorted_size = sorted_eligible.len();
    if self.verbose(merge_context) {
      self.message(
        &format!("findMerges: {} segments", original_sorted_size),
        merge_context,
      )?;
    }
    if original_sorted_size == 0 {
      return Ok(None);
    }

    let mut to_be_merged = HashSet::new();
    to_be_merged.reserve(sorted_eligible.len());

    let mut spec = None;
    // Crossing the index-wide deletion threshold can make many large merges
    // eligible together. Select at most one large natural merge per cycle, leaving
    // the others for later. Forced deletion merges may run several at once.
    let mut have_one_large_merge = false;
    let mut candidate: smallvec::SmallVec<SegmentSizeAndDocs<'_, D>, 4> = smallvec::SmallVec::new();
    let mut best: smallvec::SmallVec<SegmentSizeAndDocs<'_, D>, 4> = smallvec::SmallVec::new();

    loop {
      // The caller has already excluded running merges.

      // Also remove inputs selected on earlier iterations of this search.
      sorted_eligible.retain(|s| !to_be_merged.contains(s.seg_info.info.get_id_key()));

      if self.verbose(merge_context) {
        self.message(
          &format!(
            "  allowedSegmentCount={} vs count={} (eligible count={})",
            allowed_seg_count,
            original_sorted_size,
            sorted_eligible.len()
          ),
          merge_context,
        )?;
      }

      if sorted_eligible.is_empty() {
        return Ok(spec);
      }

      let remaining_del_count: i32 = sorted_eligible.iter().map(|c| c.del_count).sum();
      if merge_type == MergeType::Natural
        && sorted_eligible.len() <= allowed_seg_count
        && remaining_del_count <= allowed_del_count
      {
        return Ok(spec);
      }
      // A natural merge is over at least one budget. Forced deletion merges bypass both tests.
      let mut best_score: Option<MergeScoreImpl> = None;
      best.clear();
      let mut best_too_large = false;
      let mut best_merge_bytes = 0;

      for start_idx in 0..sorted_eligible.len() {
        candidate.clear();
        candidate.reserve_exact(std::cmp::min(
          self.max_merge_at_once as usize,
          sorted_eligible.len() - start_idx,
        ));
        let mut hit_too_large = false;
        let mut bytes_this_merge = 0;
        let mut doc_count_this_merge: i64 = 0;

        let mut idx = start_idx;
        while idx < sorted_eligible.len()
                    && candidate.len() < self.max_merge_at_once as usize
                    // While the candidate is below the floor size, allow extra inputs beyond the
                    // merge factor so that tiny segments grow quickly.
                    && (candidate.len() < merge_factor as usize
                    || bytes_this_merge < self.floor_segment_bytes)
                    && bytes_this_merge < max_merged_segment_bytes
                    && (bytes_this_merge < self.floor_segment_bytes
                    || doc_count_this_merge <= allowed_doc_count as i64)
        {
          let seg_size_docs = &sorted_eligible[idx];
          let seg_bytes = seg_size_docs.size_in_bytes;
          let seg_doc_count = seg_size_docs.max_doc - seg_size_docs.del_count;

          if bytes_this_merge + seg_bytes > max_merged_segment_bytes
            || (bytes_this_merge > self.floor_segment_bytes
              && doc_count_this_merge + seg_doc_count as i64 > allowed_doc_count as i64)
          {
            // Only exceeding the byte limit marks a size-limited candidate. Such large
            // outputs may be ineligible for further merges until deletions accumulate.
            hit_too_large |= bytes_this_merge + seg_bytes > max_merged_segment_bytes;
            // Keep an oversized first input as a singleton candidate. With earlier inputs
            // already selected, skip this one and look for smaller segments that fit.
            if !candidate.is_empty() {
              // Try smaller inputs that may still fit. This greedy packing avoids exploring
              // all permutations and can leave some of the budget unused.
              idx += 1;
              continue;
            }
          }

          candidate.push(*seg_size_docs);
          bytes_this_merge += seg_bytes;
          doc_count_this_merge += seg_doc_count as i64;
          idx += 1;
        }
        // The first eligible input is always accepted, even if it fills the candidate by itself.
        debug_assert!(!candidate.is_empty());

        let max_candidate_segment_size = &candidate[0];

        if !hit_too_large
          && merge_type == MergeType::Natural
          && (bytes_this_merge as f64) < max_candidate_segment_size.size_in_bytes as f64 * 1.5
          && (max_candidate_segment_size.del_count as f64)
            < max_candidate_segment_size.max_doc as f64 * self.deletes_pct_allowed / 100.0
        {
          // Require at least 50% growth for a natural candidate that has not hit the byte
          // limit, unless the largest input reaches the deletion threshold. Repeated small
          // additions to one large segment risk quadratic rewrite costs. A burst of deletes
          // can justify rewriting that segment even without a similar-sized new input.
          continue;
        }
        // Rewriting a single segment can only help here if it reclaims deletions.
        if candidate.len() == 1 && max_candidate_segment_size.del_count == 0 {
          continue;
        }
        // Once we have a best candidate, stop at a short tail that did not hit the byte
        // limit. Later starts have fewer remaining inputs to choose from.
        if best_score.is_some() && !hit_too_large && candidate.len() < merge_factor as usize {
          break;
        }

        let score = self.score(&candidate, hit_too_large);
        if self.verbose(merge_context) {
          let candidate_string =
            Self::format_merge_segments(candidate.iter().map(|s| s.seg_info), merge_context)?;
          self.message(
            &format!(
              "  maybe={} score={} {} tooLarge={} size={:.3} MB",
              candidate_string,
              score.score(),
              score.explanation(),
              hit_too_large,
              bytes_this_merge as f64 / 1024.0 / 1024.0
            ),
            merge_context,
          )?;
        }

        // Skip byte-limited candidates when the combined size of running merges reaches
        // our byte limit. TODO: Consider favoring smaller merges in the policy or scheduler.
        if best_score
          .as_ref()
          .is_none_or(|best_score| score.score() < best_score.score())
          && (!hit_too_large || !max_merge_is_running)
        {
          std::mem::swap(&mut candidate, &mut best);
          best_score = Some(score);
          best_too_large = hit_too_large;
          best_merge_bytes = bytes_this_merge;
        }
      }

      if best_score.is_none() {
        return Ok(spec);
      }
      // Apply the large-merge limit only to ordinary selection.
      if !have_one_large_merge || !best_too_large || merge_type == MergeType::ForceMergeDeletes {
        have_one_large_merge |= best_too_large;

        let spec_ref = spec.get_or_insert_with(MergeSpecification::new);
        let merge = OneMerge::new(
          best
            .iter()
            .map(|s| SegmentDocAndID::new(s.seg_info.info.id_key.clone(), s.max_doc)),
        )?;
        spec_ref.add(merge);

        if self.verbose(merge_context) {
          let best_string =
            Self::format_merge_segments(best.iter().map(|s| s.seg_info), merge_context)?;
          let best_score = best_score
            .as_ref()
            .ok_or_else(|| LuceneError::illegal_state("selected merge has no score"))?;
          self.message(
            &format!(
              "  add merge={} size={:.3} MB score={:.3} {}{}",
              best_string,
              best_merge_bytes as f64 / 1024.0 / 1024.0,
              best_score.score(),
              best_score.explanation(),
              if best_too_large { " [max merge]" } else { "" }
            ),
            merge_context,
          )?;
        }
      }
      // Exclude these inputs from the next iteration even if the large-merge limit
      // kept this candidate out of the specification.
      for s in &best {
        to_be_merged.insert(s.seg_info.info.get_id_key());
      }
    }
  }

  fn format_merge_segments<'a, D, MC>(
    segments: impl Iterator<Item = &'a SegmentCommitInfo<D>>,
    merge_context: &MC,
  ) -> Result<String>
  where
    D: Directory + 'a,
    MC: MergeContext<D>,
  {
    let mut formatted = String::new();
    for (i, info) in segments.enumerate() {
      let del = merge_context.num_deleted_docs(info)? - info.get_del_count();
      if i != 0 {
        formatted.push(' ');
      }
      formatted.push_str(&info.to_string_with_pending_del_count(del)?);
    }
    Ok(formatted)
  }

  /// Scores a candidate by skew, estimated output size and fraction of bytes retained.
  /// Lower scores are preferred.
  fn score<D>(
    &self,
    candidate: &[SegmentSizeAndDocs<'_, D>],
    hit_too_large: bool,
  ) -> MergeScoreImpl {
    let first_size = candidate[0].size_in_bytes;
    let first_size_floored = self.floor_size(first_size);
    let mut tot_before_merge_bytes = candidate[0].size_in_seg;
    let mut tot_after_merge_bytes = first_size;
    let mut tot_after_merge_bytes_floored = first_size_floored;

    for info in &candidate[1..] {
      let seg_bytes = info.size_in_bytes;
      tot_after_merge_bytes += seg_bytes;
      tot_after_merge_bytes_floored += self.floor_size(seg_bytes);
      tot_before_merge_bytes += info.size_in_seg;
    }

    // Estimate skew by dividing the largest floored segment size by
    // the total floored size. Equal inputs give 1 / input count. A ratio
    // near one means repeatedly rewriting a large segment for small
    // additions, which can lead to quadratic merge cost.
    let skew: f64 = if hit_too_large {
      // Treat a byte-limited merge as balanced at the effective merge factor. Such a
      // large output is unlikely to cascade into another merge soon.
      let merge_factor = std::cmp::min(self.max_merge_at_once, self.segs_per_tier as i32);
      1.0 / (merge_factor as f64)
    } else {
      (first_size_floored as f64) / (tot_after_merge_bytes_floored as f64)
    };

    // Start with skew so a more balanced merge has a lower cost.
    let mut merge_score = skew;

    // The small exponent mildly favors smaller outputs. A large size penalty would
    // favor poor combinations of small segments over good larger merges.
    merge_score *= (tot_after_merge_bytes as f64).powf(0.05);

    // Square the estimated fraction of bytes retained to reward reclaiming deletions.
    let non_del_ratio = (tot_after_merge_bytes as f64) / (tot_before_merge_bytes as f64);
    merge_score *= non_del_ratio.powf(2.0);

    let final_merge_score = merge_score;

    MergeScoreImpl {
      final_merge_score,
      skew,
      non_del_ratio,
    }
  }
  pub(crate) fn get_max_allowed_docs(&self, total_max_doc: i32, total_del_docs: i32) -> i32 {
    let v = total_max_doc - total_del_docs;
    v / self.target_search_concurrency + i32::from(v % self.target_search_concurrency > 0)
  }

  fn floor_size(&self, bytes: i64) -> i64 {
    std::cmp::max(self.floor_segment_bytes, bytes)
  }
}
pub struct SegmentCommitInfoMeta<'a, D> {
  pub(crate) seg_info: &'a SegmentCommitInfo<D>,
  pub(crate) max_doc: i32,
}
impl<'a, D> SegmentCommitInfoMeta<'a, D> {
  fn new(seg_info: &'a SegmentCommitInfo<D>, max_doc: i32) -> Self {
    Self { seg_info, max_doc }
  }
}
#[derive(Clone)]
pub struct SegmentDocAndID {
  pub(crate) seg_id: Arc<str>,
  pub(crate) max_doc: i32,
}
impl SegmentDocAndID {
  pub(crate) fn new<S: Into<Arc<str>>>(seg_id: S, max_doc: i32) -> Self {
    Self {
      seg_id: seg_id.into(),
      max_doc,
    }
  }
}

impl Display for TieredMergePolicy {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "[{}: maxMergeAtOnce={}, maxMergedSegmentMB={}, floorSegmentMB={}, \
forceMergeDeletesPctAllowed={}, segmentsPerTier={}, maxCFSSegmentSizeMB={}, \
noCFSRatio={}, deletesPctAllowed={}, targetSearchConcurrency={}",
      std::any::type_name::<Self>()
        .rsplit("::")
        .next()
        .unwrap_or("TieredMergePolicy"),
      self.max_merge_at_once,
      self.max_merged_segment_bytes as f64 / 1024.0 / 1024.0,
      self.floor_segment_bytes as f64 / 1024.0 / 1024.0,
      self.force_merge_deletes_pct_allowed,
      self.segs_per_tier,
      self.base.get_max_cfs_segment_size_mb(),
      self.base.get_no_cfs_ratio(),
      self.deletes_pct_allowed,
      self.target_search_concurrency,
    )
  }
}

impl<D> MergePolicy<D> for TieredMergePolicy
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
    _merge_trigger: MergeTrigger,
    infos: &SegmentInfos<D>,
    inner: Option<&Inner<D>>,
    merge_context: &MC,
  ) -> Result<Option<DefaultMergeSpecification<D>>>
  where
    MC: MergeContext<D>,
  {
    // Snapshot adjusted sizes before sorting and report segment details when verbose.
    let mut tot_index_bytes: i64 = 0;
    let mut min_segment_bytes: i64 = i64::MAX;

    let mut total_del_docs: i32 = 0;
    let mut total_max_doc: i32 = 0;

    let mut merging_bytes: i64 = 0;

    let merging = merge_context.get_merging_segments(inner);
    let mut sorted_infos = self.get_sorted_by_segment_size(infos, merge_context)?;
    if self.verbose(merge_context) {
      for seg in &sorted_infos {
        let mut extra = if merging.contains(seg.seg_info.info.get_id_key()) {
          " [merging]".to_string()
        } else {
          String::new()
        };
        if seg.size_in_bytes >= self.max_merged_segment_bytes {
          extra.push_str(" [skip: too large]");
        } else if seg.size_in_bytes < self.floor_segment_bytes {
          extra.push_str(" [floored]");
        }
        self.message(
          &format!(
            "  seg={} size={:.3} MB{}",
            self.seg_string(merge_context, std::slice::from_ref(seg.seg_info))?,
            seg.size_in_bytes as f64 / 1024.0 / 1024.0,
            extra
          ),
          merge_context,
        )?;
      }
    }
    sorted_infos.retain(|seg| {
      let seg_bytes = seg.size_in_bytes;

      min_segment_bytes = std::cmp::min(seg_bytes, min_segment_bytes);
      tot_index_bytes += seg_bytes;

      if merging.contains(seg.seg_info.info.get_id_key()) {
        merging_bytes += seg_bytes;
        // if this segment is merging, then its deletes are being reclaimed already.
        // only count live docs in the total max doc
        total_max_doc += seg.max_doc - seg.del_count;
        false
      } else {
        total_del_docs += seg.del_count;
        total_max_doc += seg.max_doc;
        true
      }
    });

    debug_assert!(total_max_doc >= 0);
    debug_assert!(total_del_docs >= 0);

    let total_del_pct = 100.0 * total_del_docs as f64 / total_max_doc as f64;
    let mut allowed_del_count = (self.deletes_pct_allowed * total_max_doc as f64 / 100.0) as i32;
    // Remove exempt large segments from both the remaining byte budget and the deletion
    // allowance. Keep their count for the concurrency adjustment.
    let mut too_big_count = 0;
    // Give large eligible segments a whole slot before budgeting the smaller tiers.
    let mut concurrency_count = 0;
    let mut allowed_seg_count: f64 = 0.0;
    // Exclude segments larger than half the maximum unless both the index and
    // the segment exceed the permitted deletion percentage.
    sorted_infos.retain(|seg| {
      let seg_del_pct = 100.0 * seg.del_count as f64 / seg.max_doc as f64;

      if seg.size_in_bytes > self.max_merged_segment_bytes / 2
        && (total_del_pct <= self.deletes_pct_allowed || seg_del_pct <= self.deletes_pct_allowed)
      {
        too_big_count += 1;
        tot_index_bytes -= seg.size_in_bytes;
        allowed_del_count -= seg.del_count;
        false
      } else if concurrency_count + too_big_count < self.target_search_concurrency - 1 {
        // Count exempt segments toward the first target_search_concurrency - 1 slots.
        // Charge a full slot for this eligible segment and remove its bytes from tier costing.
        concurrency_count += 1;
        allowed_seg_count += 1.0;
        tot_index_bytes -= seg.size_in_bytes;
        true
      } else {
        true
      }
    });

    allowed_del_count = std::cmp::max(0, allowed_del_count);

    let merge_factor = std::cmp::min(self.max_merge_at_once, self.segs_per_tier as i32);
    // Compute max allowed segments for the remainder of the index
    let mut level_size = std::cmp::max(min_segment_bytes, self.floor_segment_bytes);
    let mut bytes_left = tot_index_bytes;

    loop {
      let seg_count_level = bytes_left as f64 / level_size as f64;
      if seg_count_level < self.segs_per_tier || level_size == self.max_merged_segment_bytes {
        allowed_seg_count += seg_count_level.ceil();
        break;
      }
      allowed_seg_count += self.segs_per_tier;
      bytes_left = (bytes_left as f64 - self.segs_per_tier * level_size as f64) as i64;
      level_size = std::cmp::min(
        self.max_merged_segment_bytes,
        level_size * merge_factor as i64,
      );
    }
    // Keep at least one tier’s allowance even if the entire index fits below the floor.

    allowed_seg_count = CoreHelper::max_f64(allowed_seg_count, self.segs_per_tier);
    // After counting exempt segments, allow enough slots to reach the concurrency target.
    // Excess deletions may still trigger a merge within this segment budget.
    allowed_seg_count = CoreHelper::max_f64(
      allowed_seg_count,
      (self.target_search_concurrency - too_big_count) as f64,
    );

    let allowed_doc_count = self.get_max_allowed_docs(total_max_doc, total_del_docs);
    if self.verbose(merge_context) && too_big_count > 0 {
      self.message(
        &format!("  allowedSegmentCount={} vs count={} (eligible count={}) tooBigCount= {}  allowedDocCount={} vs doc count={}",
          allowed_seg_count, infos.size(), sorted_infos.len(), too_big_count, allowed_doc_count, infos.total_max_doc()?),
        merge_context,
      )?;
    }

    self.do_find_merges(
      sorted_infos,
      self.max_merged_segment_bytes,
      merge_factor,
      allowed_seg_count as usize,
      allowed_del_count,
      allowed_doc_count,
      MergeType::Natural,
      merge_context,
      merging_bytes >= self.max_merged_segment_bytes,
    )
  }

  fn find_forced_merges<MC>(
    &self,
    infos: &SegmentInfos<D>,
    max_segment_count: usize,
    segments_to_merge: &HashMap<String, Option<bool>>,
    inner: Option<&Inner<D>>,
    merge_context: &MC,
  ) -> Result<Option<DefaultMergeSpecification<D>>>
  where
    MC: MergeContext<D>,
  {
    if self.verbose(merge_context) {
      self.message(
        &format!(
          "findForcedMerges maxSegmentCount={} infos={} segmentsToMerge={:?}",
          max_segment_count,
          self.seg_string(merge_context, infos.iter())?,
          segments_to_merge
        ),
        merge_context,
      )?;
    }
    let mut sorted_size_and_docs = self.get_sorted_by_segment_size(infos, merge_context)?;

    let mut total_merge_bytes: i64 = 0;
    let merging = merge_context.get_merging_segments(inner);
    let mut force_merge_running = false;
    // Keep segments selected for the forced merge that are not already merging.
    // Use their combined size to estimate the output size needed for the target.
    sorted_size_and_docs.retain(|seg| {
      let seg_id = seg.seg_info.info.get_id_key();
      let is_original = segments_to_merge.get(seg_id).copied();
      if let Some(Some(_)) = is_original {
        if merging.contains(seg_id) {
          force_merge_running = true;
          false
        } else {
          total_merge_bytes += seg.size_in_bytes;
          true
        }
      } else {
        false
      }
    });

    let mut max_merge_bytes = self.max_merged_segment_bytes;

    // A single output has no normal byte cap. For a finite target above one, start with
    // the larger of the normal limit and the estimated average output size.
    if max_segment_count == 1 {
      max_merge_bytes = i64::MAX;
    } else if max_segment_count != i32::MAX as usize {
      max_merge_bytes = std::cmp::max(
        ((total_merge_bytes as f64) / (max_segment_count as f64)) as i64,
        self.max_merged_segment_bytes,
      );
      // Allow 25% extra space because segment sizes rarely pack exactly into the
      // target number of outputs. This reduces the chance of another merge pass.
      max_merge_bytes = (max_merge_bytes as f64 * 1.25) as i64;
    }

    let mut found_deletes = false;

    sorted_size_and_docs.retain(|seg| {
      let is_original = segments_to_merge
        .get(seg.seg_info.info.get_id_key())
        .copied();

      if seg.del_count != 0 {
        // Keep segments with deletions regardless of size. Only deletions in an original
        // input prevent the early exit when the count target has already been met.
        if matches!(is_original, Some(Some(true))) {
          found_deletes = true;
        }
        return true;
      }

      // With no segment-count target, skip clean outputs of earlier forced merges.
      if max_segment_count == i32::MAX as usize && matches!(is_original, Some(Some(false))) {
        return false;
      }

      // For a finite target, skip clean inputs already at or above the adjusted limit.
      if max_segment_count != i32::MAX as usize && seg.size_in_bytes >= max_merge_bytes {
        return false;
      }

      true
    });

    // Nothing to merge this round.
    if sorted_size_and_docs.is_empty() {
      return Ok(None);
    }
    let sorted_size_and_docs_len = sorted_size_and_docs.len();
    // Check whether the target is already met only if no original input still has deletions.
    if !found_deletes {
      let info_zero = sorted_size_and_docs[0].seg_info;
      let info_zero_id = info_zero.info.get_id_key();

      let already = if max_segment_count != i32::MAX as usize
        && max_segment_count > 1
        && sorted_size_and_docs_len <= max_segment_count
      {
        true
      } else {
        max_segment_count == 1
          && sorted_size_and_docs_len == 1
          && (segments_to_merge.get(info_zero_id).is_some()
            || self.has_merged(infos, info_zero, merge_context)?)
      };

      if already {
        if self.verbose(merge_context) {
          self.message("already merged", merge_context)?;
        }
        return Ok(None);
      }
    }

    if self.verbose(merge_context) {
      let eligible = std::fmt::from_fn(|f| {
        f.debug_list()
          .entries(
            sorted_size_and_docs
              .iter()
              .map(|seg| seg.seg_info.info.name.as_ref()),
          )
          .finish()
      });
      self.message(&format!("eligible={eligible}"), merge_context)?;
    }
    let starting_segment_count = sorted_size_and_docs.len();
    if force_merge_running {
      // Defer the entire selection while a requested segment is merging. A second request
      // that includes newly indexed segments cannot schedule those additions in this pass.
      return Ok(None);
    }

    // This is the special case of merging down to one segment
    if max_segment_count == 1 && total_merge_bytes < max_merge_bytes {
      let mut spec = DefaultMergeSpecification::new();
      spec.add(OneMerge::new(sorted_size_and_docs.iter().map(|s| {
        SegmentDocAndID::new(s.seg_info.info.id_key.clone(), s.max_doc)
      }))?);
      return Ok(Some(spec));
    }

    let mut spec: Option<DefaultMergeSpecification<D>> = None;

    let mut index = starting_segment_count.checked_sub(1);
    let mut resulting_segments = starting_segment_count;
    let mut candidate: smallvec::SmallVec<SegmentCommitInfoMeta<'_, D>, 4> =
      smallvec::SmallVec::with_capacity(starting_segment_count);

    loop {
      candidate.clear();
      let mut current_candidate_bytes: i64 = 0;

      while let Some(current_index) = index {
        if resulting_segments <= max_segment_count {
          break;
        }
        let sorted_size_and_doc = &sorted_size_and_docs[current_index];
        let initial_candidate_size = candidate.len();
        let current_segment_size = sorted_size_and_doc.size_in_seg;
        // Visit candidates from the smallest adjusted size up, but pack using the original
        // on-disk bytes. Accept a pair even over budget so the merge can make progress.
        if current_candidate_bytes + current_segment_size <= max_merge_bytes
          || initial_candidate_size < 2
        {
          candidate.push(SegmentCommitInfoMeta::new(
            sorted_size_and_doc.seg_info,
            sorted_size_and_doc.max_doc,
          ));
          index = current_index.checked_sub(1);
          current_candidate_bytes += current_segment_size;
          if initial_candidate_size > 0 {
            // The first input replaces itself. Each additional input saves one segment.
            resulting_segments -= 1;
          }
        } else {
          break;
        }
      }

      let candidate_size = candidate.len();

      // A running forced merge already returned above, so the 70% condition cannot
      // restrict this path. Emit only candidates with at least two inputs.
      if candidate_size > 1
        && (!force_merge_running
          || (current_candidate_bytes as f64) > 0.7 * (max_merge_bytes as f64))
      {
        let merge = OneMerge::from_meta(candidate.as_ref())?;
        if self.verbose(merge_context) {
          let candidate_string =
            Self::format_merge_segments(candidate.iter().map(|s| s.seg_info), merge_context)?;
          self.message(&format!("add merge={candidate_string}"), merge_context)?;
        }

        let spec_ref = spec.get_or_insert_with(DefaultMergeSpecification::new);
        spec_ref.add(merge);
      } else {
        return Ok(spec);
      }
    }
  }

  fn find_forced_deletes_merges<MC>(
    &self,
    infos: &SegmentInfos<D>,
    inner: Option<&Inner<D>>,
    merge_context: &MC,
  ) -> Result<Option<DefaultMergeSpecification<D>>>
  where
    MC: MergeContext<D>,
  {
    if self.verbose(merge_context) {
      self.message(
        &format!(
          "findForcedDeletesMerges infos={} forceMergeDeletesPctAllowed={}",
          self.seg_string(merge_context, infos.iter())?,
          self.force_merge_deletes_pct_allowed
        ),
        merge_context,
      )?;
    }
    let merging = merge_context.get_merging_segments(inner);
    // Count reclaimable deletes across all segments. Skip sorting and candidate selection
    // if no idle segment strictly exceeds the forced deletion threshold.
    let mut have_work = false;
    let mut total_del_count: i32 = 0;

    for info in infos.iter() {
      let del_count = merge_context.num_deletes_to_merge(info)?;
      debug_assert!(assert_del_count(del_count, info)?);
      total_del_count += del_count;

      let pct_deletes = 100.0 * (del_count as f64) / (info.info.max_doc()? as f64);
      have_work = have_work
        || (pct_deletes > self.force_merge_deletes_pct_allowed
          && !merging.contains(info.info.get_id_key()));
    }

    if !have_work {
      return Ok(None);
    }

    let mut sorted_infos = self.get_sorted_by_segment_size(infos, merge_context)?;

    sorted_infos.retain(|seg| {
      let pct_deletes = 100.0 * (seg.del_count as f64 / seg.max_doc as f64);
      !(merging.contains(seg.seg_info.info.get_id_key())
        || pct_deletes <= self.force_merge_deletes_pct_allowed)
    });

    if self.verbose(merge_context) {
      let eligible = std::fmt::from_fn(|f| {
        f.debug_list()
          .entries(
            sorted_infos
              .iter()
              .map(|seg| seg.seg_info.info.name.as_ref()),
          )
          .finish()
      });
      self.message(&format!("eligible={eligible}"), merge_context)?;
    }
    self.do_find_merges(
      sorted_infos,
      self.max_merged_segment_bytes,
      i32::MAX,
      usize::MAX,
      0,
      self.get_max_allowed_docs(infos.total_max_doc()?, total_del_count),
      MergeType::ForceMergeDeletes,
      merge_context,
      false,
    )
  }

  fn size<MC>(&self, info: &SegmentCommitInfo<D>, merge_context: &MC) -> Result<i64>
  where
    MC: MergeContext<D>,
  {
    size(info, merge_context)
  }

  fn max_full_flush_merge_size(&self) -> i64 {
    self.floor_segment_bytes
  }
}
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum MergeType {
  Natural,
  #[allow(dead_code)]
  ForceMerge,
  ForceMergeDeletes,
}
struct SegmentSizeAndDocs<'a, D> {
  seg_info: &'a SegmentCommitInfo<D>,
  /// Estimated bytes after reclaiming the deletions reported by the merge context.
  size_in_bytes: i64,
  /// Original segment bytes used for the retained-byte ratio and forced-merge packing.
  size_in_seg: i64,
  del_count: i32,
  max_doc: i32,
}

impl<D> Copy for SegmentSizeAndDocs<'_, D> {}

impl<D> Clone for SegmentSizeAndDocs<'_, D> {
  fn clone(&self) -> Self {
    *self
  }
}

impl<'a, D> SegmentSizeAndDocs<'a, D>
where
  D: Directory,
{
  fn new(info: &'a SegmentCommitInfo<D>, size_in_bytes: i64, seg_del_count: i32) -> Result<Self> {
    let max_doc = info.info.max_doc()?;
    Ok(Self {
      seg_info: info,
      size_in_bytes,
      size_in_seg: info.size_in_bytes()?,
      del_count: seg_del_count,
      max_doc,
    })
  }
}
/// Holds score and explanation for a single candidate merge.
pub(crate) trait MergeScore {
  /// Returns the score for this merge candidate; lower scores are better.
  fn score(&self) -> f64;

  /// Human readable explanation of how the merge got this score.
  fn explanation(&self) -> String;
}
struct MergeScoreImpl {
  final_merge_score: f64,
  skew: f64,
  non_del_ratio: f64,
}

impl MergeScore for MergeScoreImpl {
  fn score(&self) -> f64 {
    self.final_merge_score
  }

  fn explanation(&self) -> String {
    format!(
      "skew={:.3} nonDelRatio={:.3}",
      self.skew, self.non_del_ratio
    )
  }
}
