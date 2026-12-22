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
use crate::core::util::number::format_java_float;
use crate::queries::function::docvalues::float_doc_values::FloatDocValues;
use crate::queries::function::function_values::{
  FloatRange, FunctionValues, LeafFunctionValues, ValueFiller,
};
use crate::queries::function::value_source::{ValueSource, ValueSourceEnum};
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};

/// Computes `f(x) = a / (m * x + b)` from the float value of a field or function.
///
/// When `a` and `b` are equal and `x >= 0`, the maximum value is 1 and the
/// value drops as `x` increases. Increasing `a` and `b` together flattens the curve.
///
/// This is useful for boosting recent documents. For example,
/// `recip(ms(NOW,mydatefield),3.16e-11,1,1)` converts milliseconds to years.
/// A recent date scores close to 1, a date one year ago scores about 1/2,
/// and a date two years ago scores about 1/3.
///
/// See also `FunctionQuery`.
#[derive(Clone, Debug)]
pub struct ReciprocalFloatFunction {
  source: Box<ValueSourceEnum>,
  m: f32,
  a: f32,
  b: f32,
}

impl ReciprocalFloatFunction {
  /// Computes `a / (m * float(source) + b)`.
  pub fn new<S: Into<ValueSourceEnum>>(source: S, m: f32, a: f32, b: f32) -> Self {
    Self {
      source: Box::new(source.into()),
      m,
      a,
      b,
    }
  }
}

impl ValueSource for ReciprocalFloatFunction {
  type Values<LR: LeafReader> = ReciprocalFloatValues<LeafFunctionValues<LR>>;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    Ok(ReciprocalFloatValues {
      vals: self.source.get_values(searcher, context)?,
      m: self.m,
      a: self.a,
      b: self.b,
    })
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    self.source.create_weight(searcher)
  }

  fn description(&self) -> String {
    format!(
      "{}/({}*float({})+{})",
      format_java_float(self.a),
      format_java_float(self.m),
      self.source.description(),
      format_java_float(self.b)
    )
  }
}

pub struct ReciprocalFloatValues<V> {
  pub(super) vals: V,
  m: f32,
  a: f32,
  b: f32,
}

impl<V: FunctionValues> FloatDocValues for ReciprocalFloatValues<V> {
  fn float_val(values: &mut Self, doc: i32) -> Result<f32> {
    Ok(values.a / (values.m * values.vals.float_val(doc)? + values.b))
  }
}

impl<V: FunctionValues> FunctionValues for ReciprocalFloatValues<V> {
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

  fn exists(&mut self, doc: i32) -> Result<bool> {
    self.vals.exists(doc)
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
      "{}/({}*float({})+{})",
      format_java_float(self.a),
      format_java_float(self.m),
      self.vals.to_string(doc)?,
      format_java_float(self.b)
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

impl Hash for ReciprocalFloatFunction {
  fn hash<H: Hasher>(&self, state: &mut H) {
    let mut h = CoreHelper::hash_bits_f32_for_primitive_eq(self.a)
      .wrapping_add(CoreHelper::hash_bits_f32_for_primitive_eq(self.m));
    h ^= (h << 13) | (h >> 20);
    h.wrapping_add(CoreHelper::hash_bits_f32_for_primitive_eq(self.b))
      .hash(state);
    self.source.hash(state);
  }
}

impl PartialEq for ReciprocalFloatFunction {
  fn eq(&self, other: &Self) -> bool {
    // Keep Eq reflexive for NaN and use Java's primitive == for distinct sources.
    std::ptr::eq(self, other)
      || (self.m == other.m
        && self.a == other.a
        && self.b == other.b
        && self.source == other.source)
  }
}

impl Eq for ReciprocalFloatFunction {}

impl Display for ReciprocalFloatFunction {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}

#[cfg(not(test))]
impl<V> ReciprocalFloatValues<V> {
  pub(super) fn map_args<W>(self, map: impl FnOnce(V) -> W) -> ReciprocalFloatValues<W> {
    ReciprocalFloatValues {
      vals: map(self.vals),
      m: self.m,
      a: self.a,
      b: self.b,
    }
  }
}
