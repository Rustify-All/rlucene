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
use super::bool_function::BoolFunction;
use crate::core::index::bytes_ref_builder::BytesRefBuilder;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_values::{FloatRange, FunctionValues, LeafFunctionValues};
use crate::queries::function::value_source::{ValueSource, ValueSourceEnum};
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};

/// Returns the value of `true_source` or `false_source` according to the boolean
/// value of `if_source` for the current document.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IfFunction {
  if_source: Box<ValueSourceEnum>,
  true_source: Box<ValueSourceEnum>,
  false_source: Box<ValueSourceEnum>,
}

impl IfFunction {
  pub fn new<I: Into<ValueSourceEnum>, T: Into<ValueSourceEnum>, F: Into<ValueSourceEnum>>(
    if_source: I,
    true_source: T,
    false_source: F,
  ) -> Self {
    Self {
      if_source: Box::new(if_source.into()),
      true_source: Box::new(true_source.into()),
      false_source: Box::new(false_source.into()),
    }
  }
}

impl BoolFunction for IfFunction {}

impl ValueSource for IfFunction {
  type Values<LR: LeafReader> = IfValues<LeafFunctionValues<LR>>;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    Ok(IfValues {
      if_vals: self.if_source.get_values(searcher, context)?,
      true_vals: self.true_source.get_values(searcher, context)?,
      false_vals: self.false_source.get_values(searcher, context)?,
    })
  }

  fn description(&self) -> String {
    format!(
      "if({},{},{})",
      self.if_source.description(),
      self.true_source.description(),
      self.false_source
    )
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    self.if_source.create_weight(searcher)?;
    self.true_source.create_weight(searcher)?;
    self.false_source.create_weight(searcher)
  }
}

impl Display for IfFunction {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}

pub struct IfValues<V> {
  if_vals: V,
  true_vals: V,
  false_vals: V,
}

impl<V: FunctionValues> FunctionValues for IfValues<V> {
  type Object = V::Object;
  type RangeScorer = ValueSourceScorer<Self, FloatRange>;

  fn byte_val(&mut self, doc: i32) -> Result<i8> {
    if self.if_vals.bool_val(doc)? {
      self.true_vals.byte_val(doc)
    } else {
      self.false_vals.byte_val(doc)
    }
  }

  fn short_val(&mut self, doc: i32) -> Result<i16> {
    if self.if_vals.bool_val(doc)? {
      self.true_vals.short_val(doc)
    } else {
      self.false_vals.short_val(doc)
    }
  }

  fn float_val(&mut self, doc: i32) -> Result<f32> {
    if self.if_vals.bool_val(doc)? {
      self.true_vals.float_val(doc)
    } else {
      self.false_vals.float_val(doc)
    }
  }

  fn int_val(&mut self, doc: i32) -> Result<i32> {
    if self.if_vals.bool_val(doc)? {
      self.true_vals.int_val(doc)
    } else {
      self.false_vals.int_val(doc)
    }
  }

  fn long_val(&mut self, doc: i32) -> Result<i64> {
    if self.if_vals.bool_val(doc)? {
      self.true_vals.long_val(doc)
    } else {
      self.false_vals.long_val(doc)
    }
  }

  fn double_val(&mut self, doc: i32) -> Result<f64> {
    if self.if_vals.bool_val(doc)? {
      self.true_vals.double_val(doc)
    } else {
      self.false_vals.double_val(doc)
    }
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    if self.if_vals.bool_val(doc)? {
      self.true_vals.str_val(doc)
    } else {
      self.false_vals.str_val(doc)
    }
  }

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    if self.if_vals.bool_val(doc)? {
      self.true_vals.bool_val(doc)
    } else {
      self.false_vals.bool_val(doc)
    }
  }

  fn bytes_val(&mut self, doc: i32, target: &mut BytesRefBuilder<Vec<u8>>) -> Result<bool> {
    if self.if_vals.bool_val(doc)? {
      self.true_vals.bytes_val(doc, target)
    } else {
      self.false_vals.bytes_val(doc, target)
    }
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<Self::Object>> {
    if self.if_vals.bool_val(doc)? {
      self.true_vals.object_val(doc)
    } else {
      self.false_vals.object_val(doc)
    }
  }

  fn exists(&mut self, doc: i32) -> Result<bool> {
    if self.if_vals.bool_val(doc)? {
      self.true_vals.exists(doc)
    } else {
      self.false_vals.exists(doc)
    }
  }

  // TODO: getValueFiller needs the types of trueSource and falseSource.
  // Use the default float filler for now, as in FunctionValues.
  fn to_string(&mut self, doc: i32) -> Result<String> {
    Ok(format!(
      "if({},{},{})",
      self.if_vals.to_string(doc)?,
      self.true_vals.to_string(doc)?,
      self.false_vals.to_string(doc)?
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

#[cfg(not(test))]
impl<V> IfValues<V> {
  pub(super) fn first_if_same_type(&self) -> Option<&V> {
    let tag = std::mem::discriminant(&self.if_vals);
    (std::mem::discriminant(&self.true_vals) == tag
      && std::mem::discriminant(&self.false_vals) == tag)
      .then_some(&self.if_vals)
  }

  pub(super) fn map_args<W>(self, mut map: impl FnMut(V) -> W) -> IfValues<W> {
    IfValues {
      if_vals: map(self.if_vals),
      true_vals: map(self.true_vals),
      false_vals: map(self.false_vals),
    }
  }
}
