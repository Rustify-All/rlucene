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
use crate::core::search::pruning::Pruning;
use crate::core::search::sort_field::{
  IndexSorterEnumSorter, MissingValueEnum, SortField, SortFieldType, SortFiledBase,
};
use crate::core::store::DataOutput;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::format_java_float;
use crate::spatial3d::geo_3d_point_distance_comparator::Geo3DPointDistanceComparator;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::standard_objects::GeoDistanceSortShape;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Sorts by distance from an origin location.
#[derive(Clone)]
pub struct Geo3DPointSortField {
  // The sort and its comparators share one immutable shape across leaves.
  distance_shape: GeoDistanceSortShape,
  planet_model: Arc<PlanetModel>,
  pub(crate) base: SortField,
}

impl Geo3DPointSortField {
  /// Creates an ascending sort with missing values placed last.
  pub(crate) fn new<T, S>(
    field: T,
    planet_model: Arc<PlanetModel>,
    distance_shape: S,
  ) -> Result<Self>
  where
    T: Into<String>,
    S: Into<GeoDistanceSortShape>,
  {
    let base = SortField::new(Some(field), SortFieldType::Custom)?;
    let mut sort = Self {
      base,
      distance_shape: distance_shape.into(),
      planet_model,
    };
    sort.set_missing_value(f64::INFINITY)?;
    Ok(sort)
  }

  /// Missing values sort last, at positive infinity.
  pub fn get_missing_value(&self) -> f64 {
    expect_invariant!(
      self
        .base
        .get_missing_value()
        .and_then(|value| value.as_f64().ok()),
      "the constructor and setter only store a double missing value for 3D distances"
    )
  }
}

impl SortFiledBase for Geo3DPointSortField {
  type FieldComparator = Geo3DPointDistanceComparator;

  fn get_comparator(&self, num_hits: usize, _pruning: Pruning) -> Result<Self::FieldComparator> {
    let field = self
      .base
      .get_field()
      .ok_or_else(|| LuceneError::illegal_state("field not available"))?;
    Ok(Geo3DPointDistanceComparator::new(
      field.to_owned(),
      Arc::clone(&self.planet_model),
      self.distance_shape.clone(),
      num_hits,
    ))
  }

  fn set_missing_value<T>(&mut self, missing_value: T) -> Result<()>
  where
    T: Into<MissingValueEnum>,
  {
    set_distance_missing_value(&mut self.base, missing_value.into())
  }

  fn needs_scores(&self) -> bool {
    self.base.needs_scores()
  }

  type IndexSort = IndexSorterEnumSorter;

  fn get_index_sorter(&self) -> Result<Option<Self::IndexSort>> {
    self.base.get_index_sorter()
  }

  fn serialize<DO>(&self, out: &mut DO) -> Result<()>
  where
    DO: DataOutput,
  {
    self.base.serialize(out)
  }
}

impl Hash for Geo3DPointSortField {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.distance_shape.hash(state);
  }
}

impl PartialEq for Geo3DPointSortField {
  fn eq(&self, other: &Self) -> bool {
    std::ptr::eq(self, other)
      || (self.base == other.base && self.distance_shape == other.distance_shape)
  }
}

impl Eq for Geo3DPointSortField {}

impl Display for Geo3DPointSortField {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    let field = self.base.get_field().ok_or(std::fmt::Error)?;
    write!(
      f,
      "<distanceShape:\"{}\" shape={}",
      field, self.distance_shape
    )?;
    if self.get_missing_value() != f64::INFINITY {
      write!(
        f,
        " missingValue={}",
        format_java_float(self.get_missing_value())
      )?;
    }
    write!(f, ">")
  }
}

/// Both Geo3D sorts place missing documents last. Validate before changing the base field.
pub(super) fn set_distance_missing_value(
  base: &mut SortField,
  missing_value: MissingValueEnum,
) -> Result<()> {
  if missing_value != MissingValueEnum::Double(f64::INFINITY) {
    let value = match missing_value {
      MissingValueEnum::Int(value) => value.to_string(),
      MissingValueEnum::Long(value) => value.to_string(),
      MissingValueEnum::Float(value) => format_java_float(value),
      MissingValueEnum::Double(value) => format_java_float(value),
      _ => missing_value.to_string(),
    };
    return Err(LuceneError::illegal_argument(format!(
      "Missing value can only be Double.POSITIVE_INFINITY (missing values last), but got {value}"
    )));
  }
  base.missing_value = Some(missing_value);
  Ok(())
}
