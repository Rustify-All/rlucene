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
use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::document::field::{Field, FieldBase, FieldDataEnum};
use crate::core::document::field_type::FieldType;
use crate::core::document::invertable_field::InvertableType;
use crate::core::geo::polygon::Polygon;
use crate::core::index::doc_values_type::DocValuesType;
use crate::core::index::field_info::FieldInfo;
use crate::core::index::indexable_field::{
  IndexableField, IndexingTokenStream, ReusedIndexingTokenStream,
};
use crate::core::index::indexable_field_type::IndexableFieldType;
use crate::core::index::{BinaryValueEnum, BytesRef};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::{Number, format_java_float};
use crate::spatial3d::geo_3d_point_outside_sort_field::Geo3DPointOutsideSortField;
use crate::spatial3d::geo_3d_point_sort_field::Geo3DPointSortField;
use crate::spatial3d::geo_3d_util::Geo3DUtil;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::planet_model::PlanetModel;
use std::borrow::Cow;
use std::fmt::{Display, Formatter};
use std::sync::{Arc, LazyLock};

/// Stores a per-document 3D location for distance sorting.
///
/// Add multiple fields with the same name to store more than one point in a document.
/// Add a separate [`Geo3DPoint`](crate::spatial3d::geo_3d_point::Geo3DPoint) for queries.
/// Packing the Cartesian coordinates into 21 bits each loses some precision.
///
/// **Sorting limitation.** In a segment with multiple values per document, a comparison
/// and a subsequent copy of the same hit both consume values from the DocValues iterator.
/// This can return a later document's distance or a read error at the end of the segment.
pub struct Geo3DDocValuesField {
  parent_field: Field<&'static FieldType>,
  /// The planet model used to encode and decode the coordinates.
  planet_model: Arc<PlanetModel>,
}

/// The frozen field type shared by all 3D doc values. Each `i64` stores x, y and z
/// in 21 bits each, spanning the planet model's full extent along that axis.
pub static TYPE: LazyLock<FieldType> = LazyLock::new(|| {
  let mut field_type = FieldType::new();
  expect_invariant!(
    field_type.set_doc_values_type(DocValuesType::SortedNumeric),
    "the built-in 3D doc-values field type is mutable and unfrozen"
  );
  field_type.freeze();
  field_type
});

impl Geo3DDocValuesField {
  /// Creates a field from a point. Returns an error if the point is outside the
  /// bounds of the planet model.
  pub fn new<T: Into<Cow<'static, str>>>(
    name: T,
    point: &GeoPoint,
    planet_model: Arc<PlanetModel>,
  ) -> Result<Self> {
    let mut field = Self::with_type(name, &TYPE, planet_model);
    field.set_location_value(point)?;
    Ok(field)
  }

  /// Creates a field from Cartesian coordinates. Returns an error if any
  /// coordinate is outside the bounds of the planet model.
  pub fn from_xyz<T: Into<Cow<'static, str>>>(
    name: T,
    x: f64,
    y: f64,
    z: f64,
    planet_model: Arc<PlanetModel>,
  ) -> Result<Self> {
    let mut field = Self::with_type(name, &TYPE, planet_model);
    field.set_location_value_xyz(x, y, z)?;
    Ok(field)
  }

  fn with_type<T: Into<Cow<'static, str>>>(
    name: T,
    field_type: &'static FieldType,
    planet_model: Arc<PlanetModel>,
  ) -> Self {
    Self {
      parent_field: Field::new(name, FieldDataEnum::Dummy(()), field_type),
      planet_model,
    }
  }

  /// Replaces the stored point. An out-of-bounds point leaves the old value intact.
  pub fn set_location_value(&mut self, point: &GeoPoint) -> Result<()> {
    self.parent_field.fields_data = self
      .planet_model
      .get_doc_value_encoder()
      .encode_point(point)?
      .into();
    Ok(())
  }

  /// Replaces all three coordinates. An out-of-bounds coordinate leaves the old value intact.
  pub fn set_location_value_xyz(&mut self, x: f64, y: f64, z: f64) -> Result<()> {
    self.parent_field.fields_data = self
      .planet_model
      .get_doc_value_encoder()
      .encode_point_xyz(x, y, z)?
      .into();
    Ok(())
  }

  /// Checks whether this field's DocValues type is compatible with a 3D location.
  pub(crate) fn check_compatible(field_info: &FieldInfo) -> Result<()> {
    // DocValues properties could be unset, e.g. when only a stored field with this name
    // appeared in the segment.
    if *field_info.get_doc_values_type() != DocValuesType::None
      && field_info.get_doc_values_type() != TYPE.doc_values_type()
    {
      return Err(LuceneError::illegal_argument(format!(
        "field=\"{}\" was indexed with docValuesType={} but this type has docValuesType={}, is the field really a Geo3DDocValuesField?",
        field_info.name,
        field_info.get_doc_values_type().name(),
        TYPE.doc_values_type().name()
      )));
    }
    Ok(())
  }
}

