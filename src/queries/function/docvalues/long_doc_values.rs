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
use crate::core::util::mutable::mutable_value_long::MutableValueLong;
use crate::queries::function::function_values::{FunctionValues, ValueFiller};
use crate::queries::function::value_source_scorer::{ValueSourceMatcher, ValueSourceScorer};

/// A [`FunctionValues`] implementation for long values. Implementations control
/// how values are loaded through [`LongDocValues::long_val`].
pub trait LongDocValues: Sized + FunctionValues<Value = MutableValueLong> {
  fn long_val(values: &mut Self, doc: i32) -> Result<i64>;

  fn external_to_long(&self, ext_val: &str) -> Result<i64> {
    Ok(ext_val.parse()?)
  }

  fn get_range_scorer<LR: LeafReader>(
    values: Self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<ValueSourceScorer<Self, LongRange>> {
    // Adjust the endpoints so all ranges use the same comparisons.
    let lower = if let Some(s) = lower_val {
      let mut lower = values.external_to_long(s)?;
      if !include_lower && lower < i64::MAX {
        lower += 1;
      }
      lower
    } else {
      i64::MIN
    };
    let upper = if let Some(s) = upper_val {
      let mut upper = values.external_to_long(s)?;
      if !include_upper && upper > i64::MIN {
        upper -= 1;
      }
      upper
    } else {
      i64::MAX
    };
    ValueSourceScorer::new(reader_context, values, LongRange { lower, upper }, None)
  }

  fn get_value_filler(values: &mut Self) -> impl ValueFiller {
    LongValueFiller {
      values,
      mval: MutableValueLong::default(),
    }
  }
}

struct LongValueFiller<'a, V> {
  values: &'a mut V,
  mval: MutableValueLong,
}

impl<V: LongDocValues> ValueFiller for LongValueFiller<'_, V> {
  type Value = MutableValueLong;

  fn get_value(&self) -> &Self::Value {
    &self.mval
  }

  fn fill_value(&mut self, doc: i32) -> Result<()> {
    self.mval.value = LongDocValues::long_val(self.values, doc)?;
    self.mval.exists = self.values.exists(doc)?;
    Ok(())
  }
}

pub struct LongRange {
  lower: i64,
  upper: i64,
}
impl<V: LongDocValues> ValueSourceMatcher<V> for LongRange {
  fn matches(&mut self, values: &mut V, doc: i32) -> Result<bool> {
    if !values.exists(doc)? {
      return Ok(false);
    }
    let val = LongDocValues::long_val(values, doc)?;
    Ok(val >= self.lower && val <= self.upper)
  }
}
