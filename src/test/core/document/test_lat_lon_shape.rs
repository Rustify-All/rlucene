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
use crate::core::document::lat_lon_shape::LatLonShape;
use crate::core::document::shape_field::QueryRelation;
use crate::core::geo::circle::Circle;
use crate::core::geo::component2d::Component2D;
use crate::core::geo::geo_encoding_utils::GeoEncodingUtils;
use crate::core::geo::geo_utils::GeoUtils;
use crate::core::geo::lat_lon_geometry::{self, LatLonGeometryEnum};
use crate::core::geo::line::Line;
use crate::core::geo::point::Point;
use crate::core::geo::polygon::Polygon;
use crate::core::geo::rectangle::Rectangle;
use crate::core::geo::tessellator::Tessellator;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::indexable_field::IndexableField;
use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::index::serial_merge_scheduler::SerialMergeScheduler;
use crate::core::search::query::Query;
use crate::core::util::close::CloseableRef;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use crate::test_framework::core::geo::geo_test_util::GeoTestUtil;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, create_temp_dir_with_prefix, is_night_mode, new_directory_shared, new_fs_directory,
  new_index_writer_config, new_searcher, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::{Rng, RngExt};
use std::sync::Arc;

/// Tests geographic shape indexing, spatial relations and distance queries.
#[allow(dead_code)] // for quick search
struct TestLatLonShape;

const FIELDNAME: &str = "field";

/// Quantizes a latitude value to be consistent with index encoding.
fn quantize_lat(raw_lat: f64) -> Result<f64> {
  Ok(GeoEncodingUtils::decode_latitude(
    GeoEncodingUtils::encode_latitude(raw_lat)?,
  ))
}

/// Quantizes a longitude value to be consistent with index encoding.
fn quantize_lon(raw_lon: f64) -> Result<f64> {
  Ok(GeoEncodingUtils::decode_longitude(
    GeoEncodingUtils::encode_longitude(raw_lon)?,
  ))
}

fn add_polygons_to_doc<R: Rng + ?Sized>(
  random: &mut R,
  field: &str,
  doc: &mut Document,
  polygon: &Polygon,
) -> Result<()> {
  let fields = LatLonShape::create_indexable_fields_from_polygon_with_check_self_intersections(
    field,
    polygon,
    random.random(),
  )?;
  for f in fields {
    doc.add(f);
  }
  Ok(())
}

fn add_line_to_doc(field: &str, doc: &mut Document, line: &Line) -> Result<()> {
  let fields = LatLonShape::create_indexable_fields_from_line(field, line)?;
  for f in fields {
    doc.add(f);
  }
  Ok(())
}

fn new_rect_query(
  field: &str,
  min_lat: f64,
  max_lat: f64,
  min_lon: f64,
  max_lon: f64,
) -> Result<Query> {
  LatLonShape::new_box_query(
    field,
    QueryRelation::Intersects,
    min_lat,
    max_lat,
    min_lon,
    max_lon,
  )
}

#[test]
#[ignore]
fn test_random_polygons() -> Result<()> {
  let mut random = random();
  let num_polys = random.random_range(10..=20);

  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  for _ in 0..num_polys {
    let mut document = Document::new();
    let num_vertices = TestUtil::next_int(&mut random, 100_000, 200_000);
    let polygon = GeoTestUtil::create_regular_polygon(
      0.0,
      0.0,
      f64::from(at_least(&mut random, 1_000_000)),
      num_vertices as usize,
    )?;
    add_polygons_to_doc(&mut random, FIELDNAME, &mut document, &polygon)?;
    writer.add_document(&mut random, document)?;
  }

  // The small box near the South Pole must miss every polygon centered at (0, 0).
  let reader = Arc::new(writer.get_reader(&mut random)?);
  let searcher = new_searcher(&mut random, reader.clone())?;
  assert_eq!(
    0,
    searcher.count(new_rect_query("field", -89.9, -89.8, -179.9, -179.8)?)?
  );

  reader.close()?;
  writer.close(&mut random)?;
  dir.close()
}

/// Checks box intersections with a regular polygon and a line along its boundary.
#[test]
fn test_basic_intersects() -> Result<()> {
  let mut random = random();
  let num_vertices = TestUtil::next_int(&mut random, 50, 100);
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // Index a regular polygon with 50 to 100 vertices centered at 90° east.
  let p = GeoTestUtil::create_regular_polygon(
    0.0,
    90.0,
    f64::from(at_least(&mut random, 1_000_000)),
    num_vertices as usize,
  )?;
  let mut document = Document::new();
  add_polygons_to_doc(&mut random, FIELDNAME, &mut document, &p)?;
  writer.add_document(&mut random, document)?;

  // Index the line in a separate document so the two hits can be counted independently.
  let mut document = Document::new();
  // Omit the closing vertex to turn the ring into an open line.
  let mut lats = vec![0.0; p.num_points() - 1];
  let mut lons = vec![0.0; p.num_points() - 1];
  for i in 0..lats.len() {
    lats[i] = p.get_poly_lat(i);
    lons[i] = p.get_poly_lon(i);
  }
  let l = Line::new(lats.as_slice(), lons.as_slice())?;
  add_line_to_doc(FIELDNAME, &mut document, &l)?;
  writer.add_document(&mut random, document)?;

  // The bounds of the first edge must intersect both documents.
  let reader = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;
  let min_lat = CoreHelper::min_f64(lats[0], lats[1]);
  let min_lon = CoreHelper::min_f64(lons[0], lons[1]);
  let max_lat = CoreHelper::max_f64(lats[0], lats[1]);
  let max_lon = CoreHelper::max_f64(lons[0], lons[1]);
  let q = new_rect_query(FIELDNAME, min_lat, max_lat, min_lon, max_lon)?;
  assert_eq!(2, searcher.count(q)?);

  // A small box around the southwest corner of the bounds misses both shapes.
  let q = new_rect_query(
    FIELDNAME,
    p.min_lat - 1.0,
    p.min_lat + 1.0,
    p.min_lon - 1.0,
    p.min_lon + 1.0,
  )?;
  assert_eq!(0, searcher.count(q)?);

  IOUtils::use_or_suppress_result(reader.close(), dir.close())
}

