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
use std::fmt::Display;
use std::sync::Arc;

use crate::core::codecs::doc_values_consumer::DocValuesConsumer;
use crate::core::codecs::doc_values_producer::DocValuesProducer;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::segment_read_state::SegmentReadState;
use crate::core::index::segment_write_state::SegmentWriteState;
use crate::core::store::directory::Directory;
use crate::core::store::{IndexInput, IndexOutput};
use crate::core::util::HasIdentity;
use crate::core::util::error::lucene_error::Result;

/// Reads and writes per-document values for a segment. The consumer and
/// producer types are specific to the directory's output and input types.
///
/// A per-field codec records the format name in the segment. Keep that
/// name stable and make the reader available through [`Self::for_name`]
/// for as long as an index can contain segments written in this format.
pub trait DocValuesFormat: Display + HasIdentity {
  /// Returns this doc values format's name.
  fn get_name(&self) -> &str;

  type DocValuesConsumer<T: IndexOutput>: DocValuesConsumer<IndexOutput = T>;
  /// Returns a [`DocValuesConsumer`] to write doc values to the index.
  fn fields_consumer<D1, D2>(
    &self,
    state: &SegmentWriteState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::DocValuesConsumer<D1::IndexOutput>>
  where
    D1: Directory;

  type DocValuesProducer<T: IndexInput>: DocValuesProducer;
  /// Opens a [`DocValuesProducer`] for the segment's doc values.
  ///
  /// Keep all required files open on return. If a file disappears before it
  /// can be opened, propagate the I/O error. When opening the latest commit,
  /// segment discovery retries the open only if it finds a newer segments
  /// generation. Otherwise it returns the original I/O error. Opening a
  /// specific commit does not follow newer generations.
  fn fields_producer<D1, D2>(
    &self,
    state: &SegmentReadState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::DocValuesProducer<D1::IndexInput>>
  where
    D1: Directory;

  /// Looks up a format by name.
  fn for_name(name: &str) -> Result<Arc<Self>>
  where
    Self: Sized;
}
