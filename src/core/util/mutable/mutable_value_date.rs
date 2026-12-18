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
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::mutable::mutable_value::MutableValue;
use crate::core::util::mutable::mutable_value_long::MutableValueLong;
use chrono::{DateTime, Utc};
use std::cmp::Ordering;
use std::fmt::{self, Display, Formatter};

/// A date stored as milliseconds since the Unix epoch.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MutableValueDate {
  pub base: MutableValueLong,
}

impl MutableValue for MutableValueDate {
  type Object = DateTime<Utc>;

  fn to_object(&self) -> Result<Option<DateTime<Utc>>> {
    if !self.base.exists {
      return Ok(None);
    }
    let value = self.base.value;
    DateTime::from_timestamp_millis(value)
      .map(Some)
      .ok_or_else(|| LuceneError::illegal_argument(format!("date is out of range: {value}")))
  }

  fn copy(&mut self, source: &Self) -> Result<()> {
    self.base.copy(&source.base)
  }

  fn duplicate(&self) -> Result<Self> {
    Ok(Self {
      base: MutableValueLong {
        value: self.base.value,
        exists: self.base.exists,
      },
    })
  }

  fn equals_same_type(&self, other: &Self) -> bool {
    self.base.equals_same_type(&other.base)
  }

  fn compare_same_type(&self, other: &Self) -> Ordering {
    self.base.compare_same_type(&other.base)
  }

  fn exists(&self) -> bool {
    self.base.exists
  }
}

impl HashCode for MutableValueDate {
  fn hash_code(&self) -> i32 {
    self.base.hash_code()
  }
}

impl Display for MutableValueDate {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    match self.to_object().map_err(|_| fmt::Error)? {
      Some(date) => write!(f, "{}", date.format("%a %b %d %T UTC %Y")),
      None => f.write_str("(null)"),
    }
  }
}
