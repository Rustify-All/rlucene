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
use super::geo_3d_util::Geo3DUtil;
use crate::core::util::error::lucene_error::Result;
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::distance_style::{ARC, NORMAL};
use crate::spatial3d::geom::geo_area::{CONTAINS, GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_area_factory::GeoAreaFactory;
use crate::spatial3d::geom::geo_bbox::GeoBBox;
use crate::spatial3d::geom::geo_bbox_factory::GeoBBoxFactory;
use crate::spatial3d::geom::geo_north_rectangle::GeoNorthRectangle;
use crate::spatial3d::geom::geo_outside_distance::GeoOutsideDistance;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_polygon_factory::GeoPolygonFactory;
use crate::spatial3d::geom::geo_rectangle::GeoRectangle;
use crate::spatial3d::geom::lat_lon_bounds::LatLonBounds;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::{SPHERE, WGS84};
use crate::spatial3d::geom::vector::Vector;
use crate::spatial3d::geom::xyz_bounds::XYZBounds;
use crate::spatial3d::geom::xyz_solid_factory::XYZSolidFactory;
use crate::test_framework::core::geo::geo_test_util::GeoTestUtil;
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::f64_equals;
use std::f64::consts::PI;
use std::sync::Arc;

/// Test spherical bounding boxes, including boxes narrower than the angular resolution.
#[allow(dead_code)] // for quick search
struct TestGeoBBox;

const DEGREES_TO_RADIANS: f64 = PI / 180.0;

/// Check a polygon against a latitude line and a rectangle.
/// To inspect both shapes, use `println!("Shape = {shape} Rect = {bbox}")`.
#[test]
fn test_bbox_degenerate() -> Result<()> {
  const RAD: f64 = DEGREES_TO_RADIANS;
  let points = vec![
    GeoPoint::new(&SPHERE, -49. * RAD, -176. * RAD)?,
    GeoPoint::new(&SPHERE, -11. * RAD, 101. * RAD)?,
    GeoPoint::new(&SPHERE, 24. * RAD, -30. * RAD)?,
  ];
  let shape = GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points)?.unwrap();
  let bbox = GeoBBoxFactory::make_geo_bbox(
    Arc::clone(&SPHERE),
    -64. * RAD,
    -64. * RAD,
    -180. * RAD,
    180. * RAD,
  )?;
  let relationship = bbox.get_relationship(&shape)?;
  assert_eq!(CONTAINS, relationship);
  let bbox = GeoBBoxFactory::make_geo_bbox(
    Arc::clone(&SPHERE),
    -61.85 * RAD,
    -67.5 * RAD,
    -180. * RAD,
    -168.75 * RAD,
  )?;
  let relationship = bbox.get_relationship(&shape)?;
  assert_eq!(CONTAINS, relationship);
  Ok(())
}

/// Check membership across the date line and measure distances to a rectangle's edge.
#[test]
fn test_bbox_point_within() -> Result<()> {
  // Standard normal Rect box, not crossing dateline
  let mut bbox = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), 0.0, -PI * 0.25, -1.0, 1.0)?;
  let mut gp = GeoPoint::new(&SPHERE, -0.1, 0.0)?;
  assert!(bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.1, 0.0)?;
  assert!(!bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -PI * 0.5, 0.0)?;
  assert!(!bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -0.1, 1.1)?;
  assert!(!bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -0.1, -1.1)?;
  assert!(!bbox.is_within_vector(&gp)?);
  assert!(f64_equals(
    0.1,
    bbox.compute_outside_distance(&ARC, &gp)?,
    1e-2
  ));
  assert!(f64_equals(
    0.1,
    bbox.compute_outside_distance(&NORMAL, &gp)?,
    1e-2
  ));
  assert!(f64_equals(
    0.1,
    bbox.compute_outside_distance(&NORMAL, &gp)?,
    1e-2
  ));

  // Standard normal Rect box, crossing dateline
  bbox = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), 0.0, -PI * 0.25, PI - 1.0, -PI + 1.0)?;
  gp = GeoPoint::new(&SPHERE, -0.1, -PI)?;
  assert!(bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.1, -PI)?;
  assert!(!bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -PI * 0.5, -PI)?;
  assert!(!bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -0.1, -PI + 1.1)?;
  assert!(!bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -0.1, (-PI - 1.1) + PI * 2.0)?;
  assert!(!bbox.is_within_vector(&gp)?);

  // Latitude zone rectangle
  bbox = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), 0.0, -PI * 0.25, -PI, PI)?;
  gp = GeoPoint::new(&SPHERE, -0.1, -PI)?;
  assert!(bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.1, -PI)?;
  assert!(!bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -PI * 0.5, -PI)?;
  assert!(!bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -0.1, -PI + 1.1)?;
  assert!(bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -0.1, (-PI - 1.1) + PI * 2.0)?;
  assert!(bbox.is_within_vector(&gp)?);

  // World
  bbox = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), PI * 0.5, -PI * 0.5, -PI, PI)?;
  gp = GeoPoint::new(&SPHERE, -0.1, -PI)?;
  assert!(bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.1, -PI)?;
  assert!(bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -PI * 0.5, -PI)?;
  assert!(bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -0.1, -PI + 1.1)?;
  assert!(bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -0.1, (-PI - 1.1) + PI * 2.0)?;
  assert!(bbox.is_within_vector(&gp)?);
  Ok(())
}

