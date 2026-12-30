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
use crate::core::codecs::hnsw::flat_field_vectors_writer::FlatFieldVectorsWriter;
use crate::core::codecs::hnsw::flat_vectors_scorer::FlatVectorsScorer;
use crate::core::codecs::knn_vectors_writer::KnnVectorsWriter;
use crate::core::codecs::lucene99::lucene99_hnsw_vectors_writer::EncodedFieldWriter;
use crate::core::index::codec_reader::CodecReader;
use crate::core::index::field_info::FieldInfo;
use crate::core::index::merge_state::MergeState;
use crate::core::index::segment_write_state::SegmentWriteState;
use crate::core::index::sorter::DocMap;
use crate::core::index::vector_encoding::VectorEncoding;
use crate::core::index::vector_similarity_function::{VectorSimilarity, VectorSimilarityFunction};
use crate::core::store::directory::Directory;
use crate::core::store::index_output::IndexOutput;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::hnsw::closeable_random_vector_scorer_supplier::{
  CloseableRandomVectorScorerSupplier, CloseableRandomVectorScorerSupplierEnum2,
};
use std::sync::Arc;

/// Writes flat vectors for a field while allowing callers to build additional indexes.
pub trait FlatVectorsWriter: KnnVectorsWriter<Self::IndexOutput> {
  type IndexOutput: IndexOutput;
  type FlatVectorsScorer: FlatVectorsScorer;
  /// Returns the flat vector scorer used by this writer.
  fn get_flat_vector_scorer(&self) -> &Self::FlatVectorsScorer;
  /// Registers the field described by `field_info` and returns its writer
  /// index. Propagates errors encountered while setting up the field.
  fn flat_add_field(&mut self, field_info: Arc<FieldInfo>) -> Result<usize>;

  /// Writes buffered fields for a segment of `max_doc` documents. A supplied
  /// `sort_map` maps original document IDs to their new positions.
  fn flat_flush<DM, FS>(
    &mut self,
    max_doc: i32,
    sort_map: Option<&DM>,
    fields: &[EncodedFieldWriter<FS>],
  ) -> Result<()>
  where
    DM: DocMap,
    FS: FlatVectorsScorer;

  type FlatFieldVectorsWriter: FlatFieldVectorsWriter;
  fn get_fields_mut(&mut self) -> &mut [Self::FlatFieldVectorsWriter];

  type ByteMergeScorerSupplier<'a, D, Sim: VectorSimilarity>: CloseableRandomVectorScorerSupplier
  where
    D: Directory,
    Self: 'a,
    D: 'a;
  type FloatMergeScorerSupplier<'a, D, Sim: VectorSimilarity>: CloseableRandomVectorScorerSupplier
  where
    D: Directory,
    Self: 'a,
    D: 'a;

  /// Merges a byte field and returns a scorer supplier for the
  /// merged vectors. Close the supplier after building the additional index.
  fn merge_one_field_to_index_byte<'a, D1, D2, CR, Sim: VectorSimilarity>(
    &'a mut self,
    field_info: &FieldInfo,
    merge_state: &MergeState<'_, D1, CR>,
    segment_write_state: &SegmentWriteState<'a, &'a D2>,
    similarity: Sim,
  ) -> Result<Self::ByteMergeScorerSupplier<'a, D2, Sim>>
  where
    D2: Directory<IndexOutput = Self::IndexOutput>,
    CR: CodecReader;

  /// Merges a floating-point field and returns a scorer supplier for the
  /// merged vectors. Close the supplier after building the additional index.
  fn merge_one_field_to_index_float<'a, D1, D2, CR, Sim: VectorSimilarity>(
    &'a mut self,
    field_info: &FieldInfo,
    merge_state: &MergeState<'_, D1, CR>,
    segment_write_state: &SegmentWriteState<'a, &'a D2>,
    similarity: Sim,
  ) -> Result<Self::FloatMergeScorerSupplier<'a, D2, Sim>>
  where
    D2: Directory<IndexOutput = Self::IndexOutput>,
    CR: CodecReader;

  /// Merges the flat vectors of one field and returns a supplier for scoring
  /// the newly written vectors during graph construction. The field encoding
  /// selects the byte or floating-point merge path. Close the supplier when
  /// the additional indexing work is complete.
  fn merge_one_field_to_index<'a, D1, D2, CR, Sim: VectorSimilarity>(
    &'a mut self,
    field_info: &FieldInfo,
    merge_state: &MergeState<'_, D1, CR>,
    segment_write_state: &SegmentWriteState<'a, &'a D2>,
    similarity: Sim,
  ) -> Result<MergeScorerSupplier<'a, Self, D2, Sim>>
  where
    D2: Directory<IndexOutput = Self::IndexOutput>,
    CR: CodecReader,
  {
    match field_info.get_vector_encoding() {
      VectorEncoding::BYTE(_) => self
        .merge_one_field_to_index_byte(field_info, merge_state, segment_write_state, similarity)
        .map(CloseableRandomVectorScorerSupplierEnum2::A),
      VectorEncoding::FLOAT32(_) => self
        .merge_one_field_to_index_float(field_info, merge_state, segment_write_state, similarity)
        .map(CloseableRandomVectorScorerSupplierEnum2::B),
    }
  }
}

pub type FlatVectorsWriterSs<F, BV, FV> =
  crate::core::codecs::hnsw::flat_vectors_scorer::RandomVectorScorerSupplierFor<
    <F as FlatVectorsWriter>::FlatVectorsScorer,
    BV,
    FV,
  >;

pub type MergeScorerSupplier<'a, F, D, Sim = VectorSimilarityFunction> =
  CloseableRandomVectorScorerSupplierEnum2<
    <F as FlatVectorsWriter>::ByteMergeScorerSupplier<'a, D, Sim>,
    <F as FlatVectorsWriter>::FloatMergeScorerSupplier<'a, D, Sim>,
  >;
