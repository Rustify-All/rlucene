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
use crate::core::geo::geo_utils::GeoUtils;
use crate::core::geo::polygon::Polygon;
use crate::core::index::indexable_field::{
  IndexableField, IndexingTokenStream, ReusedIndexingTokenStream,
};
use crate::core::index::{BinaryValueEnum, BytesRef};
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::{Number, format_java_float};
use crate::core::util::numeric_utils::NumericUtils;
use crate::spatial3d::geo_3d_util::Geo3DUtil;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::standard_objects::GeoMembershipShapeEnum;
use crate::spatial3d::point_in_geo_3d_shape_query::PointInGeo3DShapeQuery;
use std::borrow::Cow;
use std::fmt::{Display, Formatter};
use std::sync::{Arc, LazyLock};

/// Indexes a latitude/longitude pair or an x/y/z position as a three-dimensional point.
///
/// Add multiple fields with the same name to index more than one point in a
/// document. Use [`Geo3DPoint::new_shape_query`] to match points inside a shape.
/// Coordinates supplied as latitude and longitude are in decimal degrees.
pub struct Geo3DPoint {
  parent_field: Field<&'static FieldType>,
  /// The planet model used to encode and decode this point.
  planet_model: Arc<PlanetModel>,
}

/// The frozen field type shared by all points. Each of the three dimensions uses four bytes.
pub static TYPE: LazyLock<FieldType> = LazyLock::new(|| {
  let mut field_type = FieldType::new();
  expect_invariant!(
    field_type.set_dimensions(3, BitUtil::INT_BYTES),
    "the built-in Geo3DPoint dimensions are valid"
  );
  field_type.freeze();
  field_type
});