/// Expanding a rectangle moves each edge outward by the specified angle.
#[test]
fn test_bbox_expand() -> Result<()> {
  // Standard normal Rect box, not crossing dateline
  let mut bbox = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), 0.0, -PI * 0.25, -1.0, 1.0)?;
  bbox = bbox.expand(0.1)?;
  let mut gp = GeoPoint::new(&SPHERE, 0.05, 0.0)?;
  assert!(bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.15, 0.0)?;
  assert!(!bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -PI * 0.25 - 0.05, 0.0)?;
  assert!(bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -PI * 0.25 - 0.15, 0.0)?;
  assert!(!bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -0.1, -1.05)?;
  assert!(bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -0.1, -1.15)?;
  assert!(!bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -0.1, 1.05)?;
  assert!(bbox.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -0.1, 1.15)?;
  assert!(!bbox.is_within_vector(&gp)?);
  Ok(())
}

/// Check latitude, longitude and Cartesian bounds for rectangles, slices and zones.
#[test]
#[allow(clippy::approx_constant)] // Keep the six-decimal Z limits used with the 1e-6 tolerance.
fn test_bbox_bounds() -> Result<()> {
  let mut c = GeoBBoxFactory::make_geo_bbox(
    Arc::clone(&SPHERE),
    0.7570958596622309,
    -0.7458670829264561,
    -0.9566079379002148,
    1.4802570961901191,
  )?;
  let mut solid = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&SPHERE),
    0.10922258701604912,
    0.1248184603754517,
    -0.8172414690802067,
    0.9959041483215542,
    -0.6136586624726926,
    0.6821740363641521,
  )?;
  let mut point = GeoPoint::new(&SPHERE, 0.3719987557178081, 1.4529582778845198)?;
  assert!(c.is_within_vector(&point)?);
  assert!(solid.is_within_vector(&point)?);
  let mut relationship = solid.get_relationship(&c)?;
  assert!(relationship == OVERLAPS || relationship == CONTAINS || relationship == WITHIN);

  c = GeoBBoxFactory::make_geo_bbox(
    Arc::clone(&SPHERE),
    0.006607096847842122,
    -0.002828135860810422,
    -0.0012934461873348349,
    0.006727418645092394,
  )?;
  solid = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&SPHERE),
    0.9999995988328008,
    1.0000000002328306,
    -0.0012934708508166816,
    0.006727393021214471,
    -0.002828157275369464,
    0.006607074060760007,
  )?;
  point = GeoPoint::new(&SPHERE, -5.236470872437899E-4, 3.992578692654256E-4)?;
  assert!(c.is_within_vector(&point)?);
  assert!(solid.is_within_vector(&point)?);
  relationship = solid.get_relationship(&c)?;
  assert!(relationship == OVERLAPS || relationship == CONTAINS || relationship == WITHIN);

  c = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), PI * 0.25, -PI * 0.25, -1.0, 1.0)?;
  let mut b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  let mut xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    -1.0,
    b.get_left_longitude().expect("left longitude"),
    0.000001
  ));
  assert!(f64_equals(
    1.0,
    b.get_right_longitude().expect("right longitude"),
    0.000001
  ));
  assert!(f64_equals(
    -PI * 0.25,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    PI * 0.25,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    0.382051,
    xyzb.get_minimum_x().expect("minimum X"),
    0.000001
  ));
  assert!(f64_equals(
    1.0,
    xyzb.get_maximum_x().expect("maximum X"),
    0.000001
  ));
  assert!(f64_equals(
    -0.841471,
    xyzb.get_minimum_y().expect("minimum Y"),
    0.000001
  ));
  assert!(f64_equals(
    0.841471,
    xyzb.get_maximum_y().expect("maximum Y"),
    0.000001
  ));
  assert!(f64_equals(
    -0.707107,
    xyzb.get_minimum_z().expect("minimum Z"),
    0.000001
  ));
  assert!(f64_equals(
    0.707107,
    xyzb.get_maximum_z().expect("maximum Z"),
    0.000001
  ));

  let area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&SPHERE),
    xyzb.get_minimum_x().expect("minimum X") - 2.0 * Vector::MINIMUM_RESOLUTION,
    xyzb.get_maximum_x().expect("maximum X") + 2.0 * Vector::MINIMUM_RESOLUTION,
    xyzb.get_minimum_y().expect("minimum Y") - 2.0 * Vector::MINIMUM_RESOLUTION,
    xyzb.get_maximum_y().expect("maximum Y") + 2.0 * Vector::MINIMUM_RESOLUTION,
    xyzb.get_minimum_z().expect("minimum Z") - 2.0 * Vector::MINIMUM_RESOLUTION,
    xyzb.get_maximum_z().expect("maximum Z") + 2.0 * Vector::MINIMUM_RESOLUTION,
  )?;
  assert_eq!(WITHIN, area.get_relationship(&c)?);

  c = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), 0.0, -PI * 0.25, -1.0, 1.0)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    -1.0,
    b.get_left_longitude().expect("left longitude"),
    0.000001
  ));
  assert!(f64_equals(
    1.0,
    b.get_right_longitude().expect("right longitude"),
    0.000001
  ));
  assert!(f64_equals(
    -PI * 0.25,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    0.0,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    0.382051,
    xyzb.get_minimum_x().expect("minimum X"),
    0.000001
  ));
  assert!(f64_equals(
    1.0,
    xyzb.get_maximum_x().expect("maximum X"),
    0.000001
  ));
  assert!(f64_equals(
    -0.841471,
    xyzb.get_minimum_y().expect("minimum Y"),
    0.000001
  ));
  assert!(f64_equals(
    0.841471,
    xyzb.get_maximum_y().expect("maximum Y"),
    0.000001
  ));
  assert!(f64_equals(
    -0.707107,
    xyzb.get_minimum_z().expect("minimum Z"),
    0.000001
  ));
  assert!(f64_equals(
    0.0,
    xyzb.get_maximum_z().expect("maximum Z"),
    0.000001
  ));

  c = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), 0.0, -PI * 0.25, 1.0, -1.0)?;

  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  assert!(b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  // No longitude limit is recorded. Keep the original longitude checks disabled.
  // assert!(f64_equals(1.0, b.get_left_longitude().unwrap(), 0.000001));
  // assert!(f64_equals(-1.0, b.get_right_longitude().unwrap(), 0.000001));
  assert!(f64_equals(
    -PI * 0.25,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    0.0,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -1.0,
    xyzb.get_minimum_x().expect("minimum X"),
    0.000001
  ));
  assert!(f64_equals(
    0.540303,
    xyzb.get_maximum_x().expect("maximum X"),
    0.000001
  ));
  assert!(f64_equals(
    -1.0,
    xyzb.get_minimum_y().expect("minimum Y"),
    0.000001
  ));
  assert!(f64_equals(
    1.0,
    xyzb.get_maximum_y().expect("maximum Y"),
    0.000001
  ));
  assert!(f64_equals(
    -0.707107,
    xyzb.get_minimum_z().expect("minimum Z"),
    0.000001
  ));
  assert!(f64_equals(
    0.0,
    xyzb.get_maximum_z().expect("maximum Z"),
    0.000001
  ));

  c = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), PI * 0.5, -PI * 0.5, -1.0, 1.0)?;

  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  assert!(b.check_no_longitude_bound());
  assert!(b.check_no_top_latitude_bound());
  assert!(b.check_no_bottom_latitude_bound());
  // assert!(f64_equals(-1.0, b.get_left_longitude().unwrap(), 0.000001));
  // assert!(f64_equals(1.0, b.get_right_longitude().unwrap(), 0.000001));
  assert!(f64_equals(
    0.0,
    xyzb.get_minimum_x().expect("minimum X"),
    0.000001
  ));
  assert!(f64_equals(
    1.0,
    xyzb.get_maximum_x().expect("maximum X"),
    0.000001
  ));
  assert!(f64_equals(
    -0.841471,
    xyzb.get_minimum_y().expect("minimum Y"),
    0.000001
  ));
  assert!(f64_equals(
    0.841471,
    xyzb.get_maximum_y().expect("maximum Y"),
    0.000001
  ));
  assert!(f64_equals(
    -1.0,
    xyzb.get_minimum_z().expect("minimum Z"),
    0.000001
  ));
  assert!(f64_equals(
    1.0,
    xyzb.get_maximum_z().expect("maximum Z"),
    0.000001
  ));

  c = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), PI * 0.5, -PI * 0.5, 1.0, -1.0)?;

  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  assert!(b.check_no_longitude_bound());
  assert!(b.check_no_top_latitude_bound());
  assert!(b.check_no_bottom_latitude_bound());
  // assert!(f64_equals(1.0, b.get_left_longitude().unwrap(), 0.000001));
  // assert!(f64_equals(-1.0, b.get_right_longitude().unwrap(), 0.000001));
  assert!(f64_equals(
    -1.0,
    xyzb.get_minimum_x().expect("minimum X"),
    0.000001
  ));
  assert!(f64_equals(
    0.540303,
    xyzb.get_maximum_x().expect("maximum X"),
    0.000001
  ));
  assert!(f64_equals(
    -1.0,
    xyzb.get_minimum_y().expect("minimum Y"),
    0.000001
  ));
  assert!(f64_equals(
    1.0,
    xyzb.get_maximum_y().expect("maximum Y"),
    0.000001
  ));
  assert!(f64_equals(
    -1.0,
    xyzb.get_minimum_z().expect("minimum Z"),
    0.000001
  ));
  assert!(f64_equals(
    1.0,
    xyzb.get_maximum_z().expect("maximum Z"),
    0.000001
  ));

  // Check wide variants of rectangle and longitude slice

  c = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), 0.0, -PI * 0.25, -PI + 0.1, PI - 0.1)?;

  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  // assert!(f64_equals(-PI + 0.1, b.get_left_longitude().unwrap(), 0.000001));
  // assert!(f64_equals(PI - 0.1, b.get_right_longitude().unwrap(), 0.000001));
  assert!(f64_equals(
    -PI * 0.25,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    0.0,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));

  c = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), 0.0, -PI * 0.25, PI - 0.1, -PI + 0.1)?;

  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    PI - 0.1,
    b.get_left_longitude().expect("left longitude"),
    0.000001
  ));
  assert!(f64_equals(
    -PI + 0.1,
    b.get_right_longitude().expect("right longitude"),
    0.000001
  ));
  assert!(f64_equals(
    -PI * 0.25,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    0.0,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));

  c = GeoBBoxFactory::make_geo_bbox(
    Arc::clone(&SPHERE),
    PI * 0.5,
    -PI * 0.5,
    -PI + 0.1,
    PI - 0.1,
  )?;

  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(b.check_no_longitude_bound());
  assert!(b.check_no_top_latitude_bound());
  assert!(b.check_no_bottom_latitude_bound());
  // assert!(f64_equals(-PI + 0.1, b.get_left_longitude().unwrap(), 0.000001));
  // assert!(f64_equals(PI - 0.1, b.get_right_longitude().unwrap(), 0.000001));

  c = GeoBBoxFactory::make_geo_bbox(
    Arc::clone(&SPHERE),
    PI * 0.5,
    -PI * 0.5,
    PI - 0.1,
    -PI + 0.1,
  )?;

  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(b.check_no_longitude_bound());
  assert!(b.check_no_top_latitude_bound());
  assert!(b.check_no_bottom_latitude_bound());
  // assert!(f64_equals(PI - 0.1, b.get_left_longitude().unwrap(), 0.000001));
  // assert!(f64_equals(-PI + 0.1, b.get_right_longitude().unwrap(), 0.000001));

  // Check latitude zone
  c = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), 1.0, -1.0, -PI, PI)?;

  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    -1.0,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    1.0,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));

  // Now, combine a few things to test the bounds accumulator

  let mut c1 = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), PI * 0.5, -PI * 0.5, -PI, 0.0)?;
  let mut c2 = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), PI * 0.5, -PI * 0.5, 0.0, PI)?;

  b = LatLonBounds::new();
  c1.get_bounds(&mut b)?;
  c2.get_bounds(&mut b)?;
  assert!(b.check_no_longitude_bound());
  assert!(b.check_no_top_latitude_bound());
  assert!(b.check_no_bottom_latitude_bound());

  c1 = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), PI * 0.5, -PI * 0.5, -PI, 0.0)?;
  c2 = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), PI * 0.5, -PI * 0.5, 0.0, PI * 0.5)?;

  b = LatLonBounds::new();
  c1.get_bounds(&mut b)?;
  c2.get_bounds(&mut b)?;
  assert!(b.check_no_longitude_bound());
  assert!(b.check_no_top_latitude_bound());
  assert!(b.check_no_bottom_latitude_bound());
  // assert!(f64_equals(-PI, b.get_left_longitude().unwrap(), 0.000001));
  // assert!(f64_equals(PI * 0.5, b.get_right_longitude().unwrap(), 0.000001));

  c1 = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), PI * 0.5, -PI * 0.5, -PI * 0.5, 0.0)?;
  c2 = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), PI * 0.5, -PI * 0.5, 0.0, PI)?;

  b = LatLonBounds::new();
  c1.get_bounds(&mut b)?;
  c2.get_bounds(&mut b)?;
  assert!(b.check_no_longitude_bound());
  assert!(b.check_no_top_latitude_bound());
  assert!(b.check_no_bottom_latitude_bound());
  // assert!(f64_equals(-PI * 0.5, b.get_left_longitude().unwrap(), 0.000001));
  // assert!(f64_equals(PI, b.get_right_longitude().unwrap(), 0.000001));
  Ok(())
}

