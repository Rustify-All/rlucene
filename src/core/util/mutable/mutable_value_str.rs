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
use crate::core::index::bytes_ref_builder::BytesRefBuilder;
use crate::core::util::HashCode;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::mutable::mutable_value::MutableValue;
use std::cmp::Ordering;
use std::fmt::{self, Display, Formatter};

/// Mutable string value. When setting `exists` to false, callers must also
/// clear the byte sequence so its length is zero.
pub struct MutableValueStr {
  pub value: BytesRefBuilder<Vec<u8>>,
  pub exists: bool,
}

impl Clone for MutableValueStr {
  fn clone(&self) -> Self {
    let mut value = BytesRefBuilder::new();
    *value.bytes_mut() = self.value.bytes().clone();
    Self {
      value,
      exists: self.exists,
    }
  }
}

impl fmt::Debug for MutableValueStr {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.debug_struct("MutableValueStr")
      .field("value", self.value.bytes())
      .field("exists", &self.exists)
      .finish()
  }
}

impl Default for MutableValueStr {
  fn default() -> Self {
    Self {
      value: BytesRefBuilder::new(),
      exists: true,
    }
  }
}

impl MutableValue for MutableValueStr {
  type Object = String;

  fn to_object(&self) -> Result<Option<String>> {
    debug_assert!(self.exists || self.value.length() == 0);
    self
      .exists
      .then(|| self.value.get_bytes_ref().utf8_to_string())
      .transpose()
  }

  fn copy(&mut self, source: &Self) -> Result<()> {
    self.exists = source.exists;
    self.value.copy_bytes_from_ref(source.value.get_bytes_ref())
  }

  fn duplicate(&self) -> Result<Self> {
    let mut v = Self::default();
    v.value.copy_bytes_from_ref(self.value.get_bytes_ref())?;
    v.exists = self.exists;
    Ok(v)
  }

  fn equals_same_type(&self, other: &Self) -> bool {
    debug_assert!(self.exists || self.value.length() == 0);
    self.value.get_bytes_ref() == other.value.get_bytes_ref() && self.exists == other.exists
  }

  fn compare_same_type(&self, other: &Self) -> Ordering {
    debug_assert!(self.exists || self.value.length() == 0);
    self
      .value
      .get_bytes_ref()
      .cmp(other.value.get_bytes_ref())
      .then_with(|| self.exists.cmp(&other.exists))
  }

  fn exists(&self) -> bool {
    self.exists
  }
}

impl HashCode for MutableValueStr {
  fn hash_code(&self) -> i32 {
    debug_assert!(self.exists || self.value.length() == 0);
    self.value.get_bytes_ref().hash_code()
  }
}

impl PartialEq for MutableValueStr {
  fn eq(&self, other: &Self) -> bool {
    self.equals_same_type(other)
  }
}

impl Display for MutableValueStr {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    if self.exists {
      let bytes = self.value.get_bytes_ref().as_byte_slice();
      f.write_str(std::str::from_utf8(bytes).map_err(|_| fmt::Error)?)
    } else {
      f.write_str("(null)")
    }
  }
}
