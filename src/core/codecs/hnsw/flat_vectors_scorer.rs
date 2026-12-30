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
use crate::core::index::byte_vector_values::ByteVectorValues;
use crate::core::index::float_vector_values::FloatVectorValues;
use crate::core::index::vector_similarity_function::{VectorSimilarity, VectorSimilarityFunction};
use crate::core::util::clone::TryClone;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::hnsw::random_vector_scorer::RandomVectorScorer;
use crate::core::util::hnsw::random_vector_scorer_supplier::{
  BufferedVectorScorerSupplier, RandomVectorScorerSupplierEnum2,
};
use std::fmt::Display;
use std::sync::Arc;

pub enum FlatVectorValuesEnum<B, F> {
  Byte(B),
  Float(F),
}

/// Lets a codec choose how to score flat vector values. A scorer compares
/// a fixed query with stored vectors by ordinal. A supplier creates scorers
/// for comparisons between stored vectors during index construction.
pub trait FlatVectorsScorer: Display {
  /// Supplier for a field whose byte encoding is fixed at construction.
  type ByteScorerSupplier<B, Sim: VectorSimilarity>: BufferedVectorScorerSupplier<Element = u8>
  where
    B: ByteVectorValues + TryClone + Send,
    B::ByteVectorValues: Send;

  fn get_byte_scorer_supplier<B, Sim: VectorSimilarity>(
    &self,
    similarity_function: Sim,
    vector_values: B,
  ) -> Result<Self::ByteScorerSupplier<B, Sim>>
  where
    B: ByteVectorValues + TryClone + Send,
    B::ByteVectorValues: Send;

  /// Supplier for a field whose float encoding is fixed at construction.
  type FloatScorerSupplier<F, Sim: VectorSimilarity>: BufferedVectorScorerSupplier<Element = f32>
  where
    F: FloatVectorValues + TryClone + Send,
    F::FloatVectorValues: Send;

  fn get_float_scorer_supplier<F, Sim: VectorSimilarity>(
    &self,
    similarity_function: Sim,
    vector_values: F,
  ) -> Result<Self::FloatScorerSupplier<F, Sim>>
  where
    F: FloatVectorValues + TryClone + Send,
    F::FloatVectorValues: Send;

  /// Constructs a supplier at an encoding boundary. Consumers that construct
  /// a builder must unpack this enum before entering their generic hot loop.
  fn get_random_vector_scorer_supplier<B, F, Sim: VectorSimilarity>(
    &self,
    similarity_function: Sim,
    vector_values: FlatVectorValuesEnum<B, F>,
  ) -> Result<RandomVectorScorerSupplierFor<Self, B, F, Sim>>
  where
    B: ByteVectorValues + TryClone + Send,
    B::ByteVectorValues: Send,
    F: FloatVectorValues + TryClone + Send,
    F::FloatVectorValues: Send,
  {
    match vector_values {
      FlatVectorValuesEnum::Byte(values) => self
        .get_byte_scorer_supplier(similarity_function, values)
        .map(RandomVectorScorerSupplierEnum2::A),
      FlatVectorValuesEnum::Float(values) => self
        .get_float_scorer_supplier(similarity_function, values)
        .map(RandomVectorScorerSupplierEnum2::B),
    }
  }

  type RandomVectorScorerF32<T, Sim: VectorSimilarity>: RandomVectorScorer
  where
    T: FloatVectorValues;
  /// Creates a scorer that compares `target` with floating-point vectors
  /// from `vector_values` by ordinal using `similarity_function`. The target
  /// dimension must match the stored vectors. Implementations may report
  /// invalid inputs or errors accessing the vectors.
  fn get_random_vector_scorer_f32<K, TV, Sim: VectorSimilarity>(
    &self,
    similarity_function: Sim,
    vector_values: K,
    target: TV,
  ) -> Result<Self::RandomVectorScorerF32<K, Sim>>
  where
    TV: Into<Vec<f32>>,
    K: FloatVectorValues;

