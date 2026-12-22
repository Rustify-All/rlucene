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
use super::dual_float_function::{DualFloatFunction, DualFloatValues, LeafDualFloatValues};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_values::FunctionValues;
use crate::queries::function::value_source::{ValueSource, ValueSourceEnum};
use std::fmt::{self, Display};

/// Raises the base `a` to the power `b`.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct PowFloatFunction {
  a: Box<ValueSourceEnum>,
  b: Box<ValueSourceEnum>,
}

impl PowFloatFunction {
  /// `a` is the base and `b` is the exponent.
  pub fn new<A: Into<ValueSourceEnum>, B: Into<ValueSourceEnum>>(a: A, b: B) -> Self {
    Self {
      a: Box::new(a.into()),
      b: Box::new(b.into()),
    }
  }
}

impl DualFloatFunction for PowFloatFunction {
  fn name() -> &'static str {
    "pow"
  }

  fn func<A: FunctionValues, B: FunctionValues>(
    doc: i32,
    a_vals: &mut A,
    b_vals: &mut B,
  ) -> Result<f32> {
    let a = f64::from(a_vals.float_val(doc)?);
    let b = f64::from(b_vals.float_val(doc)?);
    // Java Math.pow returns NaN for these exponents even when the base is 1.
    if b.is_nan() || (a.abs() == 1.0 && b.is_infinite()) {
      return Ok(f32::NAN);
    }
    Ok(a.powf(b) as f32)
  }
}

impl ValueSource for PowFloatFunction {
  type Values<LR: LeafReader> = LeafDualFloatValues<Self, LR>;

  fn description(&self) -> String {
    format!(
      "{}({},{})",
      Self::name(),
      self.a.description(),
      self.b.description()
    )
  }

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    let a_vals = self.a.get_values(searcher, context)?;
    let b_vals = self.b.get_values(searcher, context)?;
    Ok(DualFloatValues::new(a_vals, b_vals))
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    self.a.create_weight(searcher)?;
    self.b.create_weight(searcher)
  }
}

impl Display for PowFloatFunction {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