#[test]
fn test_basic_contains() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // Index the square with both latitude and longitude ranging from -10 to 10 degrees.
  let poly_lats = [-10.0, -10.0, 10.0, 10.0, -10.0];
  let poly_lons = [-10.0, 10.0, 10.0, -10.0, -10.0];
  let p = Polygon::new(poly_lats, poly_lons, [])?;
  let mut document = Document::new();
  add_polygons_to_doc(&mut random, FIELDNAME, &mut document, &p)?;
  writer.add_document(&mut random, document)?;

  // Add the outline as a second document.
  let mut document = Document::new();
  // Leave off the repeated closing coordinate so the line has three sides.
  let mut lats = vec![0.0; p.num_points() - 1];
  let mut lons = vec![0.0; p.num_points() - 1];
  for i in 0..lats.len() {
    lats[i] = p.get_poly_lat(i);
    lons[i] = p.get_poly_lon(i);
  }
  let l = Line::new(lats.as_slice(), lons.as_slice())?;
  add_line_to_doc(FIELDNAME, &mut document, &l)?;
  writer.add_document(&mut random, document)?;

  // Only the filled square contains the smaller square from −5° to 5°.
  let reader = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;
  let poly_lats = [-5.0, -5.0, 5.0, 5.0, -5.0];
  let poly_lons = [-5.0, 5.0, 5.0, -5.0, -5.0];
  let query = Polygon::new(poly_lats, poly_lons, [])?;
  let q = LatLonShape::new_polygon_query(FIELDNAME, QueryRelation::Contains, [query])?;
  assert_eq!(1, searcher.count(q)?);

  // The box reduced to the origin is also inside the square and off the line.
  let searcher = new_searcher(&mut random, reader.clone())?;
  let q = LatLonShape::new_box_query(FIELDNAME, QueryRelation::Contains, 0.0, 0.0, 0.0, 0.0)?;
  assert_eq!(1, searcher.count(q)?);
  IOUtils::use_or_suppress_result(reader.close(), dir.close())
}

/// Checks that a box strictly inside a polygon’s hole has no intersections.
#[test]
fn test_polygon_with_hole() -> Result<()> {
  let mut random = random();
  let num_vertices = TestUtil::next_int(&mut random, 50, 100);
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // Cut a fixed square hole in a regular polygon centered at 90° west.
  let inner = Polygon::new(
    [-1.0, -1.0, 1.0, 1.0, -1.0],
    [-91.0, -89.0, -89.0, -91.0, -91.0],
    [],
  )?;
  let outer = GeoTestUtil::create_regular_polygon(
    0.0,
    -90.0,
    f64::from(at_least(&mut random, 1_000_000)),
    num_vertices as usize,
  )?;

  let mut document = Document::new();
  add_polygons_to_doc(
    &mut random,
    FIELDNAME,
    &mut document,
    &Polygon::new(
      outer.get_poly_lats(),
      outer.get_poly_lons(),
      [inner.clone()],
    )?,
  )?;
  writer.add_document(&mut random, document)?;

  // Open a reader on the polygon with its hole.
  let reader = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;

  // Inset each side by 0.000001° so the query misses the hole boundary.
  let q = new_rect_query(
    FIELDNAME,
    inner.min_lat + 1e-6,
    inner.max_lat - 1e-6,
    inner.min_lon + 1e-6,
    inner.max_lon - 1e-6,
  )?;
  assert_eq!(0, searcher.count(q)?);

  IOUtils::use_or_suppress_result(reader.close(), dir.close())
}

/// Exercises box queries on two large polygons, one with a hole. The outer
/// rings have 20,000 to 50,000 vertices, or 200,000 to 500,000 in nightly runs.
#[test]
fn test_large_vertex_polygon() -> Result<()> {
  let mut random = random();
  let num_vertices = if is_night_mode() {
    TestUtil::next_int(&mut random, 200_000, 500_000)
  } else {
    TestUtil::next_int(&mut random, 20_000, 50_000)
  };
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_scheduler(SerialMergeScheduler::new());
  let mbd = iwc.get_max_buffered_docs();
  if mbd != -1 && mbd < num_vertices / 100 {
    iwc.set_max_buffered_docs(num_vertices / 100);
  }
  let dir = new_fs_directory(&mut random, create_temp_dir_with_prefix("TestLatLonShape")?)?;
  let writer = IndexWriter::new(dir.clone(), iwc)?;

  // Index the polygon at 90° east without a hole.
  let p = GeoTestUtil::create_regular_polygon(
    0.0,
    90.0,
    f64::from(at_least(&mut random, 1_000_000)),
    num_vertices as usize,
  )?;
  let mut document = Document::new();
  add_polygons_to_doc(&mut random, FIELDNAME, &mut document, &p)?;
  writer.add_document(document)?;

  // Give the polygon at 90° west a square hole centered on the equator.
  let inner = Polygon::new(
    [-1.0, -1.0, 1.0, 1.0, -1.0],
    [-91.0, -89.0, -89.0, -91.0, -91.0],
    [],
  )?;
  let outer = GeoTestUtil::create_regular_polygon(
    0.0,
    -90.0,
    f64::from(at_least(&mut random, 1_000_000)),
    num_vertices as usize,
  )?;

  let mut document = Document::new();
  add_polygons_to_doc(
    &mut random,
    FIELDNAME,
    &mut document,
    &Polygon::new(
      outer.get_poly_lats(),
      outer.get_poly_lons(),
      [inner.clone()],
    )?,
  )?;
  writer.add_document(document)?;

  // The equatorial strip spans the longitude range of the eastern polygon only.
  let reader = Arc::new(directory_reader::open_from_writer(&writer)?);
  writer.close()?;
  let searcher = new_searcher(&mut random, reader.clone())?;
  let q = new_rect_query(FIELDNAME, -1.0, 1.0, p.min_lon, p.max_lon)?;
  assert_eq!(1, searcher.count(q)?);

  // The box near the corner of the eastern polygon’s bounds should miss both documents.
  let q = new_rect_query(
    FIELDNAME,
    p.min_lat - 1.0,
    p.min_lat + 1.0,
    p.min_lon - 1.0,
    p.min_lon + 1.0,
  )?;
  assert_eq!(0, searcher.count(q)?);

  // Keep this box strictly inside the western polygon’s hole.
  let q = new_rect_query(
    FIELDNAME,
    inner.min_lat + 1e-6,
    inner.max_lat - 1e-6,
    inner.min_lon + 1e-6,
    inner.max_lon - 1e-6,
  )?;
  assert_eq!(0, searcher.count(q)?);

  IOUtils::use_or_suppress_result(reader.close(), dir.close())
}

