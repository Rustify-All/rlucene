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
use crate::core::document::lat_lon_shape_doc_values::LatLonShapeDocValues;
use crate::core::document::shape_doc_values::{vint_size, vlong_size};
use crate::core::document::shape_field::{DecodedTriangle, DecodedTriangleType, decode_triangle};
use crate::core::document::xy_shape::XYShape;
use crate::core::geo::geo_encoding_utils::GeoEncodingUtils;
use crate::core::geo::geometry::Geometry;
use crate::core::geo::lat_lon_geometry;
use crate::core::geo::point::Point;
use crate::core::geo::polygon::Polygon;
use crate::core::geo::rectangle::Rectangle;
use crate::core::geo::simple_wkt_shape_parser::{SimpleWKTShapeParser, WKTShape};
use crate::core::geo::xy_encoding_utils::XYEncodingUtils;
use crate::core::geo::xy_geometry::XYGeometryEnum;
use crate::core::geo::xy_point::XYPoint;
use crate::core::geo::xy_polygon::XYPolygon;
use crate::core::geo::xy_rectangle::XYRectangle;
use crate::core::index::indexable_field::IndexableField;
use crate::core::index::point_values::Relation;
use crate::core::store::byte_buffers_data_output::ByteBuffersDataOutput;
use crate::core::store::data_output::DataOutput;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::test::core::document::base_xy_shape_test_case::ShapeType;
use crate::test_framework::core::geo::geo_test_util::GeoTestUtil;
use crate::test_framework::core::util::lucene_test_case::random;
use rand::RngExt;

/// Tests shape doc values relations, bounding boxes, centroids and variable-length encodings.
#[allow(dead_code)] // for quick search
struct TestShapeDocValues;

const TOLERANCE: f64 = 1E-7;
const FIELD_NAME: &str = "field";

#[test]
fn test_simple_doc_value() -> Result<()> {
  let mut dv = LatLonShapeDocValues::from_tessellation(get_tessellation_from_polygon(
    &get_test_polygon_with_hole()?,
  )?)?;
  // Probe near the second hole. The encoded shape must be outside this small rectangle.
  assert_eq!(
    dv.relate(&lat_lon_geometry::create(&[Rectangle::new(
      -0.25, -0.24, -3.8, -3.7
    )?])?)?,
    Relation::CellOutsideQuery
  );
  // For the larger rectangle, rule out CellCrossesQuery without requiring a specific alternative.
  assert_ne!(
    dv.relate(&lat_lon_geometry::create(&[Rectangle::new(
      -1.2, 1.2, -1.5, 1.7
    )?])?)?,
    Relation::CellCrossesQuery
  );
  Ok(())
}

#[test]
fn test_lat_lon_polygon_bbox() -> Result<()> {
  let p = GeoTestUtil::next_polygon(&mut random())?;
  if area(&p) != 0.0 {
    let expected = compute_bounding_box(&p)?;
    let dv = LatLonShape::create_doc_value_field_from_polygon(FIELD_NAME, &p)?;
    assert!((expected.min_lat - dv.get_bounding_box().min_lat).abs() <= TOLERANCE);
    assert!((expected.max_lat - dv.get_bounding_box().max_lat).abs() <= TOLERANCE);
    assert!((expected.min_lon - dv.get_bounding_box().min_lon).abs() <= TOLERANCE);
    assert!((expected.max_lon - dv.get_bounding_box().max_lon).abs() <= TOLERANCE);
  }
  Ok(())
}

#[test]
fn test_xy_polygon_bbox() -> Result<()> {
  let XYGeometryEnum::Polygon(p) = ShapeType::Polygon.next_shape(&mut random())? else {
    unreachable!("ShapeType::Polygon must produce an XYPolygon");
  };
  let expected = compute_bounding_box(&p)?;
  let dv = XYShape::create_doc_value_field_from_polygon(FIELD_NAME, &p)?;
  assert!((f64::from(expected.min_x) - f64::from(dv.get_bounding_box().min_x)).abs() <= TOLERANCE);
  assert!((f64::from(expected.max_x) - f64::from(dv.get_bounding_box().max_x)).abs() <= TOLERANCE);
  assert!((f64::from(expected.min_y) - f64::from(dv.get_bounding_box().min_y)).abs() <= TOLERANCE);
  assert!((f64::from(expected.max_y) - f64::from(dv.get_bounding_box().max_y)).abs() <= TOLERANCE);
  Ok(())
}

#[test]
fn test_lat_lon_polygon_centroid() -> Result<()> {
  let p = GeoTestUtil::next_polygon(&mut random())?;
  let expected = compute_centroid(&p)?;
  let tess = get_tessellation_from_polygon(&p)?;
  let dv_field = LatLonShape::create_doc_value_field_from_polygon(FIELD_NAME, &p)?;
  assert_eq!(tess.len() as i32, dv_field.number_of_terms());
  assert!((expected.get_lat() - dv_field.get_centroid().get_lat()).abs() <= TOLERANCE);
  assert!((expected.get_lon() - dv_field.get_centroid().get_lon()).abs() <= TOLERANCE);
  assert_eq!(
    DecodedTriangleType::Triangle,
    dv_field.get_highest_dimension_type()
  );
  Ok(())
}

