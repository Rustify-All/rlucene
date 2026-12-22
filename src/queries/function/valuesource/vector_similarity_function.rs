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
use super::multi_function::all_exists_two;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::vector_similarity_function::{
  VectorSimilarity, VectorSimilarityFunction as Similarity,
};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity as SearchSimilarity;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::format_java_float;
use crate::queries::function::function_values::{FloatRange, FunctionValues, LeafFunctionValues};
use crate::queries::function::value_source::{ValueSource, ValueSourceEnum};
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::hash::{Hash, Hasher};

/// Computes the similarity between two KNN vectors.
pub trait VectorSimilarityFunction: ValueSource {
  fn func<S: VectorSimilarity, A: FunctionValues, B: FunctionValues>(
    similarity: S,
    doc: i32,
    f1: &mut A,
    f2: &mut B,
  ) -> Result<f32>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct VectorSimilarityFunctionBase {
  similarity_function: Similarity,
  vector1: ValueSourceEnum,
  vector2: ValueSourceEnum,
}

impl VectorSimilarityFunctionBase {
  pub(super) fn new(
    similarity_function: Similarity,
    vector1: ValueSourceEnum,
    vector2: ValueSourceEnum,
  ) -> Self {
    Self {
      similarity_function,
      vector1,
      vector2,
    }
  }

  pub(super) fn get_values<
    F: VectorSimilarityFunction,
    IRC: IndexReaderContext + 'static,
    SIM: SearchSimilarity,
  >(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    source: F,
    reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<VectorSimilarityValues<F, LeafFunctionValues<IRC::LeafReader>>> {
    let vector1_vals = self.vector1.get_values(searcher, reader_context)?;
    let vector2_vals = self.vector2.get_values(searcher, reader_context)?;
    Ok(VectorSimilarityValues {
      vector1_vals,
      vector2_vals,
      similarity: self.similarity_function,
      source,
    })
  }

  pub(super) fn description(&self) -> String {
    let name = match self.similarity_function {
      Similarity::Euclidean => "EUCLIDEAN",
      Similarity::DotProduct => "DOT_PRODUCT",
      Similarity::Cosine => "COSINE",
      Similarity::MaximumInnerProduct => "MAXIMUM_INNER_PRODUCT",
    };
    format!(
      "{name}({}, {})",
      self.vector1.description(),
      self.vector2.description()
    )
  }
}

impl Hash for VectorSimilarityFunctionBase {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.similarity_function.ordinal().hash(state);
    self.vector1.hash(state);
    self.vector2.hash(state);
  }
}

pub struct VectorSimilarityValues<F, A, B = A, S = Similarity> {
  pub(super) vector1_vals: A,
  pub(super) vector2_vals: B,
  pub(super) similarity: S,
  pub(super) source: F,
}

impl<F: VectorSimilarityFunction, A: FunctionValues, B: FunctionValues, S: VectorSimilarity>
  FunctionValues for VectorSimilarityValues<F, A, B, S>
{
  type Object = f32;
  type RangeScorer = ValueSourceScorer<Self, FloatRange>;

  fn float_val(&mut self, doc: i32) -> Result<f32> {
    F::func(
      self.similarity,
      doc,
      &mut self.vector1_vals,
      &mut self.vector2_vals,
    )
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    Ok(Some(format_java_float(self.float_val(doc)?)))
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<f32>> {
    Ok(Some(self.float_val(doc)?))
  }

  fn exists(&mut self, doc: i32) -> Result<bool> {
    all_exists_two(doc, &mut self.vector1_vals, &mut self.vector2_vals)
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    let description = self.source.description();
    let val = self.str_val(doc)?;
    Ok(format!(
      "{description} = {}",
      val.as_deref().unwrap_or("null")
    ))
  }

  fn get_range_scorer<LR: LeafReader>(
    self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self::RangeScorer> {
    FloatRange::get_range_scorer(
      self,
      reader_context,
      lower_val,
      upper_val,
      include_lower,
      include_upper,
    )
  }
}
