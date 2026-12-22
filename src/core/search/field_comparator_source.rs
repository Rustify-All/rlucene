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
use std::fmt::{Display, Formatter};
use std::hash::Hash;

use crate::core::search::double_values_source::DoubleValuesComparatorSource;
use crate::core::search::field_comparator::{FieldComparator, FieldComparatorEnum};
use crate::core::search::long_values_source::LongValuesComparatorSource;
use crate::core::search::pruning::Pruning;
use crate::core::util::core_helper::IdentityArc;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::value_source::ValueSourceComparatorSource;

/// Provides a [`FieldComparator`]
/// for custom field sorting.
///
/// # Lucene Experimental
/// This API is experimental and may change in future versions.
pub trait FieldComparatorSource: Display + Clone {
  type Comparator: FieldComparator;

  /// Creates a comparator for the field in the given index.
  ///
  /// # Arguments
  /// - `field_name`: The name of the field to create a comparator for.
  /// - `num_hits`: The number of hits.
  /// - `pruning`: The pruning strategy to use.
  /// - `reversed`: Whether the sorting should be reversed.
  ///
  /// # Returns
  /// A new [`FieldComparator`] instance.
  ///
  /// # Errors
  /// Returns an error if the comparator could not be created due to I/O
  /// issues or invalid parameters.
  fn new_comparator(
    &self,
    field_name: &str,
    num_hits: usize,
    pruning: Pruning,
    reversed: bool,
  ) -> Result<Self::Comparator>;
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum FieldComparatorSourceEnum {
  DoubleValues(IdentityArc<DoubleValuesComparatorSource>),
  LongValues(IdentityArc<LongValuesComparatorSource>),
  ValueSource(IdentityArc<ValueSourceComparatorSource>),
  #[cfg(test)]
  Elevation(
    IdentityArc<crate::test::core::search::test_elevation_comparator::ElevationComparatorSource>,
  ),
}

impl FieldComparatorSource for FieldComparatorSourceEnum {
  type Comparator = FieldComparatorEnum;

  fn new_comparator(
    &self,
    field_name: &str,
    num_hits: usize,
    pruning: Pruning,
    reversed: bool,
  ) -> Result<Self::Comparator> {
    match self {
      Self::DoubleValues(source) => source
        .object
        .new_comparator(field_name, num_hits, pruning, reversed)
        .map(Into::into),
      Self::LongValues(source) => source
        .object
        .new_comparator(field_name, num_hits, pruning, reversed)
        .map(Into::into),
      Self::ValueSource(source) => source
        .object
        .new_comparator(field_name, num_hits, pruning, reversed)
        .map(Into::into),
      #[cfg(test)]
      Self::Elevation(source) => source
        .object
        .new_comparator(field_name, num_hits, pruning, reversed)
        .map(FieldComparatorEnum::Elevation),
    }
  }
}

impl Display for FieldComparatorSourceEnum {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::DoubleValues(source) => Display::fmt(&source.object, f),
      Self::LongValues(source) => Display::fmt(&source.object, f),
      Self::ValueSource(source) => Display::fmt(&source.object, f),
      #[cfg(test)]
      Self::Elevation(source) => Display::fmt(&source.object, f),
    }
  }
}
