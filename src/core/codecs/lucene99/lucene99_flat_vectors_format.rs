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
use crate::core::codecs::hnsw::flat_vectors_format::FlatVectorsFormat;
use crate::core::codecs::hnsw::flat_vectors_scorer::FlatVectorsScorer;
use crate::core::codecs::knn_vectors_format::KnnVectorsFormat;
use crate::core::codecs::lucene99::lucene99_flat_vectors_reader::Lucene99FlatVectorsReader;
use crate::core::codecs::lucene99::lucene99_flat_vectors_writer::Lucene99FlatVectorsWriter;
use crate::core::index::index_reader::Identity;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::segment_read_state::SegmentReadState;
use crate::core::index::segment_write_state::SegmentWriteState;
use crate::core::store::directory::Directory;
use crate::core::store::{IndexInput, IndexOutput};
use crate::core::util::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::fmt::{Display, Formatter};
use std::sync::Arc;

pub(crate) const NAME: &str = "Lucene99FlatVectorsFormat";
pub(crate) const META_CODEC_NAME: &str = "Lucene99FlatVectorsFormatMeta";
pub(crate) const VECTOR_DATA_CODEC_NAME: &str = "Lucene99FlatVectorsFormatData";
pub(crate) const META_EXTENSION: &str = "vemf";
pub(crate) const VECTOR_DATA_EXTENSION: &str = "vec";

pub(crate) const VERSION_START: i32 = 0;
pub(crate) const VERSION_CURRENT: i32 = VERSION_START;

pub(crate) const DIRECT_MONOTONIC_BLOCK_SHIFT: i32 = 16;
/// Lucene 9.9 flat storage for numeric vectors.
///
/// ## Vector data (`.vec`)
///
/// Each field stores its vectors in document order, with the components
/// of each vector in dimension order. Byte components occupy one byte
/// each. Floating-point components are little-endian IEEE 754 `f32` values.
///
/// Only sparse fields append document IDs encoded by
/// [`IndexedDISI`](crate::core::codecs::lucene90::indexed_disi::IndexedDISI)
/// and a vector-ordinal to document-ID mapping encoded by
/// [`DirectMonotonicWriter`](crate::core::util::packed::direct_monotonic_writer::DirectMonotonicWriter).
///
/// ## Vector metadata (`.vemf`)
///
/// Each field entry stores, in order,
///
/// - Three `i32` values for the field number, vector encoding ordinal
///   and similarity function ordinal.
/// - Two `vlong` values for the position and byte length of the vector
///   rows in `.vec`.
/// - The dimension (`vint`) and number of documents with vectors (`i32`).
/// - A signed `i64` document-ID offset. It is `-2` for an empty field,
///   `-1` when every document has a vector, or the nonnegative position
///   of the sparse document IDs in `.vec`.
/// - The document-ID data length (`i64`), jump-table entry count (`i16`)
///   and dense rank power (`i8`). Empty and dense fields use `0`, `-1`
///   and `-1` respectively.
/// - For sparse fields only, the ordinal mapping's file position (`i64`),
///   block shift (`vint`), direct monotonic metadata and byte length (`i64`).
///
/// A field number of `-1` ends the entries.
///
/// This experimental format may change in future versions.
#[derive(Debug)]
pub struct Lucene99FlatVectorsFormat<F> {
  vectors_scorer: F,
  identity: Identity,
}
impl<F> Lucene99FlatVectorsFormat<F> {
  /// Creates the flat vectors format with the supplied vector scorer.
  pub fn new(vectors_scorer: F) -> Self {
    Self {
      vectors_scorer,
      identity: Identity::new(),
    }
  }
}

impl<F> Display for Lucene99FlatVectorsFormat<F>
where
  F: Display,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "Lucene99FlatVectorsFormat(vectorsScorer={})",
      self.vectors_scorer
    )
  }
}

impl<F> HasIdentity for Lucene99FlatVectorsFormat<F> {
  fn identity(&self) -> &Identity {
    &self.identity
  }
}

impl<F> KnnVectorsFormat for Lucene99FlatVectorsFormat<F>
where
  F: Clone + FlatVectorsScorer + Send,
{
  fn get_name(&self) -> &str {
    NAME
  }

  type KnnVectorsWriter<T: IndexOutput> = Lucene99FlatVectorsWriter<T, F>;

  fn fields_writer<D1, D2>(
    &self,
    state: &SegmentWriteState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::KnnVectorsWriter<D1::IndexOutput>>
  where
    D1: Directory,
  {
    FlatVectorsFormat::fields_writer(self, state, segment_info)
  }

  type KnnVectorsReader<T: IndexInput> = Lucene99FlatVectorsReader<T, F>;

  fn fields_reader<D1, D2>(
    &self,
    state: &SegmentReadState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::KnnVectorsReader<D1::IndexInput>>
  where
    D1: Directory,
  {
    FlatVectorsFormat::fields_reader(self, state, segment_info)
  }

  fn get_max_dimensions(&self, field_name: &str) -> Result<usize> {
    Ok(FlatVectorsFormat::get_max_dimensions(self, field_name))
  }

  fn for_name(name: &str) -> Result<Arc<Self>> {
    Err(LuceneError::illegal_argument(format!(
      "Could not load vectors format named \"{name}\""
    )))
  }
}

impl<F> FlatVectorsFormat for Lucene99FlatVectorsFormat<F>
where
  F: FlatVectorsScorer + Clone + Send,
{
  type FlatVectorsWriter<T: IndexOutput> = Lucene99FlatVectorsWriter<T, F>;

  fn fields_writer<D1, D2>(
    &self,
    state: &SegmentWriteState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::FlatVectorsWriter<D1::IndexOutput>>
  where
    D1: Directory,
  {
    Lucene99FlatVectorsWriter::new(state, self.vectors_scorer.clone(), segment_info)
  }

  type FlatVectorsReader<T: IndexInput> = Lucene99FlatVectorsReader<T, F>;

  fn fields_reader<D1, D2>(
    &self,
    state: &SegmentReadState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::FlatVectorsReader<D1::IndexInput>>
  where
    D1: Directory,
  {
    Lucene99FlatVectorsReader::new(state, self.vectors_scorer.clone(), segment_info)
  }
}
