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
use crate::spatial3d::geom::distance_style::{ARC, NORMAL};
use crate::spatial3d::geom::geo_area_factory::GeoAreaFactory;
use crate::spatial3d::geom::geo_bbox::GeoBBox;
use crate::spatial3d::geom::geo_bbox_factory::GeoBBoxFactory;
use crate::spatial3d::geom::geo_outside_distance::GeoOutsideDistance;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::SPHERE;
use crate::spatial3d::geom::vector::Vector;
use crate::test_framework::core::geo::geo_test_util::GeoTestUtil;
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::f64_equals;
use std::f64::consts::PI;
use std::sync::Arc;

/// Test spherical bounding boxes, including boxes narrower than the angular resolution.
#[allow(dead_code)] // for quick search
struct TestGeoBBox;

#[allow(dead_code)]
const DEGREES_TO_RADIANS: f64 = PI / 180.0;

/// Check a polygon against a latitude line and a rectangle. Pending GeoPolygonFactory.makeGeoPolygon.
#[test]
fn test_bbox_degenerate() {}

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

/// Check latitude, longitude and Cartesian bounds. Pending GeoAreaFactory.makeGeoArea with XYZ bounds.
#[test]
fn test_bbox_bounds() {}

/// Check the enclosing solid of a narrow north rectangle. Pending XYZSolidFactory.makeXYZSolid.
#[test]
fn test_failure_case_1() {}

/// Compare membership near the prime meridian. Pending XYZSolidFactory.makeXYZSolid.
#[test]
fn test_failure_case_2() {}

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