/// Check the enclosing solid of a narrow north rectangle.
#[test]
fn test_failure_case_1() -> Result<()> {
  let point = GeoPoint::from_xyz(
    -0.017413370801260174,
    -2.132522881412925E-18,
    0.9976113450663769,
  );
  let bbox = GeoNorthRectangle::new(
    Arc::clone(&WGS84),
    0.35451471030934045,
    9.908337057950734E-15,
    2.891004593509811E-11,
  )?;
  let mut bounds = XYZBounds::new();
  bbox.get_bounds(&mut bounds)?;
  let solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&WGS84),
    bounds.get_minimum_x().expect("minimum X"),
    bounds.get_maximum_x().expect("maximum X"),
    bounds.get_minimum_y().expect("minimum Y"),
    bounds.get_maximum_y().expect("maximum Y"),
    bounds.get_minimum_z().expect("minimum Z"),
    bounds.get_maximum_z().expect("maximum Z"),
  )?;

  assert!(!bbox.is_within_vector(&point)? || solid.is_within_vector(&point)?);
  Ok(())
}

/// Compare membership near the prime meridian.
#[test]
fn test_failure_case_2() -> Result<()> {
  // let point = GeoPoint::from_xyz(
  //   -0.7375647084975573, -2.3309121299774915E-10, 0.6746626163258577,
  // );
  let point = GeoPoint::from_xyz(
    -0.737564708579924,
    -9.032562595264542E-17,
    0.6746626165197899,
  );
  let bbox = GeoRectangle::new(
    Arc::clone(&WGS84),
    0.7988584710911523,
    0.25383311815493353,
    -1.2236144735575564E-12,
    7.356011300929654E-49,
  )?;
  let mut bounds = XYZBounds::new();
  bbox.get_bounds(&mut bounds)?;
  let solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&WGS84),
    bounds.get_minimum_x().expect("minimum X"),
    bounds.get_maximum_x().expect("maximum X"),
    bounds.get_minimum_y().expect("minimum Y"),
    bounds.get_maximum_y().expect("maximum Y"),
    bounds.get_minimum_z().expect("minimum Z"),
    bounds.get_maximum_z().expect("maximum Z"),
  )?;

  // let y_range = bounds.get_minimum_y().unwrap()..=bounds.get_maximum_y().unwrap();
  // println!("Within Y bounds? {}", y_range.contains(&point.y));
  // println!("Shape = {bbox}, within? {}", bbox.is_within_vector(&point)?);
  // println!("XYZBounds = {bounds}, within? {}, solid={solid}", solid.is_within_vector(&point)?);
  assert!(bbox.is_within_vector(&point)? == solid.is_within_vector(&point)?);
  Ok(())
}