impl Display for Geo3DDocValuesField {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    let FieldDataEnum::Number(Number::I64(current_value)) = self.parent_field.fields_data else {
      return Err(std::fmt::Error);
    };
    let encoder = self.planet_model.get_doc_value_encoder();
    write!(
      f,
      "Geo3DDocValuesField <{}:{},{},{}>",
      self.parent_field.name,
      format_java_float(encoder.decode_x_value(current_value)),
      format_java_float(encoder.decode_y_value(current_value)),
      format_java_float(encoder.decode_z_value(current_value))
    )
  }
}

impl Geo3DDocValuesField {
  /// Sorts by increasing distance from a circle's center, up to `max_radius_meters`.
  /// The center's latitude must be in [-90, 90] and its longitude in [-180, 180].
  ///
  /// Each hit reports the closest point's distance in meters. Documents missing
  /// the field have distance `f64::INFINITY` and sort last by default.
  pub fn new_distance_sort<T: Into<String>>(
    field: T,
    latitude: f64,
    longitude: f64,
    max_radius_meters: f64,
    planet_model: Arc<PlanetModel>,
  ) -> Result<Geo3DPointSortField> {
    let shape = Geo3DUtil::from_distance(
      Arc::clone(&planet_model),
      latitude,
      longitude,
      max_radius_meters,
    )?;
    Geo3DPointSortField::new(field, planet_model, shape)
  }

  /// Sorts by increasing distance along a path of the given width in meters.
  /// Supply paired latitudes in [-90, 90] and longitudes in [-180, 180].
  ///
  /// Each hit reports the shortest distance along the path in meters. Documents
  /// missing the field have distance `f64::INFINITY` and sort last by default.
  pub fn new_path_sort<T: Into<String>>(
    field: T,
    path_latitudes: &[f64],
    path_longitudes: &[f64],
    path_width_meters: f64,
    planet_model: Arc<PlanetModel>,
  ) -> Result<Geo3DPointSortField> {
    let shape = Geo3DUtil::from_path(
      Arc::clone(&planet_model),
      path_latitudes,
      path_longitudes,
      path_width_meters,
    )?;
    Geo3DPointSortField::new(field, planet_model, shape)
  }

  // Outside distances

  /// Sorts by increasing outside distance from a circle. Points inside have distance zero.
  /// The center's latitude must be in [-90, 90] and its longitude in [-180, 180].
  ///
  /// Each hit reports the shortest distance to the circle in meters. Documents
  /// missing the field have distance `f64::INFINITY` and sort last by default.
  pub fn new_outside_distance_sort<T: Into<String>>(
    field: T,
    latitude: f64,
    longitude: f64,
    max_radius_meters: f64,
    planet_model: Arc<PlanetModel>,
  ) -> Result<Geo3DPointOutsideSortField> {
    let shape = Geo3DUtil::from_distance(
      Arc::clone(&planet_model),
      latitude,
      longitude,
      max_radius_meters,
    )?;
    Geo3DPointOutsideSortField::new(field, planet_model, shape)
  }

  /// Sorts by increasing outside distance from a box. Points inside have distance zero.
  /// Both latitude limits must be in [-90, 90] and both longitude limits in [-180, 180].
  ///
  /// Each hit reports the shortest distance to the box in meters. Documents
  /// missing the field have distance `f64::INFINITY` and sort last by default.
  pub fn new_outside_box_sort<T: Into<String>>(
    field: T,
    min_latitude: f64,
    max_latitude: f64,
    min_longitude: f64,
    max_longitude: f64,
    planet_model: Arc<PlanetModel>,
  ) -> Result<Geo3DPointOutsideSortField> {
    let shape = Geo3DUtil::from_box(
      Arc::clone(&planet_model),
      min_latitude,
      max_latitude,
      min_longitude,
      max_longitude,
    )?;
    Geo3DPointOutsideSortField::new(field, planet_model, shape)
  }

