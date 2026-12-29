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
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::{Number, format_java_float};
use crate::queries::function::docvalues::float_doc_values::FloatDocValues;
use crate::queries::function::function_values::{FloatRange, FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use crate::queries::function::valuesource::const_number_source::ConstNumberSource;
use std::fmt::{self, Display, Formatter};
use std::hash::{Hash, Hasher};

/// Returns a constant float value for every document.
#[derive(Clone, Copy, Debug)]
pub struct ConstValueSource {
  constant: f32,
  dv: f64,
}

impl ConstValueSource {
  pub fn new(constant: f32) -> Self {
    Self {
      constant,
      dv: f64::from(constant),
    }
  }
}

impl ValueSource for ConstValueSource {
  type Values<LR: LeafReader> = ConstValues;

  fn description(&self) -> String {
    format!("const({})", format_java_float(self.constant))
  }

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    Ok(ConstValues { vs: *self })
  }
}

/// The [`FloatDocValues`] returned by [`ConstValueSource::get_values`].
pub struct ConstValues {
  vs: ConstValueSource,
}

impl FloatDocValues for ConstValues {
  fn float_val(values: &mut Self, _doc: i32) -> Result<f32> {
    Ok(values.vs.constant)
  }
}

impl FunctionValues for ConstValues {
  type Object = f32;
  type RangeScorer = ValueSourceScorer<Self, FloatRange>;

  fn byte_val(&mut self, doc: i32) -> Result<i8> {
    Ok(self.float_val(doc)? as i32 as i8)
  }

  fn short_val(&mut self, doc: i32) -> Result<i16> {
    Ok(self.float_val(doc)? as i32 as i16)
  }

  fn float_val(&mut self, doc: i32) -> Result<f32> {
    FloatDocValues::float_val(self, doc)
  }

  fn int_val(&mut self, _doc: i32) -> Result<i32> {
    Ok(self.vs.constant as i32)
  }

  fn long_val(&mut self, _doc: i32) -> Result<i64> {
    Ok(self.vs.constant as i64)
  }

  fn double_val(&mut self, _doc: i32) -> Result<f64> {
    Ok(self.vs.dv)
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    Ok(Some(format_java_float(self.float_val(doc)?)))
  }

  fn to_string(&mut self, _doc: i32) -> Result<String> {
    Ok(self.vs.description())
  }

  fn object_val(&mut self, _doc: i32) -> Result<Option<f32>> {
    Ok(Some(self.vs.constant))
  }

  fn bool_val(&mut self, _doc: i32) -> Result<bool> {
    Ok(self.vs.constant != 0.0)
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

  fn get_value_filler(&mut self) -> impl ValueFiller {
    FloatDocValues::get_value_filler(self)
  }
}

impl Hash for ConstValueSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    let bits = CoreHelper::hash_bits_f32_for_primitive_eq(self.constant);
    bits.wrapping_mul(31).hash(state);
  }
}

impl PartialEq for ConstValueSource {
  fn eq(&self, other: &Self) -> bool {
    // Keep Eq reflexive for NaN and use floating-point equality for distinct sources.
    std::ptr::eq(self, other) || self.constant == other.constant
  }
}
impl Eq for ConstValueSource {}

impl ConstNumberSource for ConstValueSource {
  fn get_int(&self) -> i32 {
    self.constant as i32
  }

  fn get_long(&self) -> i64 {
    self.constant as i64
  }

  fn get_float(&self) -> f32 {
    self.constant
  }

  fn get_double(&self) -> f64 {
    self.dv
  }

  fn get_number(&self) -> Number {
    self.constant.into()
  }

  fn get_bool(&self) -> bool {
    self.constant != 0.0
  }
}

impl Display for ConstValueSource {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