/// A narrow latitude interval at the south pole must produce a valid area.
#[test]
fn test_lucene_10508() -> Result<()> {
  let mut random = random();
  let min_x = Geo3DUtil::from_degrees(GeoTestUtil::next_longitude(&mut random));
  let max_x = Geo3DUtil::from_degrees(GeoTestUtil::next_longitude(&mut random));
  let min_y = -PI * 0.5;
  let max_y = -PI * 0.5 + 1e-8;
  // A successful factory call always returns a concrete area.
  GeoAreaFactory::make_geo_area(Arc::clone(&SPHERE), max_y, min_y, min_x, max_x)?;
  Ok(())
}

/// Vary both extents from one representable step to many angular resolution units.
#[test]
fn test_bbox_random_degenerate() -> Result<()> {
  let mut random = random();
  for i in 0..100 {
    let min_x = Geo3DUtil::from_degrees(GeoTestUtil::next_longitude(&mut random));
    let max_x = (min_x + f64::from(i) * Vector::MINIMUM_ANGULAR_RESOLUTION).next_up();
    let min_y = Geo3DUtil::from_degrees(GeoTestUtil::next_latitude(&mut random));
    let max_y = (min_y + f64::from(i) * Vector::MINIMUM_ANGULAR_RESOLUTION).next_up();
    GeoAreaFactory::make_geo_area(Arc::clone(&SPHERE), max_y, min_y, min_x, max_x)?;
  }
  Ok(())
}