#[test]
fn test_xy_polygon_centroid() -> Result<()> {
  let XYGeometryEnum::Polygon(p) = ShapeType::Polygon.next_shape(&mut random())? else {
    unreachable!("ShapeType::Polygon must produce an XYPolygon");
  };
  let expected = compute_centroid(&p)?;
  let dv_field = XYShape::create_doc_value_field_from_tessellation(
    FIELD_NAME,
    get_tessellation_from_xy_polygon(&p)?,
  )?;
  assert!(
    (f64::from(expected.get_x()) - f64::from(dv_field.get_centroid().get_x())).abs() <= TOLERANCE
  );
  assert!(
    (f64::from(expected.get_y()) - f64::from(dv_field.get_centroid().get_y())).abs() <= TOLERANCE
  );
  assert_eq!(
    DecodedTriangleType::Triangle,
    dv_field.get_highest_dimension_type()
  );
  Ok(())
}

fn compute_centroid<G: PolygonGeometry>(p: &G) -> Result<G::Point> {
  let tess = G::get_tessellation(p)?;
  let mut total_signed_area = 0.0;
  let mut num_x_ply = 0.0;
  let mut num_y_ply = 0.0;
  for t in tess {
    let ax = G::decode_x(t.a_x);
    let ay = G::decode_y(t.a_y);
    let bx = G::decode_x(t.b_x);
    let by = G::decode_y(t.b_y);
    let cx = G::decode_x(t.c_x);
    let cy = G::decode_y(t.c_y);

    let signed_area = (0.5 * ((bx - ax) * (cy - ay) - (cx - ax) * (by - ay))).abs();
    // Weight each triangle's centroid by its absolute area and accumulate the total area for
    // normalization.
    num_x_ply += ((ax + bx + cx) / 3.0) * signed_area;
    num_y_ply += ((ay + by + cy) / 3.0) * signed_area;
    total_signed_area += signed_area;
  }
  total_signed_area = if total_signed_area == 0.0 {
    1.0
  } else {
    total_signed_area
  };
  G::create_point(num_x_ply / total_signed_area, num_y_ply / total_signed_area)
}

/// Compute the bounds from the decoded tessellation. Quantization and
/// the removal of vertices during tessellation can change the extrema.
fn compute_bounding_box<G: PolygonGeometry>(p: &G) -> Result<G::Rectangle> {
  let tess = G::get_tessellation(p)?;
  let mut min_x = f64::MAX;
  let mut min_y = f64::MAX;
  let mut max_x = -f64::MAX;
  let mut max_y = -f64::MAX;
  for t in tess {
    let ax = G::decode_x(t.a_x);
    let ay = G::decode_y(t.a_y);
    let bx = G::decode_x(t.b_x);
    let by = G::decode_y(t.b_y);
    let cx = G::decode_x(t.c_x);
    let cy = G::decode_y(t.c_y);
    min_x = CoreHelper::min_f64(min_x, CoreHelper::min_f64(ax, CoreHelper::min_f64(bx, cx)));
    max_x = CoreHelper::max_f64(max_x, CoreHelper::max_f64(ax, CoreHelper::max_f64(bx, cx)));
    min_y = CoreHelper::min_f64(min_y, CoreHelper::min_f64(ay, CoreHelper::min_f64(by, cy)));
    max_y = CoreHelper::max_f64(max_y, CoreHelper::max_f64(ay, CoreHelper::max_f64(by, cy)));
  }
  G::create_rectangle([min_x, min_y], [max_x, max_y])
}

#[test]
fn test_explicit_lat_lon_polygon_centroid() -> Result<()> {
  let mp = "POLYGON((-80 -10, -40 -10, -40 10, -80 10, -80 -10))";
  let Some(WKTShape::Polygon(p)) = SimpleWKTShapeParser::parse(mp)? else {
    unreachable!("expected a polygon");
  };
  let tess = get_tessellation_from_polygon(&p)?;
  let dv_field = LatLonShape::create_doc_value_field_from_tessellation(FIELD_NAME, tess)?;
  assert!((0.0 - dv_field.get_centroid().get_lat()).abs() <= 1E-7);
  assert!((-60.0 - dv_field.get_centroid().get_lon()).abs() <= 1E-7);
  assert_eq!(
    DecodedTriangleType::Triangle,
    dv_field.get_highest_dimension_type()
  );
  Ok(())
}

