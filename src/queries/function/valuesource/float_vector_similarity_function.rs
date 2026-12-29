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
use super::vector_similarity_function::{
  VectorSimilarityFunction, VectorSimilarityFunctionBase, VectorSimilarityValues,
};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::vector_similarity_function::{
  VectorSimilarity, VectorSimilarityFunction as Similarity,
};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity as SearchSimilarity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_values::{FunctionValues, LeafFunctionValues};
use crate::queries::function::value_source::{ValueSource, ValueSourceEnum};
use std::fmt::{self, Display};
use std::sync::Arc;

/// Computes the similarity between two KNN vectors with float elements for each document.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct FloatVectorSimilarityFunction(Arc<VectorSimilarityFunctionBase>);

impl FloatVectorSimilarityFunction {
  pub fn new<A: Into<ValueSourceEnum>, B: Into<ValueSourceEnum>>(
    similarity: Similarity,
    vector1: A,
    vector2: B,
  ) -> Self {
    Self(Arc::new(VectorSimilarityFunctionBase::new(
      similarity,
      vector1.into(),
      vector2.into(),
    )))
  }
}

impl VectorSimilarityFunction for FloatVectorSimilarityFunction {
  fn func<S: VectorSimilarity, A: FunctionValues, B: FunctionValues>(
    similarity: S,
    doc: i32,
    f1: &mut A,
    f2: &mut B,
  ) -> Result<f32> {
    let v1 = f1.float_vector_val(doc)?;
    let v2 = f2.float_vector_val(doc)?;
    let (Some(v1), Some(v2)) = (v1, v2) else {
      return Ok(0.0);
    };
    assert!(v1.len() == v2.len(), "Vectors must have the same length");
    similarity.compare_f32(&v1, &v2)
  }
}

impl ValueSource for FloatVectorSimilarityFunction {
  type Values<LR: LeafReader> = VectorSimilarityValues<Self, LeafFunctionValues<LR>>;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: SearchSimilarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    self.0.get_values(searcher, self.clone(), context)
  }

  fn description(&self) -> String {
    self.0.description()
  }
}

impl Display for FloatVectorSimilarityFunction {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
