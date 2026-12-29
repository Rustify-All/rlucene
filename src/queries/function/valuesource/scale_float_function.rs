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
use crate::core::index::index_reader::{Identity, IndexReader};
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
use crate::queries::function::value_source::{ValueSource, ValueSourceEnum, dispatch_value_source};
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};

/// Scales values to the range between `min` and `max`.
///
/// The source is scanned across all leaves to find its minimum and maximum.
/// Documents without a value are skipped. The scan does not check live docs, so
/// deleted documents can still affect the range.
///
/// A source that represents missing or deleted values as present zeros
/// can therefore produce a minimum of `0.0` even if all real values are
/// positive. In this case, use a mapping function to replace `0.0` with
/// a value in the real range before scaling.
#[derive(Clone, Debug)]
pub struct ScaleFloatFunction {
  source: Box<ValueSourceEnum>,
  min: f32,
  max: f32,
  scale_info: Option<(Identity, ScaleInfo)>,
}

#[derive(Clone, Copy, Debug)]
struct ScaleInfo {
  min_val: f32,
  max_val: f32,
}

impl ScaleFloatFunction {
  pub fn new<S: Into<ValueSourceEnum>>(source: S, min: f32, max: f32) -> Self {
    Self {
      source: Box::new(source.into()),
      min,
      max,
      scale_info: None,
    }
  }

  fn create_scale_info<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<ScaleInfo> {
    let leaves = searcher.get_leaf_contexts()?;
    let mut min_val = f32::INFINITY;
    let mut max_val = f32::NEG_INFINITY;

    for leaf in leaves {
      let max_doc = leaf.reader().max_doc()?;
      dispatch_value_source!(self.source.as_ref(), |source| {
        let mut vals = source.get_values(searcher, leaf)?;
        for i in 0..max_doc {
          if !vals.exists(i)? {
            continue;
          }
          let val = vals.float_val(i)?;
          // An all-ones exponent denotes positive or negative infinity or NaN.
          // None of these belongs in the range used for scaling.
          if !val.is_finite() {
            continue;
          }
          if val < min_val {
            min_val = val;
          }
          if val > max_val {
            max_val = val;
          }
        }
      });
    }

    if min_val == f32::INFINITY {
      // No finite value was found, for example in an empty index.
      min_val = 0.0;
      max_val = 0.0;
    }

    Ok(ScaleInfo { min_val, max_val })
  }
}

impl ValueSource for ScaleFloatFunction {
  type Values<LR: LeafReader> = ScaleFloatValues<LeafFunctionValues<LR>>;

  fn description(&self) -> String {
    format!(
      "scale({},{},{})",
      self.source.description(),
      format_java_float(self.min),
      format_java_float(self.max)
    )
  }

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    let reader_id = searcher.get_top_reader_context().base().id();
    let info = match &self.scale_info {
      Some((id, info)) if id == reader_id => *info,
      _ => self.create_scale_info(searcher)?,
    };

    let scale = if info.max_val - info.min_val == 0.0 {
      0.0
    } else {
      (self.max - self.min) / (info.max_val - info.min_val)
    };

    Ok(ScaleFloatValues {
      vals: self.source.get_values(searcher, context)?,
      scale,
      min: self.min,
      max: self.max,
      min_source: info.min_val,
      max_source: info.max_val,
    })
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    self.source.create_weight(searcher)?;
    // A weight shares its immutable range across all leaves. Direct callers
    // without a prepared weight can still compute it in get_values.
    let reader_id = searcher.get_top_reader_context().base().id();
    self.scale_info = Some((reader_id.clone(), self.create_scale_info(searcher)?));
    Ok(())
  }
}

pub struct ScaleFloatValues<V> {
  pub(super) vals: V,
  min: f32,
  max: f32,
  min_source: f32,
  max_source: f32,
  scale: f32,
}

impl<V: FunctionValues> FloatDocValues for ScaleFloatValues<V> {
  fn float_val(values: &mut Self, doc: i32) -> Result<f32> {
    Ok((values.vals.float_val(doc)? - values.min_source) * values.scale + values.min)
  }
}

impl<V: FunctionValues> FunctionValues for ScaleFloatValues<V> {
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
      "scale({},toMin={},toMax={},fromMin={},fromMax={})",
      self.vals.to_string(doc)?,
      format_java_float(self.min),
      format_java_float(self.max),
      format_java_float(self.min_source),
      format_java_float(self.max_source)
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

impl Hash for ScaleFloatFunction {
  fn hash<H: Hasher>(&self, state: &mut H) {
    let mut h = CoreHelper::hash_bits_f32_for_primitive_eq(self.min);
    h = h.wrapping_mul(29);
    h = h.wrapping_add(CoreHelper::hash_bits_f32_for_primitive_eq(self.max));
    h.wrapping_mul(29).hash(state);
    self.source.hash(state);
  }
}

impl PartialEq for ScaleFloatFunction {
  fn eq(&self, other: &Self) -> bool {
    // Keep Eq reflexive for NaN and use floating-point equality for distinct sources.
    std::ptr::eq(self, other)
      || (self.min == other.min && self.max == other.max && self.source == other.source)
  }
}

impl Eq for ScaleFloatFunction {}

impl Display for ScaleFloatFunction {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
