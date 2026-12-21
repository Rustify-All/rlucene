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
use crate::core::util::mutable::mutable_value_bool::MutableValueBool;
use crate::queries::function::function_values::{FunctionValues, ValueFiller};

/// A [`FunctionValues`] implementation for boolean values. Implementations control
/// how values are loaded through [`BoolDocValues::bool_val`].
pub trait BoolDocValues: Sized + FunctionValues<Value = MutableValueBool> {
  fn bool_val(values: &mut Self, doc: i32) -> Result<bool>;

  fn get_value_filler(values: &mut Self) -> impl ValueFiller {
    BoolValueFiller {
      values,
      mval: MutableValueBool::default(),
    }
  }
}

struct BoolValueFiller<'a, V> {
  values: &'a mut V,
  mval: MutableValueBool,
}

impl<V: BoolDocValues> ValueFiller for BoolValueFiller<'_, V> {
  type Value = MutableValueBool;

  fn get_value(&self) -> &Self::Value {
    &self.mval
  }

  fn fill_value(&mut self, doc: i32) -> Result<()> {
    self.mval.value = BoolDocValues::bool_val(self.values, doc)?;
    self.mval.exists = self.values.exists(doc)?;
    Ok(())
  }
}
