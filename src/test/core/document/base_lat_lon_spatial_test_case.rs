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
use crate::core::document::lat_lon_shape::LatLonShape;
use crate::core::document::shape_field::QueryRelation;
use crate::core::geo::circle::Circle;
use crate::core::geo::geo_encoding_utils::GeoEncodingUtils;
use crate::core::geo::geo_utils::GeoUtils;
use crate::core::geo::lat_lon_geometry::{
  LatLonGeometryEnum, LatLonGeometryEnumComponent2D, LatLonGeometryType, create,
};
use crate::core::geo::line::Line;
use crate::core::geo::point::Point;
use crate::core::geo::polygon::Polygon;
use crate::core::geo::rectangle::Rectangle;
use crate::core::geo::tessellator::Tessellator;
use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test::core::document::base_spatial_test_case::{BaseSpatialTestCase, Encoder};
use crate::test_framework::core::geo::geo_test_util::GeoTestUtil;
use crate::test_framework::core::util::test_util::TestUtil;
use rand::{Rng, RngExt};

pub type LatLonComponent2D = LatLonGeometryType<LatLonGeometryEnumComponent2D>;

/// Base test case for testing geospatial indexing and search functionality.
pub trait BaseLatLonSpatialTestCase:
  BaseSpatialTestCase<
    Line = Line,
    Polygon = Polygon,
    Rectangle = Rectangle,
    Circle = Circle,
    Component2D = LatLonComponent2D,
    Encoder = LatLonEncoder,
  >
{
}

pub struct BaseLatLonSpatialTestCaseDefaults;

impl BaseLatLonSpatialTestCaseDefaults {
  pub fn next_shape<R: Rng + ?Sized>(
    shape_type: ShapeType,
    random: &mut R,
  ) -> Result<LatLonGeometryEnum> {
    shape_type.next_shape(random)
  }

  pub fn to_line_2d(lines: Vec<Line>) -> Result<LatLonComponent2D> {
    let geometries = lines
      .into_iter()
      .map(LatLonGeometryEnum::from)
      .collect::<Vec<_>>();
    create(&geometries)
  }

  pub fn to_polygon_2d(polygons: Vec<Polygon>) -> Result<LatLonComponent2D> {
    let geometries = polygons
      .into_iter()
      .map(LatLonGeometryEnum::from)
      .collect::<Vec<_>>();
    create(&geometries)
  }

  pub fn to_rectangle_2d(
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
  ) -> Result<LatLonComponent2D> {
    let rectangle = Rectangle::new(min_y, max_y, min_x, max_x)?;
    create(&[LatLonGeometryEnum::from(rectangle)])
  }

  pub fn to_point_2d_from_coordinates(points: Vec<[f64; 2]>) -> Result<LatLonComponent2D> {
    let mut point_array = Vec::with_capacity(points.len());
    for [lat, lon] in points {
      point_array.push(Point::new(lat, lon)?);
    }
    Self::to_point_2d(point_array)
  }

  pub fn to_point_2d(points: Vec<Point>) -> Result<LatLonComponent2D> {
    let geometries = points
      .into_iter()
      .map(LatLonGeometryEnum::from)
      .collect::<Vec<_>>();
    create(&geometries)
  }

  pub fn to_circle_2d(circle: Circle) -> Result<LatLonComponent2D> {
    create(&[LatLonGeometryEnum::from(circle)])
  }

  pub fn next_circle<R>(random: &mut R) -> Result<Circle>
  where
    R: Rng + ?Sized,
  {
    let radius_meters =
      random.random::<f64>() * GeoUtils::EARTH_MEAN_RADIUS_METERS * std::f64::consts::PI / 2.0
        + 1.0;
    Circle::new(
      GeoTestUtil::next_latitude(random),
      GeoTestUtil::next_longitude(random),
      radius_meters,
    )
  }

  pub fn random_query_box<R>(random: &mut R) -> Result<Rectangle>
  where
    R: Rng + ?Sized,
  {
    GeoTestUtil::next_box(random)
  }

  pub fn next_points_as_coordinates<R: Rng + ?Sized>(random: &mut R) -> Vec<[f64; 2]> {
    let num_points = TestUtil::next_usize(random, 1, 20);
    let mut points = Vec::with_capacity(num_points);
    for _ in 0..num_points {
      points.push([
        GeoTestUtil::next_latitude(random),
        GeoTestUtil::next_longitude(random),
      ]);
    }
    points
  }

