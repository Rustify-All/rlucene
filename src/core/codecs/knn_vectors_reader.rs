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
use crate::core::codecs::DefaultCodecKnnVectorsFormat;
use crate::core::codecs::hnsw::hnsw_graph_provider::HnswGraphProvider;
use crate::core::codecs::knn_vectors_format::KnnVectorsFormat;
use crate::core::index::byte_vector_values::ByteVectorValues;
use crate::core::index::float_vector_values::FloatVectorValues;
use crate::core::search::knn_collector::KnnCollector;
use crate::core::util::bits::Bits;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::quantization::quantized_byte_vector_values::QuantizedByteVectorValues;
use crate::core::util::quantization::scalar_quantizer::ScalarQuantizer;
use std::sync::Arc;

/// Reads vectors from an index.
pub trait KnnVectorsReader: HnswGraphProvider + CloseableRef {
  /// Checks consistency of this reader.
  ///
  /// Note that this may be costly in terms of I/O, e.g. may involve computing a checksum value
  /// against large data files.
  fn check_integrity(&self) -> Result<()>;

  type FloatVectorValues: FloatVectorValues;
  /// Returns [`FloatVectorValues`] for `field`. Check that the
  /// [`FieldInfo`](crate::core::index::field_info::FieldInfo) declares floating-point
  /// vectors before calling. A successful lookup returns the values directly.
  /// An unsupported field or mismatched encoding can produce an error.
  fn get_float_vector_values(&self, field: &str) -> Result<Self::FloatVectorValues>;

  type ByteVectorValues: ByteVectorValues;
  /// Returns [`ByteVectorValues`] for `field`. Check that the
  /// [`FieldInfo`](crate::core::index::field_info::FieldInfo) declares byte
  /// vectors before calling. A successful lookup returns the values directly.
  /// An unsupported field or mismatched encoding can produce an error.
  fn get_byte_vector_values(&self, field: &str) -> Result<Self::ByteVectorValues>;

  type QuantizedByteVectorValues: QuantizedByteVectorValues;

  /// Returns quantized byte vectors for the requested field when available.
  /// The default implementation returns `Ok(None)`.
  fn get_quantized_vector_values(
    &self,
    _field: &str,
  ) -> Result<Option<Self::QuantizedByteVectorValues>> {
    Ok(None)
  }

  /// Returns the scalar quantizer for this field when the reader provides
  /// one. The default implementation returns `Ok(None)`.
  fn get_quantization_state(&self, _field: &str) -> Result<Option<ScalarQuantizer>> {
    Ok(None)
  }

  /// Reports whether flat vector access is available for the requested
  /// field. The default is `false`.
  fn is_flat_vectors_reader(&self, _field: &str) -> bool {
    false
  }

  /// Searches the floating-point vector field `field` for neighbors of `target`.
  /// The field must have vectors of the corresponding encoding. `accept_docs`
  /// restricts eligible documents. Pass `None` to allow all documents.
  ///
  /// The field's similarity function ranks closer matches by higher scores.
  /// Search may be approximate and may collect fewer than the requested number
  /// of neighbors, especially when that number approaches the vector count.
  ///
  /// Results and visit counts are recorded in `knn_collector`. With a top-k
  /// collector, retrieving the results yields hits in descending score order.
  /// The total counts visits and is a lower bound if the visit limit was reached.
  fn search_f32<B, K, TV>(
    &self,
    field: &str,
    target: TV,
    knn_collector: &mut K,
    accept_docs: Option<B>,
  ) -> Result<()>
  where
    TV: Into<Vec<f32>>,
    B: Bits,
    K: KnnCollector;