  type RandomVectorScorerU8<T, Sim: VectorSimilarity>: RandomVectorScorer
  where
    T: ByteVectorValues;
  /// Creates a scorer that compares `target` with byte vectors
  /// from `vector_values` by ordinal using `similarity_function`. The target
  /// dimension must match the stored vectors. Implementations may report
  /// invalid inputs or errors accessing the vectors.
  fn get_random_vector_scorer_u8<K, TV, Sim: VectorSimilarity>(
    &self,
    similarity_function: Sim,
    vector_values: K,
    target: TV,
  ) -> Result<Self::RandomVectorScorerU8<K, Sim>>
  where
    TV: Into<Vec<u8>>,
    K: ByteVectorValues;
}

impl<FV> FlatVectorsScorer for Arc<FV>
where
  FV: FlatVectorsScorer,
{
  type ByteScorerSupplier<B, Sim: VectorSimilarity>
    = FV::ByteScorerSupplier<B, Sim>
  where
    B: ByteVectorValues + TryClone + Send,
    B::ByteVectorValues: Send;
  fn get_byte_scorer_supplier<B, Sim: VectorSimilarity>(
    &self,
    similarity_function: Sim,
    vector_values: B,
  ) -> Result<Self::ByteScorerSupplier<B, Sim>>
  where
    B: ByteVectorValues + TryClone + Send,
    B::ByteVectorValues: Send,
  {
    (**self).get_byte_scorer_supplier(similarity_function, vector_values)
  }

  type FloatScorerSupplier<FV2, Sim: VectorSimilarity>
    = FV::FloatScorerSupplier<FV2, Sim>
  where
    FV2: FloatVectorValues + TryClone + Send,
    FV2::FloatVectorValues: Send;
  fn get_float_scorer_supplier<FV2, Sim: VectorSimilarity>(
    &self,
    similarity_function: Sim,
    vector_values: FV2,
  ) -> Result<Self::FloatScorerSupplier<FV2, Sim>>
  where
    FV2: FloatVectorValues + TryClone + Send,
    FV2::FloatVectorValues: Send,
  {
    (**self).get_float_scorer_supplier(similarity_function, vector_values)
  }

  type RandomVectorScorerF32<T, Sim: VectorSimilarity>
    = FV::RandomVectorScorerF32<T, Sim>
  where
    T: FloatVectorValues;

  fn get_random_vector_scorer_f32<K, TV, Sim: VectorSimilarity>(
    &self,
    similarity_function: Sim,
    vector_values: K,
    target: TV,
  ) -> Result<Self::RandomVectorScorerF32<K, Sim>>
  where
    TV: Into<Vec<f32>>,
    K: FloatVectorValues,
  {
    let target = target.into();
    (**self).get_random_vector_scorer_f32(similarity_function, vector_values, target)
  }

  type RandomVectorScorerU8<T, Sim: VectorSimilarity>
    = FV::RandomVectorScorerU8<T, Sim>
  where
    T: ByteVectorValues;

  fn get_random_vector_scorer_u8<K, TV, Sim: VectorSimilarity>(
    &self,
    similarity_function: Sim,
    vector_values: K,
    target: TV,
  ) -> Result<Self::RandomVectorScorerU8<K, Sim>>
  where
    TV: Into<Vec<u8>>,
    K: ByteVectorValues,
  {
    let target = target.into();
    (**self).get_random_vector_scorer_u8(similarity_function, vector_values, target)
  }
}

/// Encoding-dependent suppliers are joined only at a construction boundary.
pub type RandomVectorScorerSupplierFor<S, B, F, Sim = VectorSimilarityFunction> =
  RandomVectorScorerSupplierEnum2<
    <S as FlatVectorsScorer>::ByteScorerSupplier<B, Sim>,
    <S as FlatVectorsScorer>::FloatScorerSupplier<F, Sim>,
  >;
