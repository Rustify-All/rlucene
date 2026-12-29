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
use super::vector_field_function::{VectorFieldFunction, check_field};
use crate::core::index::float_vector_values::{FloatVectorValue, FloatVectorValues};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::knn_vector_values::DocIndexIterator;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::vector_encoding::VectorEncoding;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_values::{FloatRange, FunctionValues};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};
use std::sync::Arc;

/// Retrieves [`FunctionValues`] for a KNN vector field with float elements.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct FloatKnnVectorFieldSource {
  field_name: Arc<str>,
}

impl FloatKnnVectorFieldSource {
  pub fn new<F: Into<Arc<str>>>(field_name: F) -> Self {
    Self {
      field_name: field_name.into(),
    }
  }
}

impl ValueSource for FloatKnnVectorFieldSource {
  type Values<LR: LeafReader> = VectorFieldFunction<Self, LR::FloatVectorValues>;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    let reader = context.reader();
    let vectors = reader.get_float_vector_values(&self.field_name)?;
    if vectors.is_none() {
      check_field(reader, &self.field_name, VectorEncoding::FLOAT32(4))?;
    }
    VectorFieldFunction::new(self.clone(), vectors)
  }

  fn description(&self) -> String {
    format!("FloatKnnVectorFieldSource({})", self.field_name)
  }
}

impl<V: FloatVectorValues> FunctionValues for VectorFieldFunction<FloatKnnVectorFieldSource, V> {
  type Object = f32;
  type RangeScorer = ValueSourceScorer<Self, FloatRange>;

  fn float_vector_val(&mut self, doc: i32) -> Result<Option<FloatVectorValue<'_>>> {
    // When the field has no vectors, return `Ok(None)` without advancing.
    if self.vectors.is_none() || !self.exists(doc)? {
      return Ok(None);
    }
    let (values, iterator) = expect_invariant!(
      self.vectors.as_ref(),
      "a matching document has a vector iterator"
    );
    Ok(Some(
      values.vector_value(iterator.index()? as usize)?.into(),
    ))
  }

  fn exists(&mut self, doc: i32) -> Result<bool> {
    VectorFieldFunction::exists(self, doc)
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<f32>> {
    Ok(Some(self.float_val(doc)?))
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    VectorFieldFunction::to_string(self, doc)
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

impl Display for FloatKnnVectorFieldSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
