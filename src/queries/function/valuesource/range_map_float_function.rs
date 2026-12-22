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
use super::const_value_source::ConstValueSource;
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

/// Maps values of a [`ValueSource`] in the inclusive range from `min` to `max`
/// to the target value. Typically used as an argument to a `FunctionQuery`.
#[derive(Clone, Debug)]
pub struct RangeMapFloatFunction {
  source: Box<ValueSourceEnum>,
  min: f32,
  max: f32,
  target: Box<ValueSourceEnum>,
  default_val: Option<Box<ValueSourceEnum>>,
}

impl RangeMapFloatFunction {
  pub fn new<S: Into<ValueSourceEnum>>(
    source: S,
    min: f32,
    max: f32,
    target: f32,
    default_val: Option<f32>,
  ) -> Self {
    Self::with_sources(
      source,
      min,
      max,
      ConstValueSource::new(target),
      default_val.map(|v| ConstValueSource::new(v).into()),
    )
  }

  pub fn with_sources<S: Into<ValueSourceEnum>, T: Into<ValueSourceEnum>>(
    source: S,
    min: f32,
    max: f32,
    target: T,
    default_val: Option<ValueSourceEnum>,
  ) -> Self {
    Self {
      source: Box::new(source.into()),
      min,
      max,
      target: Box::new(target.into()),
      default_val: default_val.map(Box::new),
    }
  }
}

impl ValueSource for RangeMapFloatFunction {
  type Values<LR: LeafReader> = RangeMapFloatValues<LeafFunctionValues<LR>>;

  fn description(&self) -> String {
    format!(
      "map({},{},{},{},{})",
      self.source.description(),
      format_java_float(self.min),
      format_java_float(self.max),
      self.target.description(),
      self
        .default_val
        .as_deref()
        .map_or_else(|| "null".into(), ValueSource::description)
    )
  }

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    let vals = self.source.get_values(searcher, context)?;
    let targets = self.target.get_values(searcher, context)?;
    let defaults = self
      .default_val
      .as_ref()
      .map(|source| source.get_values(searcher, context))
      .transpose()?;
    Ok(RangeMapFloatValues {
      vals,
      targets,
      defaults,
      min: self.min,
      max: self.max,
    })
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    self.source.create_weight(searcher)?;
    // Either branch can contain a total term frequency that needs the weight's
    // precomputed value before get_values is called.
    self.target.create_weight(searcher)?;
    if let Some(default_val) = &mut self.default_val {
      default_val.create_weight(searcher)?;
    }
    Ok(())
  }
}

pub struct RangeMapFloatValues<V> {
  vals: V,
  targets: V,
  defaults: Option<V>,
  min: f32,
  max: f32,
}

impl<V: FunctionValues> FloatDocValues for RangeMapFloatValues<V> {
  fn float_val(values: &mut Self, doc: i32) -> Result<f32> {
    let val = values.vals.float_val(doc)?;
    if val >= values.min && val <= values.max {
      values.targets.float_val(doc)
    } else if let Some(defaults) = &mut values.defaults {
      defaults.float_val(doc)
    } else {
      Ok(val)
    }
  }
}

impl<V: FunctionValues> FunctionValues for RangeMapFloatValues<V> {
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

  fn object_val(&mut self, doc: i32) -> Result<Option<f32>> {
    if self.exists(doc)? {
      Ok(Some(self.float_val(doc)?))
    } else {
      Ok(None)
    }
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    Ok(format!(
      "map({},min={},max={},target={},defaultVal={})",
      self.vals.to_string(doc)?,
      format_java_float(self.min),
      format_java_float(self.max),
      self.targets.to_string(doc)?,
      match &mut self.defaults {
        Some(d) => d.to_string(doc)?,
        None => "null".to_owned(),
      }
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

impl Hash for RangeMapFloatFunction {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.source.hash(state);
    CoreHelper::hash_bits_f32_for_primitive_eq(self.min).hash(state);
    CoreHelper::hash_bits_f32_for_primitive_eq(self.max).hash(state);
    self.target.hash(state);
    self.default_val.hash(state);
  }
}

impl PartialEq for RangeMapFloatFunction {
  fn eq(&self, other: &Self) -> bool {
    // Keep Eq reflexive for NaN and use Java's primitive == for distinct sources.
    std::ptr::eq(self, other)
      || (self.min == other.min
        && self.max == other.max
        && self.target == other.target
        && self.source == other.source
        && self.default_val == other.default_val)
  }
}

impl Eq for RangeMapFloatFunction {}

impl Display for RangeMapFloatFunction {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}

#[cfg(not(test))]
impl<V> RangeMapFloatValues<V> {
  pub(super) fn first_if_same_type(&self) -> Option<&V> {
    let tag = std::mem::discriminant(&self.vals);
    if std::mem::discriminant(&self.targets) != tag
      || self
        .defaults
        .as_ref()
        .is_some_and(|v| std::mem::discriminant(v) != tag)
    {
      return None;
    }
    Some(&self.vals)
  }

  pub(super) fn map_args<W>(self, mut map: impl FnMut(V) -> W) -> RangeMapFloatValues<W> {
    RangeMapFloatValues {
      vals: map(self.vals),
      targets: map(self.targets),
      defaults: self.defaults.map(map),
      min: self.min,
      max: self.max,
    }
  }
}