/// Ensures the variable integer and long sizes agree with the bytes written by ByteBuffersDataOutput.
#[test]
fn test_variable_value_sizes() -> Result<()> {
  // Append both encodings to a single buffer and measure each write separately.
  let mut out = ByteBuffersDataOutput::new();
  let mut random = random();

  let mut i = 0;
  while i < random.random_range(100..500) {
    // Measure the VInt from the previous end of the buffer.
    let test_int = random.random_range(0..i32::MAX);
    let p_b = out.size();
    out.write_vint(test_int)?;
    let p_a = out.size();
    assert_eq!(vint_size(test_int), (p_a - p_b) as i32);

    // The end of the VInt is the start of the VLong.
    let test_long = random.random_range(0..i64::MAX);
    out.write_vlong(test_long)?;
    assert_eq!(i64::from(vlong_size(test_long)), (out.size() - p_a) as i64);
    i += 1;
  }
  Ok(())
}

fn get_test_polygon_with_hole() -> Result<Polygon> {
  let poly = GeoTestUtil::create_regular_polygon(0.0, 0.0, 100_000.0, 7)?;
  let inner = Polygon::new(
    [-1.0, -1.0, 0.5, 1.0, 1.0, 0.5, -1.0],
    [1.0, -1.0, -0.5, -1.0, 1.0, 0.5, 1.0],
    [],
  )?;
  let inner2 = Polygon::new(
    [-1.0, -1.0, 0.5, 1.0, 1.0, 0.5, -1.0],
    [-2.0, -4.0, -3.5, -4.0, -2.0, -2.5, -2.0],
    [],
  )?;
  Polygon::new(poly.get_poly_lats(), poly.get_poly_lons(), [inner, inner2])
}

// Each polygon type supplies its point and rectangle types, coordinate decoding and tessellation.
trait PolygonGeometry: Geometry {
  type Point: Geometry;
  type Rectangle: Geometry;

  fn decode_x(x: i32) -> f64;
  fn decode_y(y: i32) -> f64;
  fn create_point(x: f64, y: f64) -> Result<Self::Point>;
  fn create_rectangle(min: [f64; 2], max: [f64; 2]) -> Result<Self::Rectangle>;
  fn get_tessellation(p: &Self) -> Result<Vec<DecodedTriangle>>;
}

impl PolygonGeometry for Polygon {
  type Point = Point;
  type Rectangle = Rectangle;

  fn decode_x(x: i32) -> f64 {
    GeoEncodingUtils::decode_longitude(x)
  }

  fn decode_y(y: i32) -> f64 {
    GeoEncodingUtils::decode_latitude(y)
  }

  fn create_point(x: f64, y: f64) -> Result<Self::Point> {
    Point::new(y, x)
  }

  fn create_rectangle(min: [f64; 2], max: [f64; 2]) -> Result<Self::Rectangle> {
    Rectangle::new(min[1], max[1], min[0], max[0])
  }

  fn get_tessellation(p: &Self) -> Result<Vec<DecodedTriangle>> {
    get_tessellation_from_polygon(p)
  }
}

impl PolygonGeometry for XYPolygon {
  type Point = XYPoint;
  type Rectangle = XYRectangle;

  fn decode_x(x: i32) -> f64 {
    f64::from(XYEncodingUtils::decode(x))
  }

  fn decode_y(y: i32) -> f64 {
    f64::from(XYEncodingUtils::decode(y))
  }

  fn create_point(x: f64, y: f64) -> Result<Self::Point> {
    XYPoint::new(x as f32, y as f32)
  }

  fn create_rectangle(min: [f64; 2], max: [f64; 2]) -> Result<Self::Rectangle> {
    XYRectangle::new(min[0] as f32, max[0] as f32, min[1] as f32, max[1] as f32)
  }

  fn get_tessellation(p: &Self) -> Result<Vec<DecodedTriangle>> {
    get_tessellation_from_xy_polygon(p)
  }
}

fn get_tessellation_from_polygon(p: &Polygon) -> Result<Vec<DecodedTriangle>> {
  let fields = LatLonShape::create_indexable_fields_from_polygon(FIELD_NAME, p)?;
  let mut tess = Vec::with_capacity(fields.len());
  for f in fields {
    let mut d = DecodedTriangle::new();
    decode_triangle(
      f.binary_value()?
        .expect("triangle binary value")
        .as_bytes_ref()
        .bytes,
      &mut d,
    )?;
    tess.push(d);
  }
  Ok(tess)
}

fn get_tessellation_from_xy_polygon(p: &XYPolygon) -> Result<Vec<DecodedTriangle>> {
  let fields = XYShape::create_indexable_fields_from_polygon_with_check_self_intersections(
    FIELD_NAME, p, true,
  )?;
  let mut tess = Vec::with_capacity(fields.len());
  for f in fields {
    let mut d = DecodedTriangle::new();
    decode_triangle(
      f.binary_value()?
        .expect("triangle binary value")
        .as_bytes_ref()
        .bytes,
      &mut d,
    )?;
    tess.push(d);
  }
  Ok(tess)
}

/// Returns the area of the latitude/longitude bounding box in square degrees.
fn area(p: &Polygon) -> f64 {
  (p.max_lon - p.min_lon) * (p.max_lat - p.min_lat)
}
