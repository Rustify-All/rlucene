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
use crate::core::index::field_infos::FieldInfos;
use crate::core::store::IOContext;
use crate::core::store::directory::Directory;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::info_stream::InfoStreamMT;
use std::sync::Arc;

/// Parameters and deletion state shared by the codecs writing a segment.
pub struct SegmentWriteState<'a, D> {
  /// InfoStream used for debugging messages.
  pub info_stream: InfoStreamMT,

  /// Directory where this segment will be written to.
  pub directory: &'a D,

  /// Metadata for the fields being written. A DocValues update can supply a subset.
  pub field_infos: Arc<FieldInfos>,

  /// Hard deletions recorded during the flush.
  pub del_count_on_flush: i32,

  /// Soft-deleted documents that were not also hard-deleted during the flush.
  pub soft_del_count_on_flush: i32,

  /// Optional hard live-document mask. Soft deletes alone do not require this mask.
  pub live_docs: Option<Arc<FixedBitSet>>,

  /// Suffix used to derive codec file names. Per-field formats use it to keep files
  /// separate, and updates use a base-36 generation. Preserve the suffix when
  /// constructing file names with `IndexFileNames::segment_file_name`.
  ///
  /// The debug check in `with_suffix` accepts an empty string, two underscore-separated
  /// parts or a generation that parses as a base-36 `i64`.
  pub segment_suffix: String,

  /// I/O context to pass to [`Directory::create_output`].
  pub context: &'a IOContext,
}

impl<'a, D> SegmentWriteState<'a, D> {
  /// Creates an instance without a suffix.
  pub(crate) fn new(
    info_stream: InfoStreamMT,
    directory: &'a D,
    field_infos: Arc<FieldInfos>,
    context: &'a IOContext,
  ) -> Self {
    Self::with_suffix(info_stream, directory, field_infos, context, "")
  }

  /// Creates an instance with a segment suffix.
  pub(crate) fn with_suffix<S>(
    info_stream: InfoStreamMT,
    directory: &'a D,
    field_infos: Arc<FieldInfos>,
    context: &'a IOContext,
    segment_suffix: S,
  ) -> Self
  where
    S: AsRef<str> + Into<String>,
  {
    debug_assert!(Self::assert_segment_suffix(segment_suffix.as_ref()));
    Self {
      info_stream,
      directory,
      field_infos,
      context,
      segment_suffix: segment_suffix.into(),
      del_count_on_flush: 0,
      soft_del_count_on_flush: 0,
      live_docs: None,
    }
  }

  pub(crate) fn create_segment_output(
    &self,
    segment_name: &str,
    extension: &str,
  ) -> Result<D::IndexOutput>
  where
    D: Directory,
  {
    crate::core::index::IndexFileNames::with_segment_file_name(
      segment_name,
      &self.segment_suffix,
      extension,
      |name| self.directory.create_output(name, self.context),
    )
  }

  /// Copies the deletion counts and shares the directory, field metadata, live mask
  /// and I/O context. The supplied suffix replaces the original one.
  pub fn copy_with_suffix<S>(state: &SegmentWriteState<'a, D>, segment_suffix: S) -> Self
  where
    S: Into<String>,
  {
    let segment_suffix = segment_suffix.into();
    Self {
      info_stream: state.info_stream.clone(),
      directory: state.directory,
      field_infos: Arc::clone(&state.field_infos),
      context: state.context,
      segment_suffix,
      del_count_on_flush: state.del_count_on_flush,
      soft_del_count_on_flush: state.soft_del_count_on_flush,
      live_docs: state.live_docs.clone(),
    }
  }
  // Used by the debug assertion in with_suffix. A two-part suffix needs exactly
  // one underscore. A single nonempty part must parse as a base-36 generation.
  fn assert_segment_suffix(suffix: &str) -> bool {
    if suffix.is_empty() {
      return true;
    }

    let mut parts = suffix.split('_');
    parts.next();
    match (parts.next(), parts.next()) {
      (Some(_), None) => true,
      (None, None) => i64::from_str_radix(suffix, 36).is_ok(),
      // More than two suffix components are invalid.
      _ => false,
    }
  }
}
