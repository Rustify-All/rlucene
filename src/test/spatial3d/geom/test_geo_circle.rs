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
use crate::core::util::error::lucene_error::Result;
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::distance_style::{ARC, LINEAR, NORMAL};
use crate::spatial3d::geom::geo_area::{GeoArea, OVERLAPS};
use crate::spatial3d::geom::geo_circle_factory::GeoCircleFactory;
use crate::spatial3d::geom::geo_distance::GeoDistance;
use crate::spatial3d::geom::geo_outside_distance::GeoOutsideDistance;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::lat_lon_bounds::LatLonBounds;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::SPHERE;
use crate::test_framework::f64_equals;
use std::f64::consts::PI;
use std::sync::Arc;

/// Test membership, distances and bounds for circles on a planet.
#[allow(dead_code)] // for quick search
struct TestGeoCircle;

/// Internal distance is infinite outside the circle and zero at its center.
#[test]
fn test_circle_distance() -> Result<()> {
  let c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.0, -0.5, 0.1)?;
  let mut gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert!(f64_equals(
    f64::INFINITY,
    c.compute_distance(&ARC, &gp)?,
    0.0
  ));
  assert!(f64_equals(
    f64::INFINITY,
    c.compute_distance(&NORMAL, &gp)?,
    0.0
  ));
  assert!(f64_equals(
    f64::INFINITY,
    c.compute_distance(&NORMAL, &gp)?,
    0.0
  ));
  gp = GeoPoint::new(&SPHERE, 0.0, -0.5)?;
  assert!(f64_equals(0.0, c.compute_distance(&ARC, &gp)?, 0.000001));
  assert!(f64_equals(0.0, c.compute_distance(&NORMAL, &gp)?, 0.000001));
  assert!(f64_equals(0.0, c.compute_distance(&NORMAL, &gp)?, 0.000001));
  gp = GeoPoint::new(&SPHERE, 0.05, -0.5)?;
  assert!(f64_equals(0.05, c.compute_distance(&ARC, &gp)?, 0.000001));
  assert!(f64_equals(
    0.049995,
    c.compute_distance(&LINEAR, &gp)?,
    0.000001
  ));
  assert!(f64_equals(
    0.049979,
    c.compute_distance(&NORMAL, &gp)?,
    0.000001
  ));
  Ok(())
}

/// A radius of π covers the sphere without any longitude or latitude bound.
#[test]
fn test_circle_full_world() -> Result<()> {
  let c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.0, -0.5, PI)?;
  let mut gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, -0.55)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, -0.45)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, PI * 0.5, 0.0)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, PI)?;
  assert!(c.is_within_vector(&gp)?);
  let mut b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(b.check_no_longitude_bound());
  assert!(b.check_no_top_latitude_bound());
  assert!(b.check_no_bottom_latitude_bound());
  Ok(())
}

/// Test three outside distances and membership on both sides of the center.
#[test]
fn test_circle_point_within() -> Result<()> {
  let c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.0, -0.5, 0.1)?;
  let mut gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  assert!(f64_equals(
    0.4,
    c.compute_outside_distance(&ARC, &gp)?,
    1e-12
  ));
  assert!(f64_equals(
    0.12,
    c.compute_outside_distance(&NORMAL, &gp)?,
    0.01
  ));
  assert!(f64_equals(
    0.4,
    c.compute_outside_distance(&LINEAR, &gp)?,
    0.01
  ));
  gp = GeoPoint::new(&SPHERE, 0.0, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, -0.55)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, -0.45)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, PI * 0.5, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, PI)?;
  assert!(!c.is_within_vector(&gp)?);
  Ok(())
}

/// Check BKD cell relationships and circle bounds. Pending GeoAreaFactory.makeGeoArea with XYZ bounds.
#[test]
fn test_circle_bounds() {}

/// Check the enclosing solid near the date line. Pending XYZSolidFactory.makeXYZSolid.
#[test]
fn test_bounds_failure_case_1() {}

/// Check that the enclosing solid contains a point in the circle. Pending XYZSolidFactory.makeXYZSolid.
#[test]
fn test_bounds_failure_case_2() {}

/// Two circles whose radii are just below π both cover the whole sphere.
#[test]
fn test_whole_world() -> Result<()> {
  let circle1 =
    GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.0, 0.0, 3.1415926535897913)?;
  let circle2 =
    GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), PI * 0.5, PI, 3.141592653589792)?;
  assert!(circle1.get_relationship(&circle2)? == OVERLAPS);
  Ok(())
}
