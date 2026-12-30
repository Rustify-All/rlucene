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
use strum_macros::{Display, EnumCount, FromRepr};

/// Doc values types. Documents can omit a value, but a field must use a consistent
/// doc values type across documents.
#[derive(Debug, PartialEq, Eq, Clone, Copy, FromRepr, Hash, EnumCount, Display)]
#[repr(u8)]
pub enum DocValuesType {
  /// No doc values for this field.
  None,
  /// One `i64` value per document that has this field.
  Numeric,
  /// Per-document bytes.
  /// Values may be larger than 32,766 bytes, but different codecs may
  /// enforce their own limits.
  Binary,
  /// One byte sequence per document with a value. Each document stores an ordinal
  /// into a shared, sorted dictionary of distinct byte sequences. Values can be
  /// looked up by ordinal or by bytes. Each value is limited to 32,766 bytes.
  Sorted,
  /// Numeric values in ascending `i64` order within each document. Repeated values
  /// are retained.
  SortedNumeric,
  /// A sorted set of distinct byte sequences per document. Each document refers
  /// to a shared sorted dictionary by ordinal. Duplicate values within a document
  /// collapse to one ordinal. Each value is limited to 32,766 bytes.
  SortedSet,
}

impl DocValuesType {
  pub(crate) fn name(&self) -> &'static str {
    match self {
      Self::None => "NONE",
      Self::Numeric => "NUMERIC",
      Self::Binary => "BINARY",
      Self::Sorted => "SORTED",
      Self::SortedNumeric => "SORTED_NUMERIC",
      Self::SortedSet => "SORTED_SET",
    }
  }
}

/// Default and padding entries represent fields without doc values.
impl Default for DocValuesType {
  fn default() -> Self {
    DocValuesType::None
  }
}
