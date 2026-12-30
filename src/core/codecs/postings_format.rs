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
use crate::core::codecs::fields_consumer::FieldsConsumer;
use crate::core::codecs::fields_producer::FieldsProducer;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::segment_read_state::SegmentReadState;
use crate::core::index::segment_write_state::SegmentWriteState;
use crate::core::store::directory::Directory;
use crate::core::store::{IndexInput, IndexOutput};
use crate::core::util::HasIdentity;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;
/// Reads and writes the terms, postings and proximity data of a segment.
/// The concrete input and output types follow the directory used to open it.
///
/// The format name identifies the reader for previously written fields.
/// A new choice of format for future segments must still allow older
/// segments to be read by name through [`Self::for_name`].
pub trait PostingsFormat: HasIdentity {
  /// Returns this postings format's name.
  fn get_name(&self) -> &str;

  type FieldsConsumer<O: IndexOutput>: FieldsConsumer;
  /// Creates a consumer for a new segment.
  fn fields_consumer<D1, D2>(
    &self,
    state: &SegmentWriteState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::FieldsConsumer<D1::IndexOutput>>
  where
    D1: Directory;
  type FieldsProducer<T: IndexInput>: FieldsProducer;
  /// Opens a [`FieldsProducer`] for the segment's postings.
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
  ) -> Result<Self::FieldsProducer<D1::IndexInput>>
  where
    D1: Directory;

  /// Looks up a format by name.
  fn for_name(name: &str) -> Result<Arc<Self>>
  where
    Self: Sized;
}
