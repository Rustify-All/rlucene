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
use std::sync::Arc;

/// A comparison operator for use in a conditional.
pub trait ComparisonBoolFunction: Eq + Hash + Clone {
  /// Compares the two operands for the current document and returns the Boolean result.
  fn compare<L: FunctionValues, R: FunctionValues>(
    doc: i32,
    lhs: &mut L,
    rhs: &mut R,
  ) -> Result<bool>;
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct ComparisonBoolFunctionSource<F, L, R> {
  lhs: L,
  rhs: R,
  name: Arc<str>,
  function: PhantomData<F>,
}

impl<F: ComparisonBoolFunction, L: ValueSource, R: ValueSource>
  ComparisonBoolFunctionSource<F, L, R>
{
  pub fn new<N: Into<Arc<str>>>(lhs: L, rhs: R, name: N) -> Self {
    Self {
      lhs,
      rhs,
      name: name.into(),
      function: PhantomData,
    }
  }

  /// Uniquely identifies the operation, for example "gt", "lt" or "gte".
  pub fn name(&self) -> &str {
    &self.name
  }
}

impl<F: ComparisonBoolFunction, L: ValueSource, R: ValueSource> BoolFunction
  for ComparisonBoolFunctionSource<F, L, R>
{
}

impl<F: ComparisonBoolFunction, L: ValueSource, R: ValueSource> ValueSource
  for ComparisonBoolFunctionSource<F, L, R>
{
  type Values<LR: LeafReader> = ComparisonBoolValues<F, L::Values<LR>, R::Values<LR>>;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    let lhs_val = self.lhs.get_values(searcher, context)?;
    let rhs_val = self.rhs.get_values(searcher, context)?;
    Ok(ComparisonBoolValues {
      lhs_val,
      rhs_val,
      comp_label: self.name.clone(),
      function: PhantomData,
    })
  }

  fn description(&self) -> String {
    format!(
      "{}({},{})",
      self.name(),
      self.lhs.description(),
      self.rhs.description()
    )
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    self.lhs.create_weight(searcher)?;
    self.rhs.create_weight(searcher)
  }
}

impl<F: ComparisonBoolFunction, L: ValueSource, R: ValueSource> Display
  for ComparisonBoolFunctionSource<F, L, R>
{
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}

pub struct ComparisonBoolValues<F, L, R> {
  lhs_val: L,
  rhs_val: R,
  comp_label: Arc<str>,
  function: PhantomData<F>,
}

impl<F: ComparisonBoolFunction, L: FunctionValues, R: FunctionValues> BoolDocValues
  for ComparisonBoolValues<F, L, R>
{
  fn bool_val(values: &mut Self, doc: i32) -> Result<bool> {
    F::compare(doc, &mut values.lhs_val, &mut values.rhs_val)
  }
}

impl<F: ComparisonBoolFunction, L: FunctionValues, R: FunctionValues> FunctionValues
  for ComparisonBoolValues<F, L, R>
{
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
    Ok(format!(
      "{}({},{})",
      self.comp_label,
      self.lhs_val.to_string(doc)?,
      self.rhs_val.to_string(doc)?
    ))
  }

  fn exists(&mut self, doc: i32) -> Result<bool> {
    Ok(self.lhs_val.exists(doc)? && self.rhs_val.exists(doc)?)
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
