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
use crate::core::document::document::Document;
use crate::core::document::field::Field;
use crate::core::document::fields::Fields;
use crate::core::document::shape_field::QueryRelation;
use crate::core::document::xy_shape::XYShape;
use crate::core::geo::component2d::Component2D;
use crate::core::geo::tessellator::Tessellator;
use crate::core::geo::xy_circle::XYCircle;
use crate::core::geo::xy_geometry::{self, XYGeometryEnum};
use crate::core::geo::xy_line::XYLine;
use crate::core::geo::xy_point::XYPoint;
use crate::core::geo::xy_polygon::XYPolygon;
use crate::core::geo::xy_rectangle::XYRectangle;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::indexable_field::IndexableField;
use crate::core::search::query::Query;
use crate::core::util::close::CloseableRef;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use crate::test_framework::core::geo::ShapeTestUtil;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, new_directory_shared, new_searcher, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;
use std::sync::Arc;

/// Tests Cartesian shapes with box, line, polygon, point and distance queries.
#[allow(dead_code)] // for quick search
struct TestXYShape;

const FIELDNAME: &str = "field";

fn add_polygons_to_doc(field: &str, doc: &mut Document, polygon: &XYPolygon) -> Result<()> {
  let fields = XYShape::create_indexable_fields_from_polygon(field, polygon)?;
  for f in fields {
    doc.add(f);
  }
  Ok(())
}

fn add_line_to_doc(field: &str, doc: &mut Document, line: &XYLine) -> Result<()> {
  let fields = XYShape::create_indexable_fields_from_line(field, line)?;
  for f in fields {
    doc.add(f);
  }
  Ok(())
}

fn new_rect_query(field: &str, min_x: f32, max_x: f32, min_y: f32, max_y: f32) -> Result<Query> {
  XYShape::new_box_query(field, QueryRelation::Intersects, min_x, max_x, min_y, max_y)
}

/// Checks intersections with a regular polygon and an open line along its edges.
#[test]
fn test_basic_intersects() -> Result<()> {
  let mut random = random();
  let num_vertices = TestUtil::next_int(&mut random, 50, 100) as usize;
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // Index a regular polygon with 50 to 100 vertices.
  let p = ShapeTestUtil::create_regular_polygon(
    0.0,
    90.0,
    f64::from(at_least(&mut random, 1_000_000)),
    num_vertices,
  )?;
  let mut document = Document::new();
  add_polygons_to_doc(FIELDNAME, &mut document, &p)?;
  writer.add_document(&mut random, document)?;

  // Use the same vertices without the closing point for a separate line document.
  let mut document = Document::new();
  let mut x = Vec::with_capacity(p.num_points() - 1);
  let mut y = Vec::with_capacity(p.num_points() - 1);
  for i in 0..p.num_points() - 1 {
    x.push(p.get_poly_x_at(i));
    y.push(p.get_poly_y_at(i));
  }
  let l = XYLine::new(x.as_slice(), y.as_slice())?;
  add_line_to_doc(FIELDNAME, &mut document, &l)?;
  writer.add_document(&mut random, document)?;

  // The bounds of the first edge must intersect both the polygon and the line.
  let reader = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;
  let min_x = CoreHelper::min_f32(x[0], x[1]);
  let min_y = CoreHelper::min_f32(y[0], y[1]);
  let max_x = CoreHelper::max_f32(x[0], x[1]);
  let max_y = CoreHelper::max_f32(y[0], y[1]);
  let q = new_rect_query(FIELDNAME, min_x, max_x, min_y, max_y)?;
  assert_eq!(2, searcher.count(q)?);

  // A small box around the lower-left corner of the bounds misses both shapes.
  let q = new_rect_query(
    FIELDNAME,
    p.min_x - 1.0,
    p.min_x + 1.0,
    p.min_y - 1.0,
    p.min_y + 1.0,
  )?;
  assert_eq!(0, searcher.count(q)?);

  // Express the first box as a closed polygon and expect the same two hits.
  let q = XYShape::new_polygon_query(
    FIELDNAME,
    QueryRelation::Intersects,
    [XYPolygon::new(
      [min_x, min_x, max_x, max_x, min_x],
      [min_y, max_y, max_y, min_y, min_y],
      [],
    )?],
  )?;
  assert_eq!(2, searcher.count(q)?);

  // Trace three sides of the box as an open line. Both documents still intersect it.
  let q = XYShape::new_line_query(
    FIELDNAME,
    QueryRelation::Intersects,
    [XYLine::new(
      [min_x, min_x, max_x, max_x],
      [min_y, max_y, max_y, min_y],
    )?],
  )?;
  assert_eq!(2, searcher.count(q)?);
  IOUtils::use_or_suppress_result(reader.close(), dir.close())
}

