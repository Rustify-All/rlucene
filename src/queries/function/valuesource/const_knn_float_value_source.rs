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
use crate::core::index::float_vector_values::FloatVectorValue;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::format_java_float;
use crate::core::util::vector_util::VectorUtil;
use crate::queries::function::function_values::{FloatRange, FunctionValues};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Returns a constant float vector for every document.
#[derive(Clone, Debug)]
pub struct ConstKnnFloatValueSource {
  vector: Arc<[f32]>,
}

impl ConstKnnFloatValueSource {
  pub fn new<V: Into<Arc<[f32]>>>(vector: V) -> Result<Self> {
    let vector = vector.into();
    VectorUtil::check_finite(&vector)?;
    Ok(Self { vector })
  }

  fn vector_string(&self) -> String {
    let vals = self
      .vector
      .iter()
      .map(|&v| format_java_float(v))
      .collect::<Vec<_>>();
    format!("[{}]", vals.join(", "))
  }
}

impl ValueSource for ConstKnnFloatValueSource {
  type Values<LR: LeafReader> = ConstKnnFloatValueSource;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self> {
    Ok(self.clone())
  }

  fn description(&self) -> String {
    format!("ConstKnnFloatValueSource({})", self.vector_string())
  }
}

impl FunctionValues for ConstKnnFloatValueSource {
  type Object = f32;
  type RangeScorer = ValueSourceScorer<Self, FloatRange>;

  fn float_vector_val(&mut self, _doc: i32) -> Result<Option<FloatVectorValue<'_>>> {
    Ok(Some(self.vector.as_ref().into()))
  }

  fn str_val(&mut self, _doc: i32) -> Result<Option<String>> {
    Ok(Some(self.vector_string()))
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<f32>> {
    Ok(Some(self.float_val(doc)?))
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    Ok(format!(
      "{}={}",
      self.description(),
      self.str_val(doc)?.as_deref().unwrap_or("null")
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

impl PartialEq for ConstKnnFloatValueSource {
  fn eq(&self, other: &Self) -> bool {
    CoreHelper::array_equals_f32(&self.vector, &other.vector)
  }
}

impl Eq for ConstKnnFloatValueSource {}

impl Hash for ConstKnnFloatValueSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    for &v in self.vector.iter() {
      BitUtil::float_to_int_bits(v).hash(state);
    }
  }
}

impl Display for ConstKnnFloatValueSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