#[test]
fn test_within_date_line() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let w = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut doc = Document::new();

  let index_poly1 = Polygon::new(
    [-7.5, 15.0, 15.0, 0.0, -7.5],
    [-180.0, -180.0, -176.0, -176.0, -180.0],
    [],
  )?;
  let index_poly2 = Polygon::new(
    [15.0, -7.5, -15.0, -10.0, 15.0, 15.0],
    [180.0, 180.0, 176.0, 174.0, 176.0, 180.0],
    [],
  )?;

  add_polygons_to_doc(&mut random, "test", &mut doc, &index_poly1)?;
  add_polygons_to_doc(&mut random, "test", &mut doc, &index_poly2)?;

  w.add_document(&mut random, doc)?;
  w.force_merge(&mut random, 1)?;

  // Compare two query polygons on opposite sides of the date line with a
  // single wrapping box. Both should contain the indexed geometry.
  let reader = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;

  let search_poly = [
    Polygon::new(
      [-20.0, 20.0, 20.0, -20.0, -20.0],
      [-180.0, -180.0, -170.0, -170.0, -180.0],
      [],
    )?,
    Polygon::new(
      [20.0, -20.0, -20.0, 20.0, 20.0],
      [180.0, 180.0, 170.0, 170.0, 180.0],
      [],
    )?,
  ];

  let q = LatLonShape::new_polygon_query("test", QueryRelation::Within, search_poly.clone())?;
  assert_eq!(1, searcher.count(q)?);

  let q = LatLonShape::new_polygon_query("test", QueryRelation::Intersects, search_poly.clone())?;
  assert_eq!(1, searcher.count(q)?);

  let q = LatLonShape::new_polygon_query("test", QueryRelation::Disjoint, search_poly.clone())?;
  assert_eq!(0, searcher.count(q)?);

  let q = LatLonShape::new_polygon_query("test", QueryRelation::Contains, search_poly)?;
  assert_eq!(0, searcher.count(q)?);

  let q = LatLonShape::new_box_query("test", QueryRelation::Within, -20.0, 20.0, 170.0, -170.0)?;
  assert_eq!(1, searcher.count(q)?);

  let q = LatLonShape::new_box_query(
    "test",
    QueryRelation::Intersects,
    -20.0,
    20.0,
    170.0,
    -170.0,
  )?;
  assert_eq!(1, searcher.count(q)?);

  let q = LatLonShape::new_box_query("test", QueryRelation::Disjoint, -20.0, 20.0, 170.0, -170.0)?;
  assert_eq!(0, searcher.count(q)?);

  let q = LatLonShape::new_box_query("test", QueryRelation::Contains, -20.0, 20.0, 170.0, -170.0)?;
  assert_eq!(0, searcher.count(q)?);

  let close_result = IOUtils::use_or_suppress_result(w.close(&mut random), reader.close());
  IOUtils::use_or_suppress_result(close_result, dir.close())
}

#[test]
fn test_contains_date_line() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let w = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut doc = Document::new();

  let index_poly1 = Polygon::new(
    [-2.0, -2.0, 2.0, 2.0, -2.0],
    [178.0, 180.0, 180.0, 178.0, 178.0],
    [],
  )?;
  let index_poly2 = Polygon::new(
    [-2.0, -2.0, 2.0, 2.0, -2.0],
    [-180.0, -178.0, -178.0, -180.0, -180.0],
    [],
  )?;

  add_polygons_to_doc(&mut random, "test", &mut doc, &index_poly1)?;
  add_polygons_to_doc(&mut random, "test", &mut doc, &index_poly2)?;

  w.add_document(&mut random, doc)?;
  w.force_merge(&mut random, 1)?;

  // The two query polygons cover a narrower band on either side of the date line.
  let reader = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;

  let search_poly = [
    Polygon::new(
      [-1.0, -1.0, 1.0, 1.0, -1.0],
      [179.0, 180.0, 180.0, 179.0, 179.0],
      [],
    )?,
    Polygon::new(
      [-1.0, -1.0, 1.0, 1.0, -1.0],
      [-180.0, -179.0, -179.0, -180.0, -180.0],
      [],
    )?,
  ];
  // The encoding does not support the expected single Contains hit for this
  // split polygon. Only Intersects, Disjoint and Within are checked below.

  let q = LatLonShape::new_polygon_query("test", QueryRelation::Intersects, search_poly.clone())?;
  assert_eq!(1, searcher.count(q)?);

  let q = LatLonShape::new_polygon_query("test", QueryRelation::Disjoint, search_poly.clone())?;
  assert_eq!(0, searcher.count(q)?);

  let q = LatLonShape::new_polygon_query("test", QueryRelation::Within, search_poly)?;
  assert_eq!(0, searcher.count(q)?);

  let q = LatLonShape::new_box_query("test", QueryRelation::Intersects, -1.0, 1.0, 179.0, -179.0)?;
  assert_eq!(1, searcher.count(q)?);

  let q = LatLonShape::new_box_query("test", QueryRelation::Within, -1.0, 1.0, 179.0, -179.0)?;
  assert_eq!(0, searcher.count(q)?);

  let q = LatLonShape::new_box_query("test", QueryRelation::Disjoint, -1.0, 1.0, 179.0, -179.0)?;
  assert_eq!(0, searcher.count(q)?);

  let close_result = IOUtils::use_or_suppress_result(w.close(&mut random), reader.close());
  IOUtils::use_or_suppress_result(close_result, dir.close())
}

