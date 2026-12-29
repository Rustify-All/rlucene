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
use crate::queries::function::docvalues::double_doc_values::{DoubleDocValues, DoubleRange};
use crate::queries::function::function_values::{FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use crate::queries::function::valuesource::const_number_source::ConstNumberSource;
use std::fmt::{self, Display, Formatter};
use std::hash::{Hash, Hasher};

/// Returns a constant double value for every document.
#[derive(Clone, Copy, Debug)]
pub struct DoubleConstValueSource {
  constant: f64,
  fv: f32,
  lv: i64,
}

impl DoubleConstValueSource {
  pub fn new(constant: f64) -> Self {
    Self {
      constant,
      fv: constant as f32,
      lv: constant as i64,
    }
  }
}

impl ValueSource for DoubleConstValueSource {
  type Values<LR: LeafReader> = DoubleConstValues;

  fn description(&self) -> String {
    format!("const({})", format_java_float(self.constant))
  }

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    Ok(DoubleConstValues { vs: *self })
  }
}

/// The [`DoubleDocValues`] returned by [`DoubleConstValueSource::get_values`].
pub struct DoubleConstValues {
  vs: DoubleConstValueSource,
}

impl DoubleDocValues for DoubleConstValues {
  fn double_val(values: &mut Self, _doc: i32) -> Result<f64> {
    Ok(values.vs.constant)
  }
}

impl FunctionValues for DoubleConstValues {
  type Object = f64;
  type RangeScorer = ValueSourceScorer<Self, DoubleRange>;

  // `DoubleDocValues` narrows `double_val` through `i32` here.
  // `int_val` below casts the cached `i64`.
  fn byte_val(&mut self, doc: i32) -> Result<i8> {
    Ok(self.double_val(doc)? as i32 as i8)
  }

  fn short_val(&mut self, doc: i32) -> Result<i16> {
    Ok(self.double_val(doc)? as i32 as i16)
  }

  fn float_val(&mut self, _doc: i32) -> Result<f32> {
    Ok(self.vs.fv)
  }

  fn int_val(&mut self, _doc: i32) -> Result<i32> {
    Ok(self.vs.lv as i32)
  }

  fn long_val(&mut self, _doc: i32) -> Result<i64> {
    Ok(self.vs.lv)
  }

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    Ok(self.double_val(doc)? != 0.0)
  }

  fn double_val(&mut self, doc: i32) -> Result<f64> {
    DoubleDocValues::double_val(self, doc)
  }

  fn str_val(&mut self, _doc: i32) -> Result<Option<String>> {
    Ok(Some(format_java_float(self.vs.constant)))
  }

  fn object_val(&mut self, _doc: i32) -> Result<Option<f64>> {
    Ok(Some(self.vs.constant))
  }

  fn to_string(&mut self, _doc: i32) -> Result<String> {
    Ok(self.vs.description())
  }

  fn get_range_scorer<LR: LeafReader>(
    self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self::RangeScorer> {
    DoubleDocValues::get_range_scorer(
      self,
      reader_context,
      lower_val,
      upper_val,
      include_lower,
      include_upper,
    )
  }

  fn get_value_filler(&mut self) -> impl ValueFiller {
    DoubleDocValues::get_value_filler(self)
  }
}

impl Hash for DoubleConstValueSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    let bits = CoreHelper::hash_bits_f64_for_primitive_eq(self.constant);
    ((bits ^ (bits >> 32)) as u32).hash(state);
  }
}

impl PartialEq for DoubleConstValueSource {
  fn eq(&self, other: &Self) -> bool {
    // Keep Eq reflexive for NaN and use floating-point equality for distinct sources.
    std::ptr::eq(self, other) || self.constant == other.constant
  }
}
impl Eq for DoubleConstValueSource {}

impl ConstNumberSource for DoubleConstValueSource {
  fn get_int(&self) -> i32 {
    self.lv as i32
  }

  fn get_long(&self) -> i64 {
    self.lv
  }

  fn get_float(&self) -> f32 {
    self.fv
  }

  fn get_double(&self) -> f64 {
    self.constant
  }

  fn get_number(&self) -> Number {
    self.constant.into()
  }

  fn get_bool(&self) -> bool {
    self.constant != 0.0
  }
}

impl Display for DoubleConstValueSource {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
