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
use super::multi_function;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::docvalues::bool_doc_values::BoolDocValues;
use crate::queries::function::function_values::{
  FloatRange, FunctionValues, LeafFunctionValues, ValueFiller,
};
use crate::queries::function::value_source::{ValueSource, ValueSourceEnum};
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};
use std::hash::Hash;
use std::marker::PhantomData;

/// Defines the Boolean operation that [`MultiBoolFunctionSource`] applies
/// to the values of several wrapped sources.
pub trait MultiBoolFunction: Eq + Hash + Clone {
  fn name() -> &'static str;

  fn func<V: FunctionValues>(doc: i32, values: &mut [V]) -> Result<bool>;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MultiBoolFunctionSource<F> {
  sources: Vec<ValueSourceEnum>,
  function: PhantomData<F>,
}

impl<F: MultiBoolFunction> MultiBoolFunctionSource<F> {
  pub fn new<S: Into<Vec<ValueSourceEnum>>>(sources: S) -> Self {
    Self {
      sources: sources.into(),
      function: PhantomData,
    }
  }
}

impl<F: MultiBoolFunction> BoolFunction for MultiBoolFunctionSource<F> {}

impl<F: MultiBoolFunction> ValueSource for MultiBoolFunctionSource<F> {
  type Values<LR: LeafReader> = MultiBoolValues<F, LeafFunctionValues<LR>>;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    ctx: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    Ok(MultiBoolValues {
      values: multi_function::vals_arr(&self.sources, searcher, ctx)?,
      function: PhantomData,
    })
  }

  fn description(&self) -> String {
    multi_function::description(F::name(), &self.sources)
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

impl<F: MultiBoolFunction> Display for MultiBoolFunctionSource<F> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}

pub struct MultiBoolValues<F, V> {
  values: Vec<V>,
  function: PhantomData<F>,
}

impl<F: MultiBoolFunction, V: FunctionValues> BoolDocValues for MultiBoolValues<F, V> {
  fn bool_val(values: &mut Self, doc: i32) -> Result<bool> {
    F::func(doc, &mut values.values)
  }
}

impl<F: MultiBoolFunction, V: FunctionValues> FunctionValues for MultiBoolValues<F, V> {
  type Object = bool;
  type RangeScorer = ValueSourceScorer<Self, FloatRange>;

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    BoolDocValues::bool_val(self, doc)
  }

  fn byte_val(&mut self, doc: i32) -> Result<i8> {
    Ok(self.bool_val(doc)? as i8)
  }

  fn short_val(&mut self, doc: i32) -> Result<i16> {
    Ok(self.bool_val(doc)? as i16)
  }

  fn float_val(&mut self, doc: i32) -> Result<f32> {
    Ok(if self.bool_val(doc)? { 1.0 } else { 0.0 })
  }

  fn int_val(&mut self, doc: i32) -> Result<i32> {
    Ok(self.bool_val(doc)? as i32)
  }

  fn long_val(&mut self, doc: i32) -> Result<i64> {
    Ok(self.bool_val(doc)? as i64)
  }

  fn double_val(&mut self, doc: i32) -> Result<f64> {
    Ok(if self.bool_val(doc)? { 1.0 } else { 0.0 })
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    Ok(Some(self.bool_val(doc)?.to_string()))
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<bool>> {
    if self.exists(doc)? {
      Ok(Some(self.bool_val(doc)?))
    } else {
      Ok(None)
    }
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    multi_function::to_string(F::name(), &mut self.values, doc)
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
    BoolDocValues::get_value_filler(self)
  }
}
