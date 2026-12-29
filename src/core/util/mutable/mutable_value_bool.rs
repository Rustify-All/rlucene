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

/// Mutable Boolean value. When setting `exists` to false, callers must also
/// set `value` to false.
#[derive(Clone, Copy, Debug)]
pub struct MutableValueBool {
  pub value: bool,
  pub exists: bool,
}

impl Default for MutableValueBool {
  fn default() -> Self {
    Self {
      value: false,
      exists: true,
    }
  }
}

impl MutableValue for MutableValueBool {
  type Object = bool;

  fn to_object(&self) -> Result<Option<bool>> {
    debug_assert!(self.exists || !self.value);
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
    debug_assert!(self.exists || !self.value);
    self.value == other.value && self.exists == other.exists
  }

  fn compare_same_type(&self, other: &Self) -> Ordering {
    debug_assert!(self.exists || !self.value);
    self
      .value
      .cmp(&other.value)
      .then_with(|| self.exists.cmp(&other.exists))
  }

  fn exists(&self) -> bool {
    self.exists
  }
}

impl HashCode for MutableValueBool {
  fn hash_code(&self) -> i32 {
    debug_assert!(self.exists || !self.value);
    if self.value {
      2
    } else {
      i32::from(self.exists)
    }
  }
}

impl PartialEq for MutableValueBool {
  fn eq(&self, other: &Self) -> bool {
    self.equals_same_type(other)
  }
}

impl Display for MutableValueBool {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    if self.exists {
      Display::fmt(&self.value, f)
    } else {
      f.write_str("(null)")
    }
  }
}
