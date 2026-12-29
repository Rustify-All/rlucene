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
use crate::core::geo::polygon::Polygon;
use crate::core::geo::simple_wkt_shape_parser::{ShapeType, SimpleWKTShapeParser, WKTShape};
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::f64_equals;
use std::fmt::Write as _;

/// Simple WKT parsing tests.
#[allow(dead_code)] // for quick search
struct TestSimpleWKTShapeParsing;

/// Test simple Point.
#[test]
fn test_point() -> Result<()> {
  let mut b = String::new();
  write!(b, "{}(101.0 10.0)", ShapeType::Point)?;
  let shape = SimpleWKTShapeParser::parse(&b)?;

  let Some(WKTShape::Point(point)) = shape else {
    panic!("expected a Point");
  };
  assert!(f64_equals(101.0, point[0], 0.0)); // lon
  assert!(f64_equals(10.0, point[1], 1.0)); // lat
  Ok(())
}

/// Test POINT EMPTY returns `None`.
#[test]
fn test_empty_point() -> Result<()> {
  let mut b = String::new();
  write!(
    b,
    "{}{}{}",
    ShapeType::Point,
    SimpleWKTShapeParser::SPACE,
    SimpleWKTShapeParser::EMPTY
  )?;
  let shape = SimpleWKTShapeParser::parse(&b)?;
  assert!(shape.is_none());
  Ok(())
}

/// Test simple MULTIPOINT.
#[test]
fn test_multi_point() -> Result<()> {
  let mut b = String::new();
  write!(
    b,
    "{}(101.0 10.0, 180.0 90.0, -180.0 -90.0)",
    ShapeType::MultiPoint
  )?;
  let shape = SimpleWKTShapeParser::parse(&b)?;

  let Some(WKTShape::MultiPoint(pts)) = shape else {
    panic!("expected a MultiPoint");
  };
  assert!(f64_equals(3.0, pts.len() as f64, 0.0));
  assert!(f64_equals(101.0, pts[0][0], 0.0));
  assert!(f64_equals(10.0, pts[0][1], 0.0));
  assert!(f64_equals(180.0, pts[1][0], 0.0));
  assert!(f64_equals(90.0, pts[1][1], 0.0));
  assert!(f64_equals(-180.0, pts[2][0], 0.0));
  assert!(f64_equals(-90.0, pts[2][1], 0.0));
  Ok(())
}

/// Test MULTIPOINT EMPTY returns `None`.
#[test]
fn test_empty_multi_point() -> Result<()> {
  let mut b = String::new();
  write!(
    b,
    "{}{}{}",
    ShapeType::MultiPoint,
    SimpleWKTShapeParser::SPACE,
    SimpleWKTShapeParser::EMPTY
  )?;
  let shape = SimpleWKTShapeParser::parse(&b)?;
  assert!(shape.is_none());
  Ok(())
}

/// Test simple LINESTRING.
#[test]
fn test_line() -> Result<()> {
  let mut b = String::new();
  write!(
    b,
    "{}(101.0 10.0, 180.0 90.0, -180.0 -90.0)",
    ShapeType::LineString
  )?;
  let shape = SimpleWKTShapeParser::parse(&b)?;

  let Some(WKTShape::LineString(line)) = shape else {
    panic!("expected a Line");
  };
  assert!(f64_equals(3.0, line.num_points() as f64, 0.0));
  assert!(f64_equals(101.0, line.get_lon(0), 0.0));
  assert!(f64_equals(10.0, line.get_lat(0), 0.0));
  assert!(f64_equals(180.0, line.get_lon(1), 0.0));
  assert!(f64_equals(90.0, line.get_lat(1), 0.0));
  assert!(f64_equals(-180.0, line.get_lon(2), 0.0));
  assert!(f64_equals(-90.0, line.get_lat(2), 0.0));
  Ok(())
}

/// Test empty LINESTRING.
#[test]
fn test_empty_line() -> Result<()> {
  let mut b = String::new();
  write!(
    b,
    "{}{}{}",
    ShapeType::LineString,
    SimpleWKTShapeParser::SPACE,
    SimpleWKTShapeParser::EMPTY
  )?;
  let shape = SimpleWKTShapeParser::parse(&b)?;
  assert!(shape.is_none());
  Ok(())
}

