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
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::{SPHERE, WGS84};
use crate::spatial3d::geom::vector::Vector;
use crate::test_framework::f64_equals;

/// Tests plane and vector identity, interpolation and points at a given arc distance.
#[allow(dead_code)] // for quick search
struct TestPlane;

/// Translating a plane changes its position. Scaling all four coefficients
/// together leaves the set of points on the plane unchanged.
#[test]
fn test_identical_planes() -> Result<()> {
  let p = GeoPoint::new(&SPHERE, 0.123, -0.456)?;
  let plane1 = Plane::from_vector(&p, 0.0);
  let plane2 = Plane::from_vector(&p, 0.0);
  assert!(plane1.is_numerically_identical(&plane2));
  let plane3 = Plane::from_vector(&p, 0.1);
  assert!(!plane1.is_numerically_identical(&plane3));
  let v1 = Vector::new(0.1, -0.732, 0.9);
  let constant = 0.432;
  let v2 = Vector::new(v1.x * constant, v1.y * constant, v1.z * constant);
  let p1 = Plane::from_vector(&v1, 0.2);
  let p2 = Plane::from_vector(&v2, 0.2 * constant);
  assert!(p1.is_numerically_identical(&p2));
  Ok(())
}

/// Equal vectors are numerically identical. Reversing a unit vector preserves
/// its axis but changes its direction.
#[test]
fn test_identical_vector() {
  let v1 = Vector::new(1.0, 0.0, 0.0);
  let v2 = Vector::new(1.0, 0.0, 0.0);
  let v3 = Vector::new(-1.0, 0.0, 0.0);
  assert!(v1.is_numerically_identical(&v2));
  assert!(!v1.is_numerically_identical(&v3));
}

/// Interpolation must keep all three samples on the plane, even when its
/// normal is supplied at its original length.
#[test]
fn test_interpolation() -> Result<()> {
  // Keep the original Cartesian endpoints to exercise the same rounding in the rotations.
  let start = GeoPoint::from_xyz(
    0.35168818443386646,
    -0.19637966197066342,
    0.9152870857244183,
  );
  let end = GeoPoint::from_xyz(0.5003343189532654, 0.522128543226148, 0.6906861469771293);

  // The recorded edge had side -1 and was external. Only its plane equation
  // matters when interpolating the quarter, half and three-quarter points.
  let p = Plane::new(
    -0.6135342247741855,
    0.21504338363863665,
    0.28188192383666794,
    0.0,
  );

  let points = p.interpolate(&SPHERE, &start, &end, &[0.25, 0.50, 0.75])?;

  for point in points {
    assert!(p.evaluate_is_zero(&point));
  }
  Ok(())
}

/// Both directions around a WGS84 section must give a point on the plane
/// and the ellipsoid at the requested arc distance from the starting point.
#[test]
fn test_find_arc_points() -> Result<()> {
  // Choose two positions on the ellipsoid.
  let p1 = GeoPoint::new(&WGS84, 0.123, -0.456)?;
  let p2 = GeoPoint::new(&WGS84, -0.368, 0.888)?;
  // The two positions and the origin determine the section.
  let plane = Plane::from_points(&p1, &p2)?;
  // With no membership constraints, both candidates should survive.
  let new_points = plane.find_arc_distance_points(&WGS84, 0.20, &p1, Plane::NO_BOUNDS)?;
  assert!(new_points.len() == 2);
  assert!(plane.evaluate_is_zero(&new_points[0]));
  assert!(plane.evaluate_is_zero(&new_points[1]));
  assert!(WGS84.point_on_surface(&new_points[0]));
  assert!(WGS84.point_on_surface(&new_points[1]));
  assert!(f64_equals(0.20, p1.arc_distance(&new_points[0]), 1e-6));
  assert!(f64_equals(0.20, p1.arc_distance(&new_points[1]), 1e-6));
  Ok(())
}