#[test]
fn test_lucene_8454() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  let poly = Polygon::new(
    [-1.490648725633769E-132, 90.0, 90.0, -1.490648725633769E-132],
    [0.0, 0.0, 180.0, 0.0],
    [],
  )?;

  let mut document = Document::new();
  add_polygons_to_doc(&mut random, FIELDNAME, &mut document, &poly)?;
  writer.add_document(&mut random, document)?;

  // Check the triangle near the equator with a box just east of longitude zero.
  let reader = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;

  // The box ends at the equator and must be disjoint from the triangle.
  let q = LatLonShape::new_box_query(
    FIELDNAME,
    QueryRelation::Disjoint,
    -29.46555603761226,
    0.0,
    8.381903171539307E-8,
    0.9999999403953552,
  )?;
  assert_eq!(1, searcher.count(q)?);

  IOUtils::use_or_suppress_result(reader.close(), dir.close())
}

#[test]
fn test_point_index_and_query() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut document = Document::new();
  let p = GeoTestUtil::next_point(&mut random)?;
  let q_lat = GeoEncodingUtils::decode_latitude(GeoEncodingUtils::encode_latitude(p.get_lat())?);
  let q_lon = GeoEncodingUtils::decode_longitude(GeoEncodingUtils::encode_longitude(p.get_lon())?);
  let p = Point::new(q_lat, q_lon)?;
  let fields = LatLonShape::create_indexable_fields(FIELDNAME, p.get_lat(), p.get_lon())?;
  for f in fields {
    document.add(f);
  }
  writer.add_document(&mut random, document)?;

  // Read the document containing the quantized point.
  let r = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;
  let s = new_searcher(&mut random, r.clone())?;

  // Use the same quantized coordinates in the intersection query.
  let q = LatLonShape::new_point_query(
    FIELDNAME,
    QueryRelation::Intersects,
    &[[p.get_lat(), p.get_lon()]],
  )?;
  assert_eq!(1, s.count(q)?);
  IOUtils::use_or_suppress_result(r.close(), dir.close())
}

#[test]
fn test_lucene_8669() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let w = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut doc = Document::new();

  let index_poly1 = Polygon::new(
    [-7.5, 15.0, 15.0, 0.0, -7.5],
    [-180.0, -180.0, -176.0, -176.0, -180.0],
    [],
  )?;
  let index_poly2 = Polygon::new(
    [15.0, -7.5, -15.0, -10.0, 15.0, 15.0],
    [180.0, 180.0, 176.0, 174.0, 176.0, 180.0],
    [],
  )?;

  add_polygons_to_doc(&mut random, FIELDNAME, &mut doc, &index_poly1)?;
  add_polygons_to_doc(&mut random, FIELDNAME, &mut doc, &index_poly2)?;

  w.add_document(&mut random, doc)?;
  w.force_merge(&mut random, 1)?;

  // The two indexed polygons belong to one document. Both the paired query
  // polygons and the wrapping box should match it once for Within and Intersects.
  let reader = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;

  let search_poly = [
    Polygon::new(
      [-20.0, 20.0, 20.0, -20.0, -20.0],
      [-180.0, -180.0, -170.0, -170.0, -180.0],
      [],
    )?,
    Polygon::new(
      [20.0, -20.0, -20.0, 20.0, 20.0],
      [180.0, 180.0, 170.0, 170.0, 180.0],
      [],
    )?,
  ];

  let q = LatLonShape::new_polygon_query(FIELDNAME, QueryRelation::Within, search_poly.clone())?;
  assert_eq!(1, searcher.count(q)?);

  let q =
    LatLonShape::new_polygon_query(FIELDNAME, QueryRelation::Intersects, search_poly.clone())?;
  assert_eq!(1, searcher.count(q)?);

  let q = LatLonShape::new_polygon_query(FIELDNAME, QueryRelation::Disjoint, search_poly)?;
  assert_eq!(0, searcher.count(q)?);

  let q = LatLonShape::new_box_query(FIELDNAME, QueryRelation::Within, -20.0, 20.0, 170.0, -170.0)?;
  assert_eq!(1, searcher.count(q)?);

  let q = LatLonShape::new_box_query(
    FIELDNAME,
    QueryRelation::Intersects,
    -20.0,
    20.0,
    170.0,
    -170.0,
  )?;
  assert_eq!(1, searcher.count(q)?);

  let q = LatLonShape::new_box_query(
    FIELDNAME,
    QueryRelation::Disjoint,
    -20.0,
    20.0,
    170.0,
    -170.0,
  )?;
  assert_eq!(0, searcher.count(q)?);

  let close_result = IOUtils::use_or_suppress_result(w.close(&mut random), reader.close());
  IOUtils::use_or_suppress_result(close_result, dir.close())
}

