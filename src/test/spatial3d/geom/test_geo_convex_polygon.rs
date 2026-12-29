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
use crate::spatial3d::geom::geo_convex_polygon::GeoConvexPolygon;
use crate::spatial3d::geom::geo_outside_distance::GeoOutsideDistance;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::lat_lon_bounds::LatLonBounds;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::SPHERE;
use crate::test_framework::f64_equals;
use std::f64::consts::PI;
use std::sync::Arc;

/// Tests incremental convex polygons, their bounds and distances.
#[allow(dead_code)]
struct TestGeoConvexPolygon;

/// Check interior and exterior points, then compare three outside distances.
#[test]
fn test_polygon_point_within() -> Result<()> {
  let mut c = GeoConvexPolygon::from_start(Arc::clone(&SPHERE), -0.1, -0.5)?;
  c.add_point(0.0, -0.6, false)?;
  c.add_point(0.1, -0.5, false)?;
  c.add_point(0.0, -0.4, false)?;
  let c = c.done(false)?;
  // Sample points inside the ring.
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.55)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.45)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, -0.05, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.05, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  // Check nearby points outside the ring.
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.65)?;
  assert!(!c.is_within_vector(&gp)?);
  assert!(f64_equals(
    0.05,
    c.compute_outside_distance(&ARC, &gp)?,
    1e-12
  ));
  assert!(f64_equals(
    0.05,
    c.compute_outside_distance(&NORMAL, &gp)?,
    1e-3
  ));
  assert!(f64_equals(
    0.05,
    c.compute_outside_distance(&LINEAR, &gp)?,
    1e-3
  ));
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.35)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, -0.15, -0.5)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.15, -0.5)?;
  assert!(!c.is_within_vector(&gp)?);
  // Check more distant points.
  let gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, PI * 0.5, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, PI)?;
  assert!(!c.is_within_vector(&gp)?);
  Ok(())
}

/// Check the latitude and longitude limits of an incrementally built ring.
#[test]
fn test_polygon_bounds() -> Result<()> {
  let mut c = GeoConvexPolygon::from_start(Arc::clone(&SPHERE), -0.1, -0.5)?;
  c.add_point(0.0, -0.6, false)?;
  c.add_point(0.1, -0.5, false)?;
  c.add_point(0.0, -0.4, false)?;
  let c = c.done(false)?;
  let mut b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(-0.6, b.get_left_longitude().unwrap(), 0.000001));
  assert!(f64_equals(-0.4, b.get_right_longitude().unwrap(), 0.000001));
  assert!(f64_equals(-0.1, b.get_min_latitude().unwrap(), 0.000001));
  assert!(f64_equals(0.1, b.get_max_latitude().unwrap(), 0.000001));
  Ok(())
}