/// A thin rectangle near the north pole starts on the date line.
#[test]
fn test_bbox_lat_degenerate() -> Result<()> {
  let min_x = Geo3DUtil::from_degrees(-180.0);
  let max_x = Geo3DUtil::from_degrees(-174.37500008381903);
  let min_y = Geo3DUtil::from_degrees(89.99999765306711);
  let max_y = Geo3DUtil::from_degrees(89.99999794643372);
  GeoAreaFactory::make_geo_area(Arc::clone(&SPHERE), max_y, min_y, min_x, max_x)?;
  Ok(())
}

/// Keep the latitude interval narrow while sampling both longitudes independently.
#[test]
fn test_bbox_random_lat_degenerate() -> Result<()> {
  let mut random = random();
  for i in 0..100 {
    let min_x = Geo3DUtil::from_degrees(GeoTestUtil::next_longitude(&mut random));
    let max_x = Geo3DUtil::from_degrees(GeoTestUtil::next_longitude(&mut random));
    let min_y = Geo3DUtil::from_degrees(GeoTestUtil::next_latitude(&mut random));
    let max_y = (min_y + f64::from(i) * Vector::MINIMUM_ANGULAR_RESOLUTION).next_up();
    GeoAreaFactory::make_geo_area(Arc::clone(&SPHERE), max_y, min_y, min_x, max_x)?;
  }
  Ok(())
}

/// Keep the longitude interval narrow and order the two random latitudes from south to north.
#[test]
fn test_bbox_random_lon_degenerate() -> Result<()> {
  let mut random = random();
  for i in 0..100 {
    let min_x = Geo3DUtil::from_degrees(GeoTestUtil::next_longitude(&mut random));
    let max_x = (min_x + f64::from(i) * Vector::MINIMUM_ANGULAR_RESOLUTION).next_up();
    let mut min_y = Geo3DUtil::from_degrees(GeoTestUtil::next_latitude(&mut random));
    let mut max_y = Geo3DUtil::from_degrees(GeoTestUtil::next_latitude(&mut random));
    if min_y > max_y {
      std::mem::swap(&mut min_y, &mut max_y);
    }
    GeoAreaFactory::make_geo_area(Arc::clone(&SPHERE), max_y, min_y, min_x, max_x)?;
  }
  Ok(())
}
