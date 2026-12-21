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
use crate::core::util::error::lucene_error::Result;
use crate::core::util::mutable::mutable_value_float::MutableValueFloat;
use crate::queries::function::function_values::{FunctionValues, ValueFiller};

/// A [`FunctionValues`] implementation for float values. Implementations control
/// how values are loaded through [`FloatDocValues::float_val`].
pub trait FloatDocValues: Sized + FunctionValues<Value = MutableValueFloat> {
  fn float_val(values: &mut Self, doc: i32) -> Result<f32>;

  fn get_value_filler(values: &mut Self) -> impl ValueFiller {
    FloatValueFiller {
      values,
      mval: MutableValueFloat::default(),
    }
  }
}

struct FloatValueFiller<'a, V> {
  values: &'a mut V,
  mval: MutableValueFloat,
}

impl<V: FloatDocValues> ValueFiller for FloatValueFiller<'_, V> {
  type Value = MutableValueFloat;

  fn get_value(&self) -> &Self::Value {
    &self.mval
  }

  fn fill_value(&mut self, doc: i32) -> Result<()> {
    self.mval.value = FloatDocValues::float_val(self.values, doc)?;
    self.mval.exists = self.values.exists(doc)?;
    Ok(())
  }
}