impl Geo3DPoint {
  /// Indexes a WGS84 point in degrees. Latitude must be in [-90, 90] and
  /// longitude in [-180, 180].
  pub fn new<T: Into<Cow<'static, str>>>(name: T, lat: f64, lon: f64) -> Result<Self> {
    Self::new_with_planet_model(name, PlanetModel::wgs84(), lat, lon)
  }

  /// Indexes a WGS84 point specified by Cartesian coordinates.
  pub fn from_xyz<T: Into<Cow<'static, str>>>(name: T, x: f64, y: f64, z: f64) -> Result<Self> {
    Self::from_xyz_with_planet_model(name, PlanetModel::wgs84(), x, y, z)
  }

  /// Indexes Cartesian coordinates using the supplied planet model.
  pub fn from_xyz_with_planet_model<T: Into<Cow<'static, str>>>(
    name: T,
    planet_model: Arc<PlanetModel>,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<Self> {
    let parent_field = Field::new(name, FieldDataEnum::Dummy(()), &*TYPE);
    let mut field = Self {
      parent_field,
      planet_model,
    };
    field.fill_fields_data(x, y, z)?;
    Ok(field)
  }

  /// Indexes a latitude and longitude in degrees using the supplied planet model.
  /// Returns an error if either coordinate is outside its geographic range.
  pub fn new_with_planet_model<T: Into<Cow<'static, str>>>(
    name: T,
    planet_model: Arc<PlanetModel>,
    latitude: f64,
    longitude: f64,
  ) -> Result<Self> {
    let parent_field = Field::new(name, FieldDataEnum::Dummy(()), &*TYPE);
    GeoUtils::check_latitude(latitude)?;
    GeoUtils::check_longitude(longitude)?;
    let mut field = Self {
      parent_field,
      planet_model,
    };
    // Translate latitude and longitude to Cartesian coordinates.
    let point = GeoPoint::new(
      &field.planet_model,
      Geo3DUtil::from_degrees(latitude),
      Geo3DUtil::from_degrees(longitude),
    )?;
    field.fill_fields_data(point.x, point.y, point.z)?;
    Ok(field)
  }

  /// Matches points within a radius in meters of a latitude and longitude in degrees.
  ///
  /// Latitude must be in [-90, 90] and longitude in [-180, 180]. Supply a
  /// finite, non-negative radius. WGS84 distances may have up to 0.5% error.
  pub fn new_distance_query<T: Into<String>>(
    field: T,
    planet_model: Arc<PlanetModel>,
    latitude: f64,
    longitude: f64,
    radius_meters: f64,
  ) -> Result<PointInGeo3DShapeQuery> {
    let shape = Geo3DUtil::from_distance(planet_model, latitude, longitude, radius_meters)?;
    Self::new_shape_query(field, shape)
  }

  /// Matches points inside a box that may cross the date line.
  /// Both latitude limits must be in [-90, 90] and both longitude limits in [-180, 180].
  pub fn new_box_query<T: Into<String>>(
    field: T,
    planet_model: Arc<PlanetModel>,
    min_latitude: f64,
    max_latitude: f64,
    min_longitude: f64,
    max_longitude: f64,
  ) -> Result<PointInGeo3DShapeQuery> {
    let shape = Geo3DUtil::from_box(
      planet_model,
      min_latitude,
      max_latitude,
      min_longitude,
      max_longitude,
    )?;
    Self::new_shape_query(field, shape)
  }

  /// Matches points inside any of the given polygons. Supply at least one polygon.
  ///
  /// Use well-separated vertices and fewer than 100 edges per polygon. Outer rings
  /// run clockwise, holes run counterclockwise and the direction alternates at
  /// each nested level. See [`Self::new_large_polygon_query`] for larger polygons.
  pub fn new_polygon_query<T: Into<String>>(
    field: T,
    planet_model: Arc<PlanetModel>,
    polygons: &[Polygon],
  ) -> Result<PointInGeo3DShapeQuery> {
    let shape = Geo3DUtil::from_polygon(planet_model, polygons)?;
    Self::new_shape_query(field, shape)
  }

  /// Matches points inside one or more polygons with a large number of edges.
  ///
  /// This factory performs little or no legality checking. As with
  /// [`Self::new_polygon_query`], outer rings run clockwise and the direction
  /// alternates at each nested level.
  pub fn new_large_polygon_query<T: Into<String>>(
    field: T,
    planet_model: Arc<PlanetModel>,
    polygons: &[Polygon],
  ) -> Result<PointInGeo3DShapeQuery> {
    let shape = Geo3DUtil::from_large_polygon(planet_model, polygons)?;
    Self::new_shape_query(field, shape)
  }

  /// Matches points within the given path width in meters.
  /// The arrays must contain the same number of coordinates, with latitudes
  /// in [-90, 90] and longitudes in [-180, 180].
  pub fn new_path_query<T: Into<String>>(
    field: T,
    path_latitudes: &[f64],
    path_longitudes: &[f64],
    path_width_meters: f64,
    planet_model: Arc<PlanetModel>,
  ) -> Result<PointInGeo3DShapeQuery> {
    let shape = Geo3DUtil::from_path(
      planet_model,
      path_latitudes,
      path_longitudes,
      path_width_meters,
    )?;
    Self::new_shape_query(field, shape)
  }

  /// Packs the three sortable coordinates into a single indexed value.
  fn fill_fields_data(&mut self, x: f64, y: f64, z: f64) -> Result<()> {
    let mut bytes = vec![0u8; 12];
    Self::encode_dimension(x, &mut bytes, 0, &self.planet_model)?;
    Self::encode_dimension(y, &mut bytes, BitUtil::INT_BYTES, &self.planet_model)?;
    Self::encode_dimension(z, &mut bytes, 2 * BitUtil::INT_BYTES, &self.planet_model)?;
    self.parent_field.fields_data = FieldDataEnum::Binary(BytesRef::from_bytes(bytes));
    Ok(())
  }

  /// Encodes one Cartesian dimension as four sortable bytes.
  pub fn encode_dimension(
    value: f64,
    bytes: &mut [u8],
    offset: usize,
    planet_model: &PlanetModel,
  ) -> Result<()> {
    NumericUtils::int_to_sortable_bytes(planet_model.encode_value(value)?, bytes, offset);
    Ok(())
  }

  /// Decodes one Cartesian dimension from four sortable bytes.
  pub fn decode_dimension(value: &[u8], offset: usize, planet_model: &PlanetModel) -> f64 {
    planet_model.decode_value(NumericUtils::sortable_bytes_to_int(value, offset))
  }

  /// Matches all indexed points inside the supplied shape.
  pub fn new_shape_query<T: Into<String>, S: Into<GeoMembershipShapeEnum>>(
    field: T,
    shape: S,
  ) -> Result<PointInGeo3DShapeQuery> {
    PointInGeo3DShapeQuery::new(field, shape)
  }
}

impl Display for Geo3DPoint {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    let FieldDataEnum::Binary(bytes) = &self.parent_field.fields_data else {
      return Err(std::fmt::Error);
    };
    write!(
      f,
      "Geo3DPoint <{}: x={} y={} z={}>",
      self.parent_field.name,
      format_java_float(Self::decode_dimension(
        &bytes.bytes,
        bytes.offset,
        &self.planet_model
      )),
      format_java_float(Self::decode_dimension(
        &bytes.bytes,
        bytes.offset + BitUtil::INT_BYTES,
        &self.planet_model
      )),
      format_java_float(Self::decode_dimension(
        &bytes.bytes,
        bytes.offset + 2 * BitUtil::INT_BYTES,
        &self.planet_model
      ))
    )
  }
}

impl IndexableField for Geo3DPoint {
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

impl FieldBase for Geo3DPoint {}