#[test]
fn test_bounding_box_queries() -> Result<()> {
  let mut random = random();
  let mut r1 = ShapeTestUtil::next_box(&mut random)?;
  let mut r2 = ShapeTestUtil::next_box(&mut random)?;
  // Accept r2 when all four bounds fall inside or on the corresponding bounds of r1.
  let p = loop {
    // The rectangle already stores f32 bounds. Require its polygon to tessellate at that precision.
    if are_box_disjoint(&r1, &r2) {
      let p = to_polygon(&r2)?;
      if Tessellator::tessellate_xy(&p, random.random()).is_ok() {
        break p;
      }
      // Discard both boxes if the polygon for r2 fails to tessellate.
    }
    r1 = ShapeTestUtil::next_box(&mut random)?;
    r2 = ShapeTestUtil::next_box(&mut random)?;
  };

  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  // Index the polygon formed from the inner rectangle r2.
  let mut document = Document::new();
  add_polygons_to_doc(FIELDNAME, &mut document, &p)?;
  writer.add_document(&mut random, document)?;

  // Compare the inner and outer boxes against the same indexed polygon.
  let reader = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;
  // The polygon intersects its own bounding box.
  let q = new_rect_query(FIELDNAME, r2.min_x, r2.max_x, r2.min_y, r2.max_y)?;
  assert_eq!(1, searcher.count(q)?);
  // The enclosing box r1 also intersects the polygon.
  let q = new_rect_query(FIELDNAME, r1.min_x, r1.max_x, r1.min_y, r1.max_y)?;
  assert_eq!(1, searcher.count(q)?);
  // Within tests the indexed polygon against the enclosing query box r1.
  let q = XYShape::new_box_query(
    FIELDNAME,
    QueryRelation::Within,
    r1.min_x,
    r1.max_x,
    r1.min_y,
    r1.max_y,
  )?;
  assert_eq!(1, searcher.count(q)?);
  IOUtils::use_or_suppress_result(reader.close(), dir.close())
}

#[test]
fn test_point_index_and_distance_query() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut document = Document::new();
  let px = ShapeTestUtil::next_float(&mut random);
  let py = ShapeTestUtil::next_float(&mut random);
  let fields = XYShape::create_indexable_fields(FIELDNAME, px, py)?;
  for f in fields {
    document.add(f);
  }
  writer.add_document(&mut random, document)?;

  // Use circle membership for Intersects and Within and its complement for Disjoint.
  let r = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;
  let s = new_searcher(&mut random, r.clone())?;
  let circle = ShapeTestUtil::next_circle(&mut random)?;
  let circle_2d = xy_geometry::create(std::slice::from_ref(&circle))?;
  let (expected, expected_disjoint) = if circle_2d.contains(f64::from(px), f64::from(py)) {
    (1, 0)
  } else {
    (0, 1)
  };
  let q = XYShape::new_distance_query(FIELDNAME, QueryRelation::Intersects, [circle])?;
  assert_eq!(expected, s.count(q)?);
  let q = XYShape::new_distance_query(FIELDNAME, QueryRelation::Within, [circle])?;
  assert_eq!(expected, s.count(q)?);
  let q = XYShape::new_distance_query(FIELDNAME, QueryRelation::Disjoint, [circle])?;
  assert_eq!(expected_disjoint, s.count(q)?);
  IOUtils::use_or_suppress_result(r.close(), dir.close())
}

