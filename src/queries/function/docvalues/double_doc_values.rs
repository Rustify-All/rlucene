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
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::mutable::mutable_value_double::MutableValueDouble;
use crate::queries::function::function_values::{FunctionValues, ValueFiller};
use crate::queries::function::value_source_scorer::{ValueSourceMatcher, ValueSourceScorer};

/// A [`FunctionValues`] implementation for double values. Implementations control
/// how values are loaded through [`DoubleDocValues::double_val`].
pub trait DoubleDocValues: Sized + FunctionValues<Value = MutableValueDouble> {
  fn double_val(values: &mut Self, doc: i32) -> Result<f64>;

  fn get_range_scorer<LR: LeafReader>(
    values: Self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<ValueSourceScorer<Self, DoubleRange>> {
    let lower = match lower_val {
      None => f64::NEG_INFINITY,
      Some(s) => s
        .trim()
        .parse::<f64>()
        .map_err(|_| LuceneError::illegal_argument(format!("Invalid double: {s}")))?,
    };
    let upper = match upper_val {
      None => f64::INFINITY,
      Some(s) => s
        .trim()
        .parse::<f64>()
        .map_err(|_| LuceneError::illegal_argument(format!("Invalid double: {s}")))?,
    };

    ValueSourceScorer::new(
      reader_context,
      values,
      DoubleRange {
        lower,
        upper,
        include_lower,
        include_upper,
      },
      None,
    )
  }

  fn get_value_filler(values: &mut Self) -> impl ValueFiller {
    DoubleValueFiller {
      values,
      mval: MutableValueDouble::default(),
    }
  }
}

struct DoubleValueFiller<'a, V> {
  values: &'a mut V,
  mval: MutableValueDouble,
}

impl<V: DoubleDocValues> ValueFiller for DoubleValueFiller<'_, V> {
  type Value = MutableValueDouble;

  fn get_value(&self) -> &Self::Value {
    &self.mval
  }

  fn fill_value(&mut self, doc: i32) -> Result<()> {
    self.mval.value = DoubleDocValues::double_val(self.values, doc)?;
    self.mval.exists = self.values.exists(doc)?;
    Ok(())
  }
}

pub struct DoubleRange {
  lower: f64,
  upper: f64,
  include_lower: bool,
  include_upper: bool,
}
impl<V: DoubleDocValues> ValueSourceMatcher<V> for DoubleRange {
  fn matches(&mut self, values: &mut V, doc: i32) -> Result<bool> {
    if !values.exists(doc)? {
      return Ok(false);
    }
    let val = DoubleDocValues::double_val(values, doc)?;
    let lower = if self.include_lower {
      val >= self.lower
    } else {
      val > self.lower
    };
    let upper = if self.include_upper {
      val <= self.upper
    } else {
      val < self.upper
    };
    Ok(lower && upper)
  }
}
