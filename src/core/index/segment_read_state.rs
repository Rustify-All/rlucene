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
use std::borrow::Cow;
use std::sync::Arc;

/// Shared inputs for opening the codec files of one segment or generation.
pub struct SegmentReadState<'a, D> {
  /// Directory where this segment is read from.
  pub directory: &'a D,

  /// Metadata for the fields relevant to this reader. An update generation may
  /// contain just one field.
  pub field_infos: Arc<FieldInfos>,

  /// I/O context to use when opening input files.
  pub context: &'a IOContext,

  /// File-name suffix selecting a format or update generation. The base files
  /// can use an empty suffix.
  pub segment_suffix: Cow<'a, str>,
}

impl<'a, D> SegmentReadState<'a, D> {
  /// Creates a SegmentReadState with an empty segment suffix.
  pub fn new(directory: &'a D, field_infos: Arc<FieldInfos>, context: &'a IOContext) -> Self {
    Self::with_suffix(directory, field_infos, context, "")
  }

  /// Creates a read state with a borrowed or owned suffix.
  pub fn with_suffix<S>(
    directory: &'a D,
    field_infos: Arc<FieldInfos>,
    context: &'a IOContext,
    segment_suffix: S,
  ) -> Self
  where
    S: Into<Cow<'a, str>>,
  {
    Self {
      directory,
      field_infos,
      context,
      segment_suffix: segment_suffix.into(),
    }
  }

  pub(crate) fn with_file_name<R>(
    &self,
    segment_name: &str,
    extension: &str,
    use_name: impl FnOnce(&str) -> R,
  ) -> R {
    crate::core::index::IndexFileNames::with_segment_file_name(
      segment_name,
      &self.segment_suffix,
      extension,
      use_name,
    )
  }

  /// Reuses the directory, field metadata and I/O context with a different borrowed suffix.
  pub fn copy_with_suffix(other: &SegmentReadState<'a, D>, segment_suffix: &'a str) -> Self {
    Self {
      directory: other.directory,
      field_infos: other.field_infos.clone(),
      context: other.context,
      segment_suffix: Cow::Borrowed(segment_suffix),
    }
  }
}