  // Point and doc-values tests use Point as their associated query point type.
  pub fn next_points<R: Rng + ?Sized>(random: &mut R) -> Result<Vec<Point>> {
    Self::next_points_as_coordinates(random)
      .into_iter()
      .map(|[lat, lon]| Point::new(lat, lon))
      .collect()
  }

  pub fn rect_min_x(rect: &Rectangle) -> f64 {
    rect.min_lon
  }

  pub fn rect_max_x(rect: &Rectangle) -> f64 {
    rect.max_lon
  }

  pub fn rect_min_y(rect: &Rectangle) -> f64 {
    rect.min_lat
  }

  /// Builds a latitude/longitude shape query from a vector of polygons.
  pub fn new_polygon_query(
    field: &str,
    query_relation: QueryRelation,
    polygons: Vec<Polygon>,
  ) -> Result<Query> {
    LatLonShape::new_polygon_query(field, query_relation, polygons)
  }

  pub fn rect_max_y(rect: &Rectangle) -> f64 {
    rect.max_lat
  }

  pub fn rect_crosses_dateline(rect: &Rectangle) -> bool {
    rect.crosses_dateline()
  }

  pub fn next_line<R>(random: &mut R) -> Result<Line>
  where
    R: Rng + ?Sized,
  {
    GeoTestUtil::next_line(random)
  }

  pub fn next_polygon<R>(random: &mut R) -> Result<Polygon>
  where
    R: Rng + ?Sized,
  {
    GeoTestUtil::next_polygon(random)
  }
}

#[derive(Clone, Copy)]
pub struct LatLonEncoder;

impl Encoder for LatLonEncoder {
  fn decode_x(&self, encoded: i32) -> f64 {
    GeoEncodingUtils::decode_longitude(encoded)
  }

  fn decode_y(&self, encoded: i32) -> f64 {
    GeoEncodingUtils::decode_latitude(encoded)
  }

  fn quantize_x(&self, raw: f64) -> f64 {
    GeoEncodingUtils::decode_longitude(
      GeoEncodingUtils::encode_longitude(raw).expect("longitude must be valid"),
    )
  }

  fn quantize_x_ceil(&self, raw: f64) -> f64 {
    GeoEncodingUtils::decode_longitude(
      GeoEncodingUtils::encode_longitude_ceil(raw).expect("longitude must be valid"),
    )
  }

  fn quantize_y(&self, raw: f64) -> f64 {
    GeoEncodingUtils::decode_latitude(
      GeoEncodingUtils::encode_latitude(raw).expect("latitude must be valid"),
    )
  }

  fn quantize_y_ceil(&self, raw: f64) -> f64 {
    GeoEncodingUtils::decode_latitude(
      GeoEncodingUtils::encode_latitude_ceil(raw).expect("latitude must be valid"),
    )
  }
}

/// Selects the kind of geometry to generate. `Mixed` draws one of the three
/// concrete kinds independently for each call.
#[derive(Clone, Copy)]
pub enum ShapeType {
  Point,
  Line,
  Polygon,
  #[allow(dead_code)]
  Mixed,
}

impl ShapeType {
  const SUB_LIST: [Self; 3] = [Self::Point, Self::Line, Self::Polygon];

  pub fn next_shape<R: Rng + ?Sized>(self, random: &mut R) -> Result<LatLonGeometryEnum> {
    match self {
      Self::Point => Ok(GeoTestUtil::next_point(random)?.into()),
      Self::Line => Ok(GeoTestUtil::next_line(random)?.into()),
      Self::Polygon => loop {
        let p = GeoTestUtil::next_polygon(random)?;
        match Tessellator::tessellate(&p, random.random()) {
          Ok(_) => return Ok(p.into()),
          Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => {
            // Retry with a fresh polygon only when tessellation rejects this input.
            // Propagate other errors to the test.
          },
          Err(error) => return Err(error),
        }
      },
      Self::Mixed => {
        Self::SUB_LIST[random.random_range(0..Self::SUB_LIST.len())].next_shape(random)
      },
    }
  }
}