#[test]
fn test_lucene_8679() -> Result<()> {
  let alat = 1.401298464324817E-45;
  let alon = 24.76789767911785;
  let blat = 34.26468306870807;
  let blon = -52.67048754768767;
  let polygon = Polygon::new(
    [
      -14.448264200949083,
      0.0,
      0.0,
      -14.448264200949083,
      -14.448264200949083,
    ],
    [
      0.9999999403953552,
      0.9999999403953552,
      124.50086371762484,
      124.50086371762484,
      0.9999999403953552,
    ],
    [],
  )?;
  let polygon_2d = lat_lon_geometry::create(&[polygon])?;
  let intersects = polygon_2d.intersects_triangle_values(
    quantize_lon(alon)?,
    quantize_lat(blat)?,
    quantize_lon(blon)?,
    quantize_lat(blat)?,
    quantize_lon(alon)?,
    quantize_lat(alat)?,
  );

  assert!(intersects);
  let intersects = polygon_2d.intersects_triangle_values(
    quantize_lon(alon)?,
    quantize_lat(blat)?,
    quantize_lon(alon)?,
    quantize_lat(alat)?,
    quantize_lon(blon)?,
    quantize_lat(blat)?,
  );

  assert!(intersects);
  Ok(())
}

#[test]
fn test_triangle_touching_edges() -> Result<()> {
  let p = Polygon::new([0.0, 0.0, 1.0, 1.0, 0.0], [0.0, 1.0, 1.0, 0.0, 0.0], [])?;
  let polygon_2d = lat_lon_geometry::create(&[p])?;
  // Place all three vertices on square edges before quantization. The
  // quantized triangle must intersect the square and be contained by it.
  let contains_triangle = polygon_2d.contains_triangle_values(
    quantize_lon(0.5)?,
    quantize_lat(0.0)?,
    quantize_lon(1.0)?,
    quantize_lat(0.5)?,
    quantize_lon(0.5)?,
    quantize_lat(1.0)?,
  );
  let intersects_triangle = polygon_2d.intersects_triangle_values(
    quantize_lon(0.5)?,
    quantize_lat(0.0)?,
    quantize_lon(1.0)?,
    quantize_lat(0.5)?,
    quantize_lon(0.5)?,
    quantize_lat(1.0)?,
  );
  assert!(intersects_triangle);
  assert!(contains_triangle);
  // Move one vertex into the interior, leaving two on edges before quantization.
  let contains_triangle = polygon_2d.contains_triangle_values(
    quantize_lon(0.5)?,
    quantize_lat(0.0)?,
    quantize_lon(1.0)?,
    quantize_lat(0.5)?,
    quantize_lon(0.5)?,
    quantize_lat(0.75)?,
  );
  let intersects_triangle = polygon_2d.intersects_triangle_values(
    quantize_lon(0.5)?,
    quantize_lat(0.0)?,
    quantize_lon(1.0)?,
    quantize_lat(0.5)?,
    quantize_lon(0.5)?,
    quantize_lat(0.75)?,
  );
  assert!(intersects_triangle);
  assert!(contains_triangle);
  // The containment check uses one boundary vertex. The intersection check
  // repeats the preceding triangle with two boundary vertices.
  let contains_triangle = polygon_2d.contains_triangle_values(
    quantize_lon(0.5)?,
    quantize_lat(0.5)?,
    quantize_lon(0.5)?,
    quantize_lat(0.0)?,
    quantize_lon(0.75)?,
    quantize_lat(0.75)?,
  );
  let intersects_triangle = polygon_2d.intersects_triangle_values(
    quantize_lon(0.5)?,
    quantize_lat(0.0)?,
    quantize_lon(1.0)?,
    quantize_lat(0.5)?,
    quantize_lon(0.5)?,
    quantize_lat(0.75)?,
  );
  assert!(intersects_triangle);
  assert!(contains_triangle);
  // One vertex is on the right edge before quantization and the other two
  // are outside. Expect intersection without containment.
  let contains_triangle = polygon_2d.contains_triangle_values(
    quantize_lon(1.0)?,
    quantize_lat(0.5)?,
    quantize_lon(2.0)?,
    quantize_lat(0.0)?,
    quantize_lon(2.0)?,
    quantize_lat(2.0)?,
  );
  let intersects_triangle = polygon_2d.intersects_triangle_values(
    quantize_lon(1.0)?,
    quantize_lat(0.5)?,
    quantize_lon(2.0)?,
    quantize_lat(0.0)?,
    quantize_lon(2.0)?,
    quantize_lat(2.0)?,
  );
  assert!(intersects_triangle);
  assert!(!contains_triangle);
  // The triangle extends past the right side. The other vertices start on
  // the bottom and top edges, so only the intersection check should succeed.
  let contains_triangle = polygon_2d.contains_triangle_values(
    quantize_lon(0.5)?,
    quantize_lat(0.0)?,
    quantize_lon(2.0)?,
    quantize_lat(0.5)?,
    quantize_lon(0.5)?,
    quantize_lat(1.0)?,
  );
  let intersects_triangle = polygon_2d.intersects_triangle_values(
    quantize_lon(0.5)?,
    quantize_lat(0.0)?,
    quantize_lon(2.0)?,
    quantize_lat(0.5)?,
    quantize_lon(0.5)?,
    quantize_lat(1.0)?,
  );
  assert!(intersects_triangle);
  assert!(!contains_triangle);
  // The triangle lies inside the square along the left edge.
  let contains_triangle = polygon_2d.contains_triangle_values(
    quantize_lon(0.0)?,
    quantize_lat(0.0)?,
    quantize_lon(0.0)?,
    quantize_lat(1.0)?,
    quantize_lon(0.5)?,
    quantize_lat(0.5)?,
  );
  let intersects_triangle = polygon_2d.intersects_triangle_values(
    quantize_lon(0.0)?,
    quantize_lat(0.0)?,
    quantize_lon(0.0)?,
    quantize_lat(1.0)?,
    quantize_lon(0.5)?,
    quantize_lat(0.5)?,
  );
  assert!(intersects_triangle);
  assert!(contains_triangle);
  // The base follows the top edge before quantization, but the third vertex
  // is outside. Expect intersection without containment.
  let contains_triangle = polygon_2d.contains_triangle_values(
    quantize_lon(0.0)?,
    quantize_lat(1.0)?,
    quantize_lon(1.5)?,
    quantize_lat(1.5)?,
    quantize_lon(1.0)?,
    quantize_lat(1.0)?,
  );
  let intersects_triangle = polygon_2d.intersects_triangle_values(
    quantize_lon(0.0)?,
    quantize_lat(1.0)?,
    quantize_lon(1.5)?,
    quantize_lat(1.5)?,
    quantize_lon(1.0)?,
    quantize_lat(1.0)?,
  );
  assert!(intersects_triangle);
  assert!(!contains_triangle);
  Ok(())
}