  /// Sorts by increasing outside distance from one or more polygons. Points
  /// inside have distance zero. Supply at least one polygon.
  ///
  /// Each hit reports the shortest distance to the polygons in meters. Documents
  /// missing the field have distance `f64::INFINITY` and sort last by default.
  pub fn new_outside_polygon_sort<T: Into<String>>(
    field: T,
    planet_model: Arc<PlanetModel>,
    polygons: &[Polygon],
  ) -> Result<Geo3DPointOutsideSortField> {
    let shape = Geo3DUtil::from_polygon(Arc::clone(&planet_model), polygons)?;
    Geo3DPointOutsideSortField::new(field, planet_model, shape)
  }

  /// Sorts by increasing outside distance from one or more large polygons.
  /// This factory performs little or no legality checking and is optimized for
  /// large numbers of edges. Supply at least one polygon.
  ///
  /// Points inside have distance zero. Each hit reports the shortest distance to
  /// the polygons in meters. Documents missing the field have distance `f64::INFINITY`
  /// and sort last by default.
  pub fn new_outside_large_polygon_sort<T: Into<String>>(
    field: T,
    planet_model: Arc<PlanetModel>,
    polygons: &[Polygon],
  ) -> Result<Geo3DPointOutsideSortField> {
    let shape = Geo3DUtil::from_large_polygon(Arc::clone(&planet_model), polygons)?;
    Geo3DPointOutsideSortField::new(field, planet_model, shape)
  }

  /// Sorts by increasing outside distance from a path of the given width in meters.
  /// Supply paired latitudes in [-90, 90] and longitudes in [-180, 180].
  ///
  /// Points inside the path have distance zero. Each hit reports the shortest
  /// distance to the path in meters. Documents missing the field have distance
  /// `f64::INFINITY` and sort last by default.
  pub fn new_outside_path_sort<T: Into<String>>(
    field: T,
    path_latitudes: &[f64],
    path_longitudes: &[f64],
    path_width_meters: f64,
    planet_model: Arc<PlanetModel>,
  ) -> Result<Geo3DPointOutsideSortField> {
    let shape = Geo3DUtil::from_path(
      Arc::clone(&planet_model),
      path_latitudes,
      path_longitudes,
      path_width_meters,
    )?;
    Geo3DPointOutsideSortField::new(field, planet_model, shape)
  }
}

impl IndexableField for Geo3DDocValuesField {
  fn name(&self) -> &str {
    self.parent_field.name()
  }

  type FieldType<'a>
    = &'a FieldType
  where
    Self: 'a;

  fn field_type(&self) -> Self::FieldType<'_> {
    self.parent_field.field_type()
  }

  fn token_stream<'a, A>(
    &'a mut self,
    analyzer: &'a A,
    reuse_token_stream: &'a mut Option<ReusedIndexingTokenStream>,
  ) -> Result<IndexingTokenStream<'a>>
  where
    A: Analyzer,
  {
    self.parent_field.token_stream(analyzer, reuse_token_stream)
  }

  fn binary_value(&self) -> Result<Option<BinaryValueEnum<'_>>> {
    self.parent_field.binary_value()
  }

  fn take_binary_value(&mut self) -> Result<Option<BytesRef<Vec<u8>>>> {
    self.parent_field.take_binary_value()
  }

  fn string_value(&self) -> Result<Option<Cow<'_, str>>> {
    self.parent_field.string_value()
  }

  fn take_string_value(&mut self) -> Result<Option<String>> {
    self.parent_field.take_string_value()
  }

  fn take_reader_value(&mut self) -> Result<Option<ReaderEnum>> {
    self.parent_field.take_reader_value()
  }

  fn numeric_value(&self) -> Result<Option<Number>> {
    self.parent_field.numeric_value()
  }

  type StoredValue<'a>
    = &'a FieldDataEnum
  where
    Self: 'a;

  fn stored_value(&self) -> Result<Option<Self::StoredValue<'_>>> {
    self.parent_field.stored_value()
  }

  fn invertable_type(&self) -> &InvertableType {
    self.parent_field.invertable_type()
  }
}

impl FieldBase for Geo3DDocValuesField {}
