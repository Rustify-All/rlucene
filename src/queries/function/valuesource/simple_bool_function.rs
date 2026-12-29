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
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::docvalues::bool_doc_values::BoolDocValues;
use crate::queries::function::function_values::{FloatRange, FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};
use std::hash::Hash;
use std::marker::PhantomData;

/// Defines the Boolean operation that [`SimpleBoolFunctionSource`] applies
/// to a single wrapped source, for example to check whether a field has
/// a value or to invert its Boolean value.
pub trait SimpleBoolFunction: Eq + Hash + Clone {
  fn name() -> &'static str;

  fn func<V: FunctionValues>(doc: i32, vals: &mut V) -> Result<bool>;
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct SimpleBoolFunctionSource<F, S> {
  source: S,
  function: PhantomData<F>,
}

impl<F: SimpleBoolFunction, S: ValueSource> SimpleBoolFunctionSource<F, S> {
  pub fn new(source: S) -> Self {
    Self {
      source,
      function: PhantomData,
    }
  }
}

impl<F: SimpleBoolFunction, S: ValueSource> BoolFunction for SimpleBoolFunctionSource<F, S> {}

impl<F: SimpleBoolFunction, S: ValueSource> ValueSource for SimpleBoolFunctionSource<F, S> {
  type Values<LR: LeafReader> = SimpleBoolValues<F, S::Values<LR>>;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    Ok(SimpleBoolValues {
      vals: self.source.get_values(searcher, context)?,
      function: PhantomData,
    })
  }

  fn description(&self) -> String {
    format!("{}({})", F::name(), self.source.description())
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    self.source.create_weight(searcher)
  }
}

impl<F: SimpleBoolFunction, S: ValueSource> Display for SimpleBoolFunctionSource<F, S> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}

pub struct SimpleBoolValues<F, V> {
  vals: V,
  function: PhantomData<F>,
}

impl<F: SimpleBoolFunction, V: FunctionValues> BoolDocValues for SimpleBoolValues<F, V> {
  fn bool_val(values: &mut Self, doc: i32) -> Result<bool> {
    F::func(doc, &mut values.vals)
  }
}

impl<F: SimpleBoolFunction, V: FunctionValues> FunctionValues for SimpleBoolValues<F, V> {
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
    Ok(format!("{}({})", F::name(), self.vals.to_string(doc)?))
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
