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
use std::borrow::Cow;
use std::env;

use strum::EnumCount;
use strum_macros::{EnumCount, FromRepr};

use crate::core::util::error::lucene_error::{LuceneError, Result};

/// A hint about the expected pattern of reads from storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, EnumCount, FromRepr)]
#[repr(u8)]
pub enum ReadAdvice {
  /// Mostly sequential reads. The system should cache the most frequently used pages.
  Normal,
  /// Random access, either through frequent
  /// [`IndexInput::seek`](crate::core::store::index_input::IndexInput::seek) calls
  /// followed by short reads, or through absolute reads in arbitrary order with
  /// [`RandomAccessInput`](crate::core::store::random_access_input::RandomAccessInput).
  Random,
  /// Data is expected to be read sequentially with very little seeking at
  /// most. The system may read ahead aggressively and free pages soon
  /// after they are accessed.
  Sequential,
  /// Random access to data expected to fit in memory. A directory may load
  /// the file explicitly or ask the system to bring it into the page cache
  /// when opened. Use only for very small files that are highly likely to fit in RAM.
  RandomPreload,
}

impl ReadAdvice {
  pub fn values() -> impl Iterator<Item = Self> {
    (0..Self::COUNT).filter_map(|v| Self::from_repr(v as u8))
  }

  pub fn from_str_custom(s: &str) -> Option<ReadAdvice> {
    let uppercase = if s.is_ascii() {
      Cow::Borrowed(s)
    } else {
      Cow::Owned(s.to_uppercase())
    };
    match uppercase.as_ref() {
      value if value.eq_ignore_ascii_case("NORMAL") => Some(ReadAdvice::Normal),
      value if value.eq_ignore_ascii_case("RANDOM") => Some(ReadAdvice::Random),
      value if value.eq_ignore_ascii_case("SEQUENTIAL") => Some(ReadAdvice::Sequential),
      value if value.eq_ignore_ascii_case("RANDOM_PRELOAD") => Some(ReadAdvice::RandomPreload),
      _ => None,
    }
  }
  pub fn default_read_advice() -> Result<ReadAdvice> {
    match env::var("apache.lucene.store.defaultReadAdvice") {
      Ok(value) => ReadAdvice::from_str_custom(&value).ok_or_else(|| {
        LuceneError::illegal_argument(format!("Invalid default read advice: {value}"))
      }),
      Err(env::VarError::NotPresent) => Ok(ReadAdvice::Random),
      Err(error) => Err(LuceneError::illegal_argument(error.to_string())),
    }
  }
}