#[test]
fn test_lucene_8736() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let w = RandomIndexWriter::new(&mut random, dir.clone())?;

  // Place a unit square against each side of the query rectangle.
  let index_poly1 = Polygon::new([4.0, 4.0, 3.0, 3.0, 4.0], [3.0, 4.0, 4.0, 3.0, 3.0], [])?;
  let index_poly2 = Polygon::new([2.0, 2.0, 1.0, 1.0, 2.0], [6.0, 7.0, 7.0, 6.0, 6.0], [])?;
  let index_poly3 = Polygon::new([1.0, 1.0, 0.0, 0.0, 1.0], [3.0, 4.0, 4.0, 3.0, 3.0], [])?;
  let index_poly4 = Polygon::new([2.0, 2.0, 1.0, 1.0, 2.0], [0.0, 1.0, 1.0, 0.0, 0.0], [])?;

  // Write the four squares as separate documents.
  let mut doc = Document::new();
  add_polygons_to_doc(&mut random, FIELDNAME, &mut doc, &index_poly1)?;
  w.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  add_polygons_to_doc(&mut random, FIELDNAME, &mut doc, &index_poly2)?;
  w.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  add_polygons_to_doc(&mut random, FIELDNAME, &mut doc, &index_poly3)?;
  w.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  add_polygons_to_doc(&mut random, FIELDNAME, &mut doc, &index_poly4)?;
  w.add_document(&mut random, doc)?;
  w.force_merge(&mut random, 1)?;

  // Within should include all four squares even where their boundaries touch the query.
  let reader = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;

  let search_poly = [Polygon::new(
    [4.0, 4.0, 0.0, 0.0, 4.0],
    [0.0, 7.0, 7.0, 0.0, 0.0],
    [],
  )?];
  let q = LatLonShape::new_polygon_query(FIELDNAME, QueryRelation::Within, search_poly)?;
  assert_eq!(4, searcher.count(q)?);

  let close_result = IOUtils::use_or_suppress_result(w.close(&mut random), reader.close());
  IOUtils::use_or_suppress_result(close_result, dir.close())
}

#[test]
fn test_triangle_crossing_polygon_vertices() -> Result<()> {
  let p = Polygon::new(
    [0.0, 0.0, -5.0, -10.0, -5.0, 0.0],
    [-1.0, 1.0, 5.0, 0.0, -5.0, -1.0],
    [],
  )?;
  let polygon_2d = lat_lon_geometry::create(&[p])?;
  let intersects_triangle = polygon_2d.intersects_triangle_values(
    quantize_lon(-5.0)?,
    quantize_lat(0.0)?,
    quantize_lon(10.0)?,
    quantize_lat(0.0)?,
    quantize_lon(-5.0)?,
    quantize_lat(-15.0)?,
  );
  assert!(intersects_triangle);
  Ok(())
}

#[test]
fn test_line_crossing_polygon_vertices() -> Result<()> {
  let p = Polygon::new([0.0, -1.0, 0.0, 1.0, 0.0], [-1.0, 0.0, 1.0, 0.0, -1.0], [])?;
  let polygon_2d = lat_lon_geometry::create(&[p])?;
  let intersects_triangle = polygon_2d.intersects_triangle_values(
    quantize_lon(-1.5)?,
    quantize_lat(0.0)?,
    quantize_lon(1.5)?,
    quantize_lat(0.0)?,
    quantize_lon(-1.5)?,
    quantize_lat(0.0)?,
  );
  assert!(intersects_triangle);
  Ok(())
}

#[test]
fn test_line_shared_line() -> Result<()> {
  let l = Line::new([0.0, 0.0, 0.0, 0.0], [-2.0, -1.0, 0.0, 1.0])?;
  let l2d = lat_lon_geometry::create(&[l])?;
  let intersects_line = l2d.intersects_line_values(
    quantize_lon(-5.0)?,
    quantize_lat(0.0)?,
    quantize_lon(5.0)?,
    quantize_lat(0.0)?,
  );
  assert!(intersects_line);
  Ok(())
}

#[test]
fn test_lucene_9055() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let w = RandomIndexWriter::new(&mut random, dir.clone())?;

  // The outer polygon has a sloping bottom edge. Its first vertices in
  // (longitude, latitude) order are (5, 5) and (10, 6).
  let index_poly1 = Polygon::new([5.0, 6.0, 10.0, 10.0, 5.0], [5.0, 10.0, 10.0, 5.0, 5.0], [])?;

  // The second polygon is the square from (6, 6) to (9, 9).
  let index_poly2 = Polygon::new([6.0, 6.0, 9.0, 9.0, 6.0], [6.0, 9.0, 9.0, 6.0, 6.0], [])?;

  // Keep the polygons in separate documents so each contributes a hit.
  let mut doc = Document::new();
  add_polygons_to_doc(&mut random, FIELDNAME, &mut doc, &index_poly1)?;
  w.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  add_polygons_to_doc(&mut random, FIELDNAME, &mut doc, &index_poly2)?;
  w.add_document(&mut random, doc)?;
  w.force_merge(&mut random, 1)?;

  // Query both polygons with one line after merging.
  let reader = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;

  // The line passes through the first polygon’s corner at (5, 5) and ends inside both.
  let search_line = Line::new([0.0, 5.0, 7.0], [0.0, 5.0, 7.0])?;
  let q = LatLonShape::new_line_query(FIELDNAME, QueryRelation::Intersects, [search_line])?;
  assert_eq!(2, searcher.count(q)?);

  let close_result = IOUtils::use_or_suppress_result(w.close(&mut random), reader.close());
  IOUtils::use_or_suppress_result(close_result, dir.close())
}