/// Test simple MULTILINESTRING.
#[test]
fn test_multi_line() -> Result<()> {
  let mut b = String::new();
  write!(
    b,
    "{}((100.0 0.0, 101.0 0.0, 101.0 1.0, 100.0 1.0, 100.0 0.0),",
    ShapeType::MultiLineString
  )?;
  b.push_str("(10.0 2.0, 11.0 2.0, 11.0 3.0, 10.0 3.0, 10.0 2.0))");
  let shape = SimpleWKTShapeParser::parse(&b)?;

  let Some(WKTShape::MultiLineString(lines)) = shape else {
    panic!("expected an array of lines");
  };
  assert!(f64_equals(2.0, lines.len() as f64, 0.0));
  Ok(())
}

/// Test empty MULTILINESTRING.
#[test]
fn test_empty_multi_line() -> Result<()> {
  let mut b = String::new();
  write!(
    b,
    "{}{}{}",
    ShapeType::MultiLineString,
    SimpleWKTShapeParser::SPACE,
    SimpleWKTShapeParser::EMPTY
  )?;
  let shape = SimpleWKTShapeParser::parse(&b)?;
  assert!(shape.is_none());
  Ok(())
}

/// Test simple polygon POLYGON((100.0 0.0, 101.0 0.0, 101.0 1.0, 100.0 1.0, 100.0 0.0)).
#[test]
fn test_polygon() -> Result<()> {
  let mut b = String::new();
  writeln!(
    b,
    "{}((100.0 0.0, 101.0 0.0, 101.0 1.0, 100.0 1.0, 100.0 0.0))",
    ShapeType::Polygon
  )?;
  let shape = SimpleWKTShapeParser::parse(&b)?;

  let Some(WKTShape::Polygon(polygon)) = shape else {
    panic!("expected a Polygon");
  };
  assert_eq!(
    Polygon::new(
      vec![0.0, 0.0, 1.0, 1.0, 0.0],
      vec![100.0, 101.0, 101.0, 100.0, 100.0],
      vec![],
    )?,
    polygon
  );
  Ok(())
}

/// Test polygon with hole.
#[test]
fn test_polygon_with_hole() -> Result<()> {
  let mut b = String::new();
  write!(
    b,
    "{}((100.0 0.0, 101.0 0.0, 101.0 1.0, 100.0 1.0, 100.0 0.0), ",
    ShapeType::Polygon
  )?;
  b.push_str("(100.5 0.5, 100.5 0.75, 100.75 0.75, 100.75 0.5, 100.5 0.5))");
  let shape = SimpleWKTShapeParser::parse(&b)?;

  let Some(WKTShape::Polygon(polygon)) = shape else {
    panic!("expected a Polygon");
  };
  let hole = Polygon::new(
    vec![0.5, 0.75, 0.75, 0.5, 0.5],
    vec![100.5, 100.5, 100.75, 100.75, 100.5],
    vec![],
  )?;
  let expected = Polygon::new(
    vec![0.0, 0.0, 1.0, 1.0, 0.0],
    vec![100.0, 101.0, 101.0, 100.0, 100.0],
    vec![hole],
  )?;

  assert_eq!(expected, polygon);
  Ok(())
}

/// Test MultiPolygon returns a vector of polygons.
#[test]
fn test_multi_polygon() -> Result<()> {
  let mut b = String::new();
  write!(
    b,
    "{}(((100.0 0.0, 101.0 0.0, 101.0 1.0, 100.0 1.0, 100.0 0.0)),",
    ShapeType::MultiPolygon
  )?;
  b.push_str("((10.0 2.0, 11.0 2.0, 11.0 3.0, 10.0 3.0, 10.0 2.0)))");
  let shape = SimpleWKTShapeParser::parse(&b)?;

  let Some(WKTShape::MultiPolygon(polygons)) = shape else {
    panic!("expected an array of polygons");
  };
  assert_eq!(2, polygons.len());
  assert_eq!(
    Some(Polygon::new(
      vec![0.0, 0.0, 1.0, 1.0, 0.0],
      vec![100.0, 101.0, 101.0, 100.0, 100.0],
      vec![],
    )?),
    polygons[0]
  );
  assert_eq!(
    Some(Polygon::new(
      vec![2.0, 2.0, 3.0, 3.0, 2.0],
      vec![10.0, 11.0, 11.0, 10.0, 10.0],
      vec![],
    )?),
    polygons[1]
  );
  Ok(())
}

