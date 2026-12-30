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
use crate::core::util::error::lucene_error::Result;
use crate::core::util::mutable::mutable_value_int::MutableValueInt;
use crate::queries::function::function_values::{FunctionValues, ValueFiller};
use crate::queries::function::value_source_scorer::{ValueSourceMatcher, ValueSourceScorer};

/// A [`FunctionValues`] implementation for integer values. Implementations control
/// how values are loaded through [`IntDocValues::int_val`].
pub trait IntDocValues: Sized + FunctionValues<Object = i32> {
  fn int_val(values: &mut Self, doc: i32) -> Result<i32>;

  fn get_range_scorer<LR: LeafReader>(
    values: Self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<ValueSourceScorer<Self, IntRange>> {
    let lower = lower_val.map(str::parse).transpose()?;
    let upper = upper_val.map(str::parse).transpose()?;
    let range = IntRange::new(lower, upper, include_lower, include_upper);
    ValueSourceScorer::new(reader_context, values, range, None)
  }

  fn get_value_filler(values: &mut Self) -> impl ValueFiller {
    IntValueFiller {
      values,
      mval: MutableValueInt::default(),
    }
  }
}

struct IntValueFiller<'a, V> {
  values: &'a mut V,
  mval: MutableValueInt,
}

impl<V: IntDocValues> ValueFiller for IntValueFiller<'_, V> {
  type Value = MutableValueInt;

  fn get_value(&self) -> &Self::Value {
    &self.mval
  }

  fn fill_value(&mut self, doc: i32) -> Result<()> {
    self.mval.value = IntDocValues::int_val(self.values, doc)?;
    self.mval.exists = self.values.exists(doc)?;
    Ok(())
  }
}

pub struct IntRange {
  lower: i32,
  upper: i32,
}

impl IntRange {
  pub(crate) fn new(
    lower: Option<i32>,
    upper: Option<i32>,
    include_lower: bool,
    include_upper: bool,
  ) -> Self {
    // Use inclusive comparisons below. Move exclusive bounds inward by one
    // and saturate at the integer limits to avoid wrapping to the other end.
    let lower = match lower {
      None => i32::MIN,
      Some(n) if !include_lower => n.saturating_add(1),
      Some(n) => n,
    };
    let upper = match upper {
      None => i32::MAX,
      Some(n) if !include_upper => n.saturating_sub(1),
      Some(n) => n,
    };
    Self { lower, upper }
  }
}

impl<V: IntDocValues> ValueSourceMatcher<V> for IntRange {
  fn matches(&mut self, values: &mut V, doc: i32) -> Result<bool> {
    if !values.exists(doc)? {
      return Ok(false);
    }
    let val = IntDocValues::int_val(values, doc)?;
    Ok(val >= self.lower && val <= self.upper)
  }
}