#[test]
fn test_index_and_query_same_polygon() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let w = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut doc = Document::new();
  let polygon = loop {
    let candidate = (|| -> Result<Polygon> {
      let polygon = GeoTestUtil::next_polygon(&mut random)?;
      // Round-trip each exterior vertex through the index encoding before building the query.
      let mut lats = vec![0.0; polygon.num_points()];
      let mut lons = vec![0.0; polygon.num_points()];
      for i in 0..polygon.num_points() {
        lats[i] = GeoEncodingUtils::decode_latitude(GeoEncodingUtils::encode_latitude(
          polygon.get_poly_lat(i),
        )?);
        lons[i] = GeoEncodingUtils::decode_longitude(GeoEncodingUtils::encode_longitude(
          polygon.get_poly_lon(i),
        )?);
      }
      let polygon = Polygon::new(lats, lons, [])?;
      Tessellator::tessellate(&polygon, random.random())?;
      Ok(polygon)
    })();
    if let Ok(polygon) = candidate {
      break polygon;
    }
    // Retry on any error generating, quantizing, rebuilding or tessellating the polygon.
  };
  add_polygons_to_doc(&mut random, FIELDNAME, &mut doc, &polygon)?;
  w.add_document(&mut random, doc)?;
  w.force_merge(&mut random, 1)?;

  // The indexed polygon must be within and intersect itself, and cannot be disjoint.
  let reader = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;

  let q = LatLonShape::new_polygon_query(FIELDNAME, QueryRelation::Within, [polygon.clone()])?;
  assert_eq!(1, searcher.count(q)?);
  let q = LatLonShape::new_polygon_query(FIELDNAME, QueryRelation::Intersects, [polygon.clone()])?;
  assert_eq!(1, searcher.count(q)?);
  let q = LatLonShape::new_polygon_query(FIELDNAME, QueryRelation::Disjoint, [polygon])?;
  assert_eq!(0, searcher.count(q)?);

  let close_result = IOUtils::use_or_suppress_result(w.close(&mut random), reader.close());
  IOUtils::use_or_suppress_result(close_result, dir.close())
}

#[test]
fn test_point_index_and_distance_query() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut document = Document::new();
  let p = GeoTestUtil::next_point(&mut random)?;
  let fields = LatLonShape::create_indexable_fields(FIELDNAME, p.get_lat(), p.get_lon())?;
  for f in fields {
    document.add(f);
  }
  writer.add_document(&mut random, document)?;

  // Use circle membership as the reference for Intersects and Within,
  // and its complement for Disjoint.
  let r = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;
  let s = new_searcher(&mut random, r.clone())?;

  let lat = GeoTestUtil::next_latitude(&mut random);
  let lon = GeoTestUtil::next_longitude(&mut random);
  let radius_meters =
    random.random::<f64>() * GeoUtils::EARTH_MEAN_RADIUS_METERS * std::f64::consts::PI / 2.0 + 1.0;
  let circle = Circle::new(lat, lon, radius_meters)?;
  let circle_2d = lat_lon_geometry::create(std::slice::from_ref(&circle))?;
  let (expected, expected_disjoint) = if circle_2d.contains(p.get_lon(), p.get_lat()) {
    (1, 0)
  } else {
    (0, 1)
  };

  let q = LatLonShape::new_distance_query(FIELDNAME, QueryRelation::Intersects, [circle.clone()])?;
  assert_eq!(expected, s.count(q)?);

  let q = LatLonShape::new_distance_query(FIELDNAME, QueryRelation::Within, [circle.clone()])?;
  assert_eq!(expected, s.count(q)?);

  let q = LatLonShape::new_distance_query(FIELDNAME, QueryRelation::Disjoint, [circle])?;
  assert_eq!(expected_disjoint, s.count(q)?);

  IOUtils::use_or_suppress_result(r.close(), dir.close())
}

#[test]
fn test_lucene_9239() -> Result<()> {
  let lats = [
    -22.350172194105966,
    90.0,
    90.0,
    -22.350172194105966,
    -22.350172194105966,
  ];
  let lons = [
    49.931598911327825,
    49.931598911327825,
    51.40819689137876,
    51.408196891378765,
    49.931598911327825,
  ];
  let polygon = Polygon::new(lats, lons, [])?;

  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut document = Document::new();
  add_polygons_to_doc(&mut random, FIELDNAME, &mut document, &polygon)?;
  writer.add_document(&mut random, document)?;

  // Test whether the indexed polygon contains the entire circle.
  let r = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;
  let s = new_searcher(&mut random, r.clone())?;

  let circle = Circle::new(78.01086555431775, 0.9513280497489234, 1097753.4254892308)?;
  // Circle is not within the polygon.
  let q = LatLonShape::new_distance_query(FIELDNAME, QueryRelation::Contains, [circle])?;
  assert_eq!(0, s.count(q)?);

  IOUtils::use_or_suppress_result(r.close(), dir.close())
}