  /// Searches the byte vector field `field` for neighbors of `target`.
  /// The field must have vectors of the corresponding encoding. `accept_docs`
  /// restricts eligible documents. Pass `None` to allow all documents.
  ///
  /// The field's similarity function ranks closer matches by higher scores.
  /// Search may be approximate and may collect fewer than the requested number
  /// of neighbors, especially when that number approaches the vector count.
  ///
  /// Results and visit counts are recorded in `knn_collector`. With a top-k
  /// collector, retrieving the results yields hits in descending score order.
  /// The total counts visits and is a lower bound if the visit limit was reached.
  fn search_u8<B, K, TV>(
    &self,
    field: &str,
    target: TV,
    knn_collector: &mut K,
    accept_docs: Option<B>,
  ) -> Result<()>
  where
    TV: Into<Vec<u8>>,
    B: Bits,
    K: KnnCollector;

  /// Returns a reader optimized for merging. Use it only on the thread that requested it.
  /// The default returns `Ok(None)`, so the caller keeps using the original reader.
  fn get_merge_instance(&self) -> Result<Option<Self>>
  where
    Self: Sized,
  {
    Ok(None)
  }

  /// Releases or resets resources used for merging. The default succeeds
  /// without changing the reader.
  fn finish_merge(&self) -> Result<()> {
    Ok(())
  }
}

pub type DefaultKnnVectorsReader<T> =
  <DefaultCodecKnnVectorsFormat as KnnVectorsFormat>::KnnVectorsReader<T>;

impl<T> HnswGraphProvider for Arc<T>
where
  T: HnswGraphProvider,
{
  type HnswGraph = T::HnswGraph;

  fn is_hnsw_graph_provider(&self, field: &str) -> bool {
    (**self).is_hnsw_graph_provider(field)
  }

  fn get_graph(&self, field: &str) -> Result<Self::HnswGraph> {
    (**self).get_graph(field)
  }
}

impl<T> KnnVectorsReader for Arc<T>
where
  T: KnnVectorsReader,
{
  fn check_integrity(&self) -> Result<()> {
    (**self).check_integrity()
  }

  type FloatVectorValues = T::FloatVectorValues;

  fn get_float_vector_values(&self, field: &str) -> Result<Self::FloatVectorValues> {
    (**self).get_float_vector_values(field)
  }

  type ByteVectorValues = T::ByteVectorValues;

  fn get_byte_vector_values(&self, field: &str) -> Result<Self::ByteVectorValues> {
    (**self).get_byte_vector_values(field)
  }

  type QuantizedByteVectorValues = T::QuantizedByteVectorValues;

  fn get_quantized_vector_values(
    &self,
    field: &str,
  ) -> Result<Option<Self::QuantizedByteVectorValues>> {
    (**self).get_quantized_vector_values(field)
  }

  fn get_quantization_state(&self, field: &str) -> Result<Option<ScalarQuantizer>> {
    (**self).get_quantization_state(field)
  }

  fn is_flat_vectors_reader(&self, field: &str) -> bool {
    (**self).is_flat_vectors_reader(field)
  }

  fn search_f32<B, K, TV>(
    &self,
    field: &str,
    target: TV,
    knn_collector: &mut K,
    accept_docs: Option<B>,
  ) -> Result<()>
  where
    TV: Into<Vec<f32>>,
    B: Bits,
    K: KnnCollector,
  {
    let target = target.into();
    (**self).search_f32(field, target, knn_collector, accept_docs)
  }

  fn search_u8<B, K, TV>(
    &self,
    field: &str,
    target: TV,
    knn_collector: &mut K,
    accept_docs: Option<B>,
  ) -> Result<()>
  where
    TV: Into<Vec<u8>>,
    B: Bits,
    K: KnnCollector,
  {
    let target = target.into();
    (**self).search_u8(field, target, knn_collector, accept_docs)
  }

  fn get_merge_instance(&self) -> Result<Option<Self>>
  where
    Self: Sized,
  {
    let v = match (**self).get_merge_instance()? {
      Some(v) => Arc::new(v),
      None => return Ok(None),
    };
    Ok(Some(v))
  }

  fn finish_merge(&self) -> Result<()> {
    (**self).finish_merge()
  }
}