#[test]
fn test_contains_wrapping_boolean_query() -> Result<()> {
  let ys = [-30.0, -30.0, 30.0, 30.0, -30.0];
  let xs = [-30.0, 30.0, 30.0, -30.0, -30.0];
  let polygon = XYPolygon::new(xs, ys, [])?;

  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut document = Document::new();
  add_polygons_to_doc(FIELDNAME, &mut document, &polygon)?;
  writer.add_document(&mut random, document)?;

  // Check both the hit count and score for a query containing two geometries.
  let r = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;
  let s = new_searcher(&mut random, r.clone())?;
  let geometries = [
    XYGeometryEnum::from(XYRectangle::new(0.0, 1.0, 0.0, 1.0)?),
    XYGeometryEnum::from(XYPoint::new(4.0, 4.0)?),
  ];
  // The polygon contains both the rectangle and the point, yielding one hit with score 1.
  let q = XYShape::new_geometry_query(FIELDNAME, QueryRelation::Contains, geometries)?;
  let top_docs = s.search(q, 1)?;
  assert_eq!(1, top_docs.score_docs.len());
  assert_eq!(1.0, top_docs.score_docs[0].score);
  IOUtils::use_or_suppress_result(r.close(), dir.close())
}

#[test]
fn test_contains_indexed_geometry_collection() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let w = RandomIndexWriter::new(&mut random, dir.clone())?;
  let polygon = XYPolygon::new(
    [-132.0, 132.0, 132.0, -132.0, -132.0],
    [-64.0, -64.0, 64.0, 64.0, -64.0],
    [],
  )?;
  let polygon_fields = XYShape::create_indexable_fields_from_polygon(FIELDNAME, &polygon)?;
  // POINT(5, 5) inside the indexed polygon.
  let point_fields = XYShape::create_indexable_fields(FIELDNAME, 5.0, 5.0)?;
  let num_docs = random.random_range(0..1000);
  // Documents own their fields. Copy the encoded bytes and field type without tessellating again.
  let copy_field = |field: &Fields| -> Result<Field> {
    let Fields::Triangle(triangle) = field else {
      unreachable!("expected a triangle field")
    };
    Field::from_bytes_ref(
      triangle.name().to_owned(),
      triangle
        .binary_value()?
        .expect("encoded triangle")
        .into_owned(),
      triangle.field_type().clone(),
    )
  };
  // Each document stores one polygon and ten copies of its interior point.
  for _ in 0..num_docs {
    let mut doc = Document::new();
    for f in &polygon_fields {
      doc.add(copy_field(f)?);
    }
    for _ in 0..10 {
      for f in &point_fields {
        doc.add(copy_field(f)?);
      }
    }
    w.add_document(&mut random, doc)?;
  }
  w.force_merge(&mut random, 1)?;

  // Search the merged segment for documents containing the query geometry.
  let reader = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;
  // The polygon encloses each query, but the indexed point at (5, 5) also
  // lies inside the query. That extra component rules out Contains for the
  // whole document in all three cases.
  let polygon_query = XYPolygon::new([4.0, 6.0, 6.0, 4.0, 4.0], [4.0, 4.0, 6.0, 6.0, 4.0], [])?;
  let query = XYShape::new_geometry_query(FIELDNAME, QueryRelation::Contains, [polygon_query])?;
  assert_eq!(0, searcher.count(query)?);
  let rectangle = XYRectangle::new(4.0, 6.0, 4.0, 6.0)?;
  let query = XYShape::new_geometry_query(FIELDNAME, QueryRelation::Contains, [rectangle])?;
  assert_eq!(0, searcher.count(query)?);
  let circle = XYCircle::new(5.0, 5.0, 1.0)?;
  let query = XYShape::new_geometry_query(FIELDNAME, QueryRelation::Contains, [circle])?;
  assert_eq!(0, searcher.count(query)?);
  let close_result = IOUtils::use_or_suppress_result(w.close(&mut random), reader.close());
  IOUtils::use_or_suppress_result(close_result, dir.close())
}

fn are_box_disjoint(r1: &XYRectangle, r2: &XYRectangle) -> bool {
  r1.min_x <= r2.min_x && r1.min_y <= r2.min_y && r1.max_x >= r2.max_x && r1.max_y >= r2.max_y
}

fn to_polygon(r: &XYRectangle) -> Result<XYPolygon> {
  XYPolygon::new(
    [r.min_x, r.max_x, r.max_x, r.min_x, r.min_x],
    [r.min_y, r.min_y, r.max_y, r.max_y, r.min_y],
    [],
  )
}
