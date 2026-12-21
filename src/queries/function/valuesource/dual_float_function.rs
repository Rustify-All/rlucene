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
use super::multi_function;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::format_java_float;
use crate::queries::function::docvalues::float_doc_values::FloatDocValues;
use crate::queries::function::function_values::{
  FloatRange, FunctionValues, LeafFunctionValues, ValueFiller,
};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::marker::PhantomData;

/// Wraps two value sources and applies a float function to their values.
pub trait DualFloatFunction: ValueSource {
  fn name() -> &'static str;

  fn func<A: FunctionValues, B: FunctionValues>(
    doc: i32,
    a_vals: &mut A,
    b_vals: &mut B,
  ) -> Result<f32>;
}

pub type LeafDualFloatValues<F, LR> = DualFloatValues<F, LeafFunctionValues<LR>>;

pub struct DualFloatValues<F, V> {
  a_vals: V,
  b_vals: V,
  function: PhantomData<F>,
}

impl<F, V> DualFloatValues<F, V> {
  pub(super) fn new(a_vals: V, b_vals: V) -> Self {
    Self {
      a_vals,
      b_vals,
      function: PhantomData,
    }
  }
}

impl<F: DualFloatFunction, V: FunctionValues> FloatDocValues for DualFloatValues<F, V> {
  fn float_val(values: &mut Self, doc: i32) -> Result<f32> {
    F::func(doc, &mut values.a_vals, &mut values.b_vals)
  }
}

impl<F: DualFloatFunction, V: FunctionValues> FunctionValues for DualFloatValues<F, V> {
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

  fn int_val(&mut self, doc: i32) -> Result<i32> {
    Ok(self.float_val(doc)? as i32)
  }

  fn long_val(&mut self, doc: i32) -> Result<i64> {
    Ok(self.float_val(doc)? as i64)
  }

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    Ok(self.float_val(doc)? != 0.0)
  }

  fn double_val(&mut self, doc: i32) -> Result<f64> {
    Ok(self.float_val(doc)? as f64)
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    Ok(Some(format_java_float(self.float_val(doc)?)))
  }

  /// True if and only if both arguments have a value for this document.
  fn exists(&mut self, doc: i32) -> Result<bool> {
    multi_function::all_exists_two(doc, &mut self.a_vals, &mut self.b_vals)
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<f32>> {
    if self.exists(doc)? {
      Ok(Some(self.float_val(doc)?))
    } else {
      Ok(None)
    }
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    Ok(format!(
      "{}({},{})",
      F::name(),
      self.a_vals.to_string(doc)?,
      self.b_vals.to_string(doc)?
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

  fn get_value_filler(&mut self) -> impl ValueFiller {
    FloatDocValues::get_value_filler(self)
  }
}

// Bulk scoring can unwrap both arguments together when they have the same variant.
#[cfg(not(test))]
impl<F, V> DualFloatValues<F, V> {
  pub(super) fn first_if_same_type(&self) -> Option<&V> {
    (std::mem::discriminant(&self.a_vals) == std::mem::discriminant(&self.b_vals))
      .then_some(&self.a_vals)
  }

  pub(super) fn map_args<W>(self, mut map: impl FnMut(V) -> W) -> DualFloatValues<F, W> {
    DualFloatValues::new(map(self.a_vals), map(self.b_vals))
  }
}
