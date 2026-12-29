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
use crate::core::util::HashCode;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::mutable::mutable_value::MutableValue;
use std::cmp::Ordering;
use std::fmt::{self, Display, Formatter};

/// Mutable 64-bit integer. When setting `exists` to false, callers must also
/// reset `value` to zero.
#[derive(Clone, Copy, Debug)]
pub struct MutableValueLong {
  pub value: i64,
  pub exists: bool,
}

impl Default for MutableValueLong {
  fn default() -> Self {
    Self {
      value: 0,
      exists: true,
    }
  }
}

impl MutableValue for MutableValueLong {
  type Object = i64;

  fn to_object(&self) -> Result<Option<i64>> {
    debug_assert!(self.exists || self.value == 0);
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
    debug_assert!(self.exists || self.value == 0);
    self.value == other.value && self.exists == other.exists
  }

  fn compare_same_type(&self, other: &Self) -> Ordering {
    debug_assert!(self.exists || self.value == 0);
    self
      .value
      .cmp(&other.value)
      .then_with(|| self.exists.cmp(&other.exists))
  }

  fn exists(&self) -> bool {
    self.exists
  }
}

impl HashCode for MutableValueLong {
  fn hash_code(&self) -> i32 {
    debug_assert!(self.exists || self.value == 0);
    (self.value as i32).wrapping_add((self.value >> 32) as i32)
  }
}

impl PartialEq for MutableValueLong {
  fn eq(&self, other: &Self) -> bool {
    self.equals_same_type(other)
  }
}

impl Display for MutableValueLong {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    if self.exists {
      Display::fmt(&self.value, f)
    } else {
      f.write_str("(null)")
    }
  }
}
