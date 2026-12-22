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
use super::single_function::SingleFunction;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::format_java_float;
use crate::queries::function::docvalues::float_doc_values::FloatDocValues;
use crate::queries::function::function_values::{FloatRange, FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};
use std::hash::Hash;
use std::marker::PhantomData;

/// A simple float function with a single argument.
pub trait SimpleFloatFunction: Eq + Hash + Clone {
  fn name() -> &'static str;

  fn func<V: FunctionValues>(doc: i32, vals: &mut V) -> Result<f32>;
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct SimpleFloatFunctionSource<F, S> {
  base: SingleFunction<S>,
  function: PhantomData<F>,
}

impl<F: SimpleFloatFunction, S: ValueSource> SimpleFloatFunctionSource<F, S> {
  pub fn new(source: S) -> Self {
    Self {
      base: SingleFunction::new(source, F::name()),
      function: PhantomData,
    }
  }
}

impl<F: SimpleFloatFunction, S: ValueSource> ValueSource for SimpleFloatFunctionSource<F, S> {
  type Values<LR: LeafReader> = SimpleFloatValues<F, S::Values<LR>>;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    Ok(SimpleFloatValues {
      vals: self.base.source.get_values(searcher, context)?,
      function: PhantomData,
    })
  }

  fn description(&self) -> String {
    self.base.description()
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    self.base.create_weight(searcher)
  }
}

impl<F: SimpleFloatFunction, S: ValueSource> Display for SimpleFloatFunctionSource<F, S> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}

pub struct SimpleFloatValues<F, V> {
  vals: V,
  function: PhantomData<F>,
}

impl<F: SimpleFloatFunction, V: FunctionValues> FloatDocValues for SimpleFloatValues<F, V> {
  fn float_val(values: &mut Self, doc: i32) -> Result<f32> {
    F::func(doc, &mut values.vals)
  }
}

impl<F: SimpleFloatFunction, V: FunctionValues> FunctionValues for SimpleFloatValues<F, V> {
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
    FloatDocValues::get_value_filler(self)
  }
}