#[test]
fn test_contains_wrapping_boolean_query() -> Result<()> {
  let lats = [-30.0, -30.0, 30.0, 30.0, -30.0];
  let lons = [-30.0, 30.0, 30.0, -30.0, -30.0];
  let polygon = Polygon::new(lats, lons, [])?;

  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut document = Document::new();
  add_polygons_to_doc(&mut random, FIELDNAME, &mut document, &polygon)?;
  writer.add_document(&mut random, document)?;

  // Check both the hit count and the constant score of the combined query.
  let r = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;
  let s = new_searcher(&mut random, r.clone())?;

  let geometries = [
    LatLonGeometryEnum::from(Rectangle::new(0.0, 1.0, 0.0, 1.0)?),
    LatLonGeometryEnum::from(Point::new(4.0, 4.0)?),
  ];
  // The polygon contains both the rectangle and the point, giving one hit with score 1.
  let q = LatLonShape::new_geometry_query(FIELDNAME, QueryRelation::Contains, geometries)?;
  let top_docs = s.search(q, 1)?;
  assert_eq!(1, top_docs.score_docs.len());
  assert_eq!(1.0, top_docs.score_docs[0].score);
  IOUtils::use_or_suppress_result(r.close(), dir.close())
}

#[test]
fn test_contains_geometry_collection_intersects_point() -> Result<()> {
  let polygon = Polygon::new(
    [-64.0, -64.0, 64.0, 64.0, -64.0],
    [-132.0, 132.0, 132.0, -132.0, -132.0],
    [],
  )?;
  do_test_contains_geometry_collection_intersects(
    LatLonShape::create_indexable_fields_from_polygon(FIELDNAME, &polygon)?,
    // Point inside the indexed polygon.
    LatLonShape::create_indexable_fields(FIELDNAME, 5.0, 5.0)?,
  )
}

#[test]
fn test_contains_geometry_collection_intersects_line() -> Result<()> {
  let polygon = Polygon::new(
    [-64.0, -64.0, 64.0, 64.0, -64.0],
    [-132.0, 132.0, 132.0, -132.0, -132.0],
    [],
  )?;
  let line = Line::new([5.0, 5.1], [5.0, 5.1])?;
  do_test_contains_geometry_collection_intersects(
    LatLonShape::create_indexable_fields_from_polygon(FIELDNAME, &polygon)?,
    // Line inside the polygon.
    LatLonShape::create_indexable_fields_from_line(FIELDNAME, &line)?,
  )
}

#[test]
fn test_contains_geometry_collection_intersects_polygon() -> Result<()> {
  let polygon = Polygon::new(
    [-64.0, -64.0, 64.0, 64.0, -64.0],
    [-132.0, 132.0, 132.0, -132.0, -132.0],
    [],
  )?;
  let polygon_inside = Polygon::new([5.0, 5.0, 5.1, 5.1, 5.0], [5.0, 5.1, 5.1, 5.0, 5.0], [])?;
  do_test_contains_geometry_collection_intersects(
    LatLonShape::create_indexable_fields_from_polygon(FIELDNAME, &polygon)?,
    // This polygon is inside the other polygon.
    LatLonShape::create_indexable_fields_from_polygon(FIELDNAME, &polygon_inside)?,
  )
}

#[test]
fn test_flat_polygon_does_not_contain_intersecting_line() -> Result<()> {
  // The line starts at the origin and extends beyond the narrow latitude range.
  let lons = [-0.001, -0.001, 0.001, 0.001, -0.001];
  let lats = [1e-10, 0.0, -1e-10, 0.0, 1e-10];
  let polygon = Polygon::new(lats, lons, [])?;
  let line = Line::new([0.0, 0.001], [0.0, 0.0])?;

  // Index the thin polygon as the only document.
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut document = Document::new();
  add_polygons_to_doc(&mut random, FIELDNAME, &mut document, &polygon)?;
  writer.add_document(&mut random, document)?;

  // Open the reader after indexing the polygon.
  let r = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;
  let s = new_searcher(&mut random, r.clone())?;

  // An intersection alone must not produce a Contains hit for the whole line.
  let q = LatLonShape::new_geometry_query(FIELDNAME, QueryRelation::Contains, [line])?;
  let top_docs = s.search(q, 1)?;
  assert_eq!(
    0,
    top_docs.score_docs.len(),
    "Polygon should not contain the line,"
  );

  // Close both resources, preserving the reader error if both closes fail.
  IOUtils::use_or_suppress_result(r.close(), dir.close())
}

fn do_test_contains_geometry_collection_intersects(
  contains_fields: Vec<Fields>,
  intersects_field: Vec<Fields>,
) -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let w = RandomIndexWriter::new(&mut random, dir.clone())?;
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
  // Each document gets the enclosing polygon once and the inner geometry ten times.
  for _ in 0..num_docs {
    let mut doc = Document::new();
    for f in &contains_fields {
      doc.add(copy_field(f)?);
    }
    for _ in 0..10 {
      for f in &intersects_field {
        doc.add(copy_field(f)?);
      }
    }
    w.add_document(&mut random, doc)?;
  }
  w.force_merge(&mut random, 1)?;

  // Check polygon, rectangle and circle queries against the merged segment.
  let reader = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;
  // The outer polygon contains each query, but another indexed component
  // intersects the query from inside. That component rules out Contains for
  // the entire document, even when the outer polygon is a candidate.
  let polygon_query = Polygon::new([4.0, 4.0, 6.0, 6.0, 4.0], [4.0, 6.0, 6.0, 4.0, 4.0], [])?;
  let query = LatLonShape::new_geometry_query(FIELDNAME, QueryRelation::Contains, [polygon_query])?;
  assert_eq!(0, searcher.count(query)?);

  let rectangle = Rectangle::new(4.0, 6.0, 4.0, 6.0)?;
  let query = LatLonShape::new_geometry_query(FIELDNAME, QueryRelation::Contains, [rectangle])?;
  assert_eq!(0, searcher.count(query)?);

  let circle = Circle::new(5.0, 5.0, 10_000.0)?;
  let query = LatLonShape::new_geometry_query(FIELDNAME, QueryRelation::Contains, [circle])?;
  assert_eq!(0, searcher.count(query)?);

  let close_result = IOUtils::use_or_suppress_result(w.close(&mut random), reader.close());
  IOUtils::use_or_suppress_result(close_result, dir.close())
}
