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
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::mutable::mutable_value::MutableValue;
use crate::core::util::number::format_java_float;
use crate::core::util::{CoreHelper, HashCode};
use std::cmp::Ordering;
use std::fmt::{self, Display, Formatter};

/// Mutable single-precision value. When setting `exists` to false, callers
/// must also reset `value` to zero.
#[derive(Clone, Copy, Debug)]
pub struct MutableValueFloat {
  pub value: f32,
  pub exists: bool,
}

impl Default for MutableValueFloat {
  fn default() -> Self {
    Self {
      value: 0.0,
      exists: true,
    }
  }
}

impl MutableValue for MutableValueFloat {
  type Object = f32;

  fn to_object(&self) -> Result<Option<f32>> {
    debug_assert!(self.exists || self.value == 0.0);
    Ok(self.exists.then_some(self.value))
  }

  fn copy(&mut self, source: &Self) -> Result<()> {
    *self = *source;
    Ok(())
  }

  fn duplicate(&self) -> Result<Self> {
    Ok(Self {
      value: self.value,
      exists: self.exists,
    })
  }

  fn equals_same_type(&self, other: &Self) -> bool {
    debug_assert!(self.exists || self.value == 0.0);
    self.value == other.value && self.exists == other.exists
  }

  fn compare_same_type(&self, other: &Self) -> Ordering {
    debug_assert!(self.exists || self.value == 0.0);
    CoreHelper::compare_f32(self.value, other.value).then_with(|| self.exists.cmp(&other.exists))
  }

  fn exists(&self) -> bool {
    self.exists
  }
}

impl HashCode for MutableValueFloat {
  fn hash_code(&self) -> i32 {
    debug_assert!(self.exists || self.value == 0.0);
    BitUtil::float_to_int_bits(self.value)
  }
}

impl PartialEq for MutableValueFloat {
  fn eq(&self, other: &Self) -> bool {
    self.equals_same_type(other)
  }
}

impl Display for MutableValueFloat {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    if self.exists {
      f.write_str(&format_java_float(self.value))
    } else {
      f.write_str("(null)")
    }
  }
}