/// Polygon must be closed.
#[test]
fn test_polygon_not_closed() {
  let mut b = String::new();
  writeln!(
    b,
    "{}((100.0 0.0, 101.0 0.0, 101.0 1.0, 100.0 1.0))",
    ShapeType::Polygon
  )
  .unwrap();

  let error = SimpleWKTShapeParser::parse(&b).unwrap_err();
  let LuceneErrorKind::IllegalArgument(expected) = error.kind() else {
    panic!("expected an illegal-argument error, got {error:?}");
  };
  assert!(
    expected
      .message
      .contains("first and last points of the polygon must be the same (it must close itself)"),
    "{}",
    expected.message
  );
}

/// Test simple `ENVELOPE(min_lon, max_lon, max_lat, min_lat)`.
#[test]
fn test_envelope() -> Result<()> {
  let mut b = String::new();
  write!(b, "{}(-180.0, 180.0, 90.0, -90.0)", ShapeType::Envelope)?;
  let shape = SimpleWKTShapeParser::parse(&b)?;

  let Some(WKTShape::Envelope(bbox)) = shape else {
    panic!("expected a Rectangle");
  };
  assert!(f64_equals(-180.0, bbox.min_lon, 0.0));
  assert!(f64_equals(180.0, bbox.max_lon, 0.0));
  assert!(f64_equals(-90.0, bbox.min_lat, 0.0));
  assert!(f64_equals(90.0, bbox.max_lat, 0.0));
  Ok(())
}

/// Test simple geometry collection.
#[test]
fn test_geometry_collection() -> Result<()> {
  let mut b = String::new();
  write!(b, "{}(", ShapeType::GeometryCollection)?;
  write!(
    b,
    "{}(((100.0 0.0, 101.0 0.0, 101.0 1.0, 100.0 1.0, 100.0 0.0)),",
    ShapeType::MultiPolygon
  )?;
  b.push_str("((10.0 2.0, 11.0 2.0, 11.0 3.0, 10.0 3.0, 10.0 2.0))),");
  write!(b, "{}(101.0 10.0),", ShapeType::Point)?;
  write!(
    b,
    "{}(101.0 10.0, 180.0 90.0, -180.0 -90.0),",
    ShapeType::LineString
  )?;
  write!(b, "{}(-180.0, 180.0, 90.0, -90.0)", ShapeType::Envelope)?;
  b.push(')');
  let shape = SimpleWKTShapeParser::parse(&b)?;

  let Some(WKTShape::GeometryCollection(shapes)) = shape else {
    panic!("expected an array of shapes");
  };
  assert_eq!(4, shapes.len());
  assert!(matches!(shapes[0], Some(WKTShape::MultiPolygon(_))));
  assert!(matches!(shapes[1], Some(WKTShape::Point(_))));
  assert!(matches!(shapes[2], Some(WKTShape::LineString(_))));
  assert!(matches!(shapes[3], Some(WKTShape::Envelope(_))));
  Ok(())
}

// Additional coverage for numeric literals accepted by Double.parseDouble.
#[test]
fn test_hex_double_rounding() -> Result<()> {
  let shape = SimpleWKTShapeParser::parse("POINT(0x1.00000000000008p0 0x1.000000000000080001p0D)")?;
  let Some(WKTShape::Point(point)) = shape else {
    panic!("expected a Point");
  };
  assert_eq!([1.0, 1.0f64.next_up()], point);

  let shape = SimpleWKTShapeParser::parse("POINT(-0x1p-1075 0x1.0000000000001p-1075)")?;
  let Some(WKTShape::Point(point)) = shape else {
    panic!("expected a Point");
  };
  assert_eq!((-0.0f64).to_bits(), point[0].to_bits());
  assert_eq!(1, point[1].to_bits());
  Ok(())
}

#[test]
fn test_long_decimal_exponents() -> Result<()> {
  for (zeros, expected) in [(65_536, [f64::INFINITY, 0.0]), (655_360, [1.0, 1.0])] {
    let wkt = format!(
      "POINT(0.{}1e655360 1{}e-655360)",
      "0".repeat(zeros - 1),
      "0".repeat(zeros)
    );
    let Some(WKTShape::Point(point)) = SimpleWKTShapeParser::parse(&wkt)? else {
      panic!("expected a Point");
    };
    assert_eq!(expected, point);
  }
  Ok(())
}
