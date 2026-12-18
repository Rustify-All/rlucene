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
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::search::double_values::DoubleValues;
use crate::core::util::error::lucene_error::Result;

/// Per-segment, per-document long values which can be calculated at search time.
pub trait LongValues {
  /// Get the long value for the current document.
  /// Borrow scores at the point of use, as in [`DoubleValues::double_value`].
  fn long_value(&mut self, scores: Option<&mut dyn DoubleValues>) -> Result<i64>;

  /// Advance to the given document ID, returning true if it has a value.
  fn advance_exact(&mut self, doc: i32) -> Result<bool>;
}

// NumericDocValues already exposes both operations of Java's toLongValues adapter.
impl<N: NumericDocValues> LongValues for N {
  #[inline]
  fn long_value(&mut self, _scores: Option<&mut dyn DoubleValues>) -> Result<i64> {
    NumericDocValues::long_value(self)
  }

  #[inline]
  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    DocValuesIterator::advance_exact(self, doc)
  }
}
