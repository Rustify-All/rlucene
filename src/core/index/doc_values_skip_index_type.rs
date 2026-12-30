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
use strum_macros::{Display, FromRepr};

use crate::core::index::doc_values_type::DocValuesType;

// TODO: Support precomputed aggregates for integer and floating-point values.
/// Options for skip indexes on doc values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, FromRepr, Hash, Display)]
#[repr(u8)]
pub enum DocValuesSkipIndexType {
  /// No skip index should be created.
  None,
  /// Records bounds for intervals of document IDs. Numeric and sorted numeric
  /// fields use numeric values. Sorted and sorted set fields use term ordinals.
  /// Binary fields do not support this skip index.
  Range,
}

impl DocValuesSkipIndexType {
  /// Returns whether this skip index can be used with the given doc values type.
  pub fn is_compatible_with(&self, dv_type: DocValuesType) -> bool {
    match self {
      Self::None => true,
      Self::Range => matches!(
        dv_type,
        DocValuesType::Numeric
          | DocValuesType::SortedNumeric
          | DocValuesType::Sorted
          | DocValuesType::SortedSet
      ),
    }
  }
}
/// Default and padding entries have no skip index.
impl Default for DocValuesSkipIndexType {
  fn default() -> Self {
    Self::None
  }
}
