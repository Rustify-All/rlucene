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
use crate::core::index::bytes_ref_builder::BytesRefBuilder;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::function::function_values::{FloatRange, FunctionValues, LeafFunctionValues};
use crate::queries::function::value_source::{ValueSource, ValueSourceEnum};
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};

/// Returns the first available value for a document. A final ConstValueSource
/// supplies a default when none of the preceding fields have a value.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct DefFunction {
  sources: Vec<ValueSourceEnum>,
}

impl DefFunction {
  pub fn new<S: Into<Vec<ValueSourceEnum>>>(sources: S) -> Self {
    Self {
      sources: sources.into(),
    }
  }

  fn name() -> &'static str {
    "def"
  }
}

impl ValueSource for DefFunction {
  type Values<LR: LeafReader> = DefValues<LeafFunctionValues<LR>>;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    Ok(DefValues {
      values: multi_function::vals_arr(&self.sources, searcher, context)?,
    })
  }

  fn description(&self) -> String {
    multi_function::description(Self::name(), &self.sources)
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    for source in &mut self.sources {
      source.create_weight(searcher)?;
    }
    Ok(())
  }
}

impl Display for DefFunction {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}

pub struct DefValues<V> {
  values: Vec<V>,
}

impl<V: FunctionValues> DefValues<V> {
  fn get(&mut self, doc: i32) -> Result<&mut V> {
    let Some((last, rest)) = self.values.split_last_mut() else {
      return Err(LuceneError::illegal_state("def() has no value sources"));
    };
    for vals in rest {
      if vals.exists(doc)? {
        return Ok(vals);
      }
    }
    Ok(last)
  }
}

impl<V: FunctionValues> FunctionValues for DefValues<V> {
  type Object = V::Object;
  type RangeScorer = ValueSourceScorer<Self, FloatRange>;

  fn byte_val(&mut self, doc: i32) -> Result<i8> {
    self.get(doc)?.byte_val(doc)
  }

  fn short_val(&mut self, doc: i32) -> Result<i16> {
    self.get(doc)?.short_val(doc)
  }

  fn float_val(&mut self, doc: i32) -> Result<f32> {
    self.get(doc)?.float_val(doc)
  }

  fn int_val(&mut self, doc: i32) -> Result<i32> {
    self.get(doc)?.int_val(doc)
  }

  fn long_val(&mut self, doc: i32) -> Result<i64> {
    self.get(doc)?.long_val(doc)
  }

  fn double_val(&mut self, doc: i32) -> Result<f64> {
    self.get(doc)?.double_val(doc)
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    self.get(doc)?.str_val(doc)
  }

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    self.get(doc)?.bool_val(doc)
  }

  fn bytes_val(&mut self, doc: i32, target: &mut BytesRefBuilder<Vec<u8>>) -> Result<bool> {
    self.get(doc)?.bytes_val(doc, target)
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<Self::Object>> {
    self.get(doc)?.object_val(doc)
  }

  fn exists(&mut self, doc: i32) -> Result<bool> {
    multi_function::any_exists(doc, &mut self.values)
  }

  // TODO: getValueFiller needs ValueSource.type() to determine the correct type.
  // Inherit the default float filler from FunctionValues.
  fn to_string(&mut self, doc: i32) -> Result<String> {
    multi_function::to_string(DefFunction::name(), &mut self.values, doc)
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
impl<V> DefValues<V> {
  pub(super) fn first_if_same_type(&self) -> Option<&V> {
    multi_function::first_if_same_type(&self.values)
  }

  pub(super) fn map_args<W>(self, map: impl FnMut(V) -> W) -> DefValues<W> {
    DefValues {
      values: self.values.into_iter().map(map).collect(),
    }
  }
}
