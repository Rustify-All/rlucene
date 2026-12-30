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
use crate::core::index::log_merge_policy::{
  DEFAULT_MAX_MERGE_DOCS, DEFAULT_MERGE_FACTOR, LogMergePolicy, LogMergePolicyBase, size_bytes,
};
use crate::core::index::merge_policy::{
  DEFAULT_MAX_CFS_SEGMENT_SIZE, DEFAULT_NO_CFS_RATIO, MergeContext, MergePolicyBase,
};
use crate::core::index::segment_commit_info::SegmentCommitInfo;
use crate::core::store::directory::Directory;
use crate::core::util::error::lucene_error::Result;
/// Size metric and defaults for a logarithmic merge policy based on segment file bytes.
/// By default the estimate discounts the fraction of documents a merge would delete.
#[derive(Clone)]
pub struct LogByteSizeMergePolicy;
impl LogByteSizeMergePolicy {
  /// Default level floor in MiB. See [`LogMergePolicy::set_min_merge_mb`].
  pub const DEFAULT_MIN_MERGE_MB: f64 = 1.6;

  /// Default upper bound in MiB on the combined size of a natural merge.
  /// See [`LogMergePolicy::set_max_merge_mb`].
  pub const DEFAULT_MAX_MERGE_MB: f64 = 2048.0;

  /// Default per-input limit for forced merges, effectively unlimited after conversion
  /// to bytes. See [`LogMergePolicy::set_max_merge_mb_for_forced_merge`].
  pub const DEFAULT_MAX_MERGE_MB_FOR_FORCED_MERGE: f64 = i64::MAX as f64;
}
impl LogMergePolicyBase for LogByteSizeMergePolicy {
  fn size<D, MC>(
    &self,
    info: &SegmentCommitInfo<D>,
    merge_context: &MC,
    calibrate_size_by_deletes: bool,
  ) -> Result<i64>
  where
    D: Directory,
    MC: MergeContext<D>,
  {
    size_bytes(info, merge_context, calibrate_size_by_deletes)
  }
}
impl LogMergePolicy<LogByteSizeMergePolicy> {
  pub fn log_bytes_size() -> Self {
    let base = MergePolicyBase::new(DEFAULT_NO_CFS_RATIO, DEFAULT_MAX_CFS_SEGMENT_SIZE);
    let mut mp = LogMergePolicy {
      merge_factor: DEFAULT_MERGE_FACTOR,
      min_merge_size: 0,
      max_merge_size: 0,
      max_merge_size_for_forced_merge: i64::MAX,
      max_merge_docs: DEFAULT_MAX_MERGE_DOCS,
      calibrate_size_by_deletes: true,
      target_search_concurrency: 1,
      base,
      sub: LogByteSizeMergePolicy,
    };

    mp.min_merge_size = (LogByteSizeMergePolicy::DEFAULT_MIN_MERGE_MB * 1024.0 * 1024.0) as i64;
    mp.max_merge_size = (LogByteSizeMergePolicy::DEFAULT_MAX_MERGE_MB * 1024.0 * 1024.0) as i64;

    // The oversized floating-point limit saturates to i64::MAX when converted to bytes.
    mp.max_merge_size_for_forced_merge =
      (LogByteSizeMergePolicy::DEFAULT_MAX_MERGE_MB_FOR_FORCED_MERGE * 1024.0 * 1024.0) as i64;

    mp
  }
  /// Sets the maximum combined size in MiB of a natural merge. A candidate can reach
  /// this limit exactly. The document limit from [`LogMergePolicy::set_max_merge_docs`]
  /// can stop it earlier. Smaller limits favor shorter merges during interactive
  /// indexing. Larger limits allow batch indexing to consolidate more segments.
  pub fn set_max_merge_mb(&mut self, mb: f64) {
    self.max_merge_size = (mb * 1024.0 * 1024.0) as i64;
  }

  /// Returns the natural merge size limit in MiB. See [`Self::set_max_merge_mb`].
  pub fn get_max_merge_mb(&self) -> f64 {
    (self.max_merge_size as f64) / 1024.0 / 1024.0
  }

  /// Sets the per-segment limit in MiB for forced merges. A segment exceeding the
  /// limit separates the eligible runs on either side. Even a request to merge to
  /// one segment can therefore leave multiple segments.
  pub fn set_max_merge_mb_for_forced_merge(&mut self, mb: f64) {
    self.max_merge_size_for_forced_merge = (mb * 1024.0 * 1024.0) as i64;
  }

  /// Returns the forced merge input limit in MiB.
  /// See [`Self::set_max_merge_mb_for_forced_merge`].
  pub fn get_max_merge_mb_for_forced_merge(&self) -> f64 {
    (self.max_merge_size_for_forced_merge as f64) / 1024.0 / 1024.0
  }

  /// Sets the level floor in MiB. When the largest remaining segment is at or below
  /// the floor, a wider range of sizes can share a level. A higher floor can reduce
  /// the tail of small segments at the cost of more merging during indexing.
  pub fn set_min_merge_mb(&mut self, mb: f64) {
    self.min_merge_size = (mb * 1024.0 * 1024.0) as i64;
  }

  /// Returns the level floor in MiB. See [`Self::set_min_merge_mb`].
  pub fn get_min_merge_mb(&self) -> f64 {
    (self.min_merge_size as f64) / 1024.0 / 1024.0
  }
}
