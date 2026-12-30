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
use crate::core::index::segment_commit_info::SegmentCommitInfo;
use crate::core::store::IOContext;
use crate::core::store::directory::Directory;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashSet;

/// Format for live/deleted documents
pub trait LiveDocsFormat {
  type Bits: Bits;
  /// Reads the deletion generation recorded in `info` from `dir` using
  /// the supplied I/O context. Each set bit identifies a live document.
  fn read_live_docs<D, D2>(
    &self,
    dir: &D2,
    info: &SegmentCommitInfo<D>,
    context: &IOContext,
  ) -> Result<Self::Bits>
  where
    D2: Directory;

  /// Writes the complete live-document bit set to `dir` using the next
  /// deletion generation from [`SegmentCommitInfo::get_next_del_gen`].
  /// `new_del_count` counts only the deletions added since the preceding
  /// generation. The bit set also reflects the earlier deletions.
  fn write_live_docs<D, T, D2>(
    &self,
    bits: &T,
    dir: &D2,
    info: &SegmentCommitInfo<D>,
    new_del_count: i32,
    context: &IOContext,
  ) -> Result<()>
  where
    T: Bits,
    D2: Directory;

  /// Adds the live-document files referenced by `info` to `files`. A
  /// segment without a deletion generation has no such file.
  fn files<D>(&self, info: &SegmentCommitInfo<D>, files: &mut HashSet<String>) -> Result<()>;
}
