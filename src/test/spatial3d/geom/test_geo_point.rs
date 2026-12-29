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
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::planet_model::{PlanetModel, SPHERE, WGS84};
use crate::test_framework::core::util::lucene_test_case::{at_least, random};
use crate::test_framework::f64_equals;
use rand::RngExt;
use std::f64::consts::PI;

/// Test basic GeoPoint functionality.
#[allow(dead_code)] // for quick search
struct TestGeoPoint;

const DEGREES_TO_RADIANS: f64 = PI / 180.0;

/// Check both poles explicitly before sampling directions on the sphere and WGS84.
#[test]
fn test_conversion() -> Result<()> {
  test_point_round_trip(&SPHERE, 90.0 * DEGREES_TO_RADIANS, 0.0, 1e-6)?;
  test_point_round_trip(&SPHERE, -90.0 * DEGREES_TO_RADIANS, 0.0, 1e-6)?;
  test_point_round_trip(&WGS84, 90.0 * DEGREES_TO_RADIANS, 0.0, 1e-6)?;
  test_point_round_trip(&WGS84, -90.0 * DEGREES_TO_RADIANS, 0.0, 1e-6)?;

  let mut random = random();
  let times = at_least(&mut random, 100);
  for _ in 0..times {
    let p_lat = (f64::from(random.random::<f32>()) * 180.0 - 90.0) * DEGREES_TO_RADIANS;
    let p_lon = (f64::from(random.random::<f32>()) * 360.0 - 180.0) * DEGREES_TO_RADIANS;
    // Allow a tolerance of 1e-6 for rounding in the square root during the round trip.
    test_point_round_trip(&SPHERE, p_lat, p_lon, 1e-6)?;
    test_point_round_trip(&WGS84, p_lat, p_lon, 1e-6)?;
  }
  Ok(())
}

/// Measure the angular error after converting through Cartesian coordinates.
fn test_point_round_trip(
  planet_model: &PlanetModel,
  p_lat: f64,
  p_lon: f64,
  epsilon: f64,
) -> Result<()> {
  let p1 = GeoPoint::new(planet_model, p_lat, p_lon)?;
  // In order to force the reverse conversion, we have to construct a geopoint from just x,y,z
  let p2 = GeoPoint::from_xyz(p1.x, p1.y, p1.z);
  // Construct the final point using get_latitude() and get_longitude().
  let p3 = GeoPoint::new(planet_model, p2.get_latitude(), p2.get_longitude())?;
  let dist = p1.arc_distance(&p3);
  assert!(f64_equals(0.0, dist, epsilon));
  Ok(())
}

/// Compare spherical arc and surface distances, then check known WGS84 distances.
#[test]
fn test_surface_distance() -> Result<()> {
  let mut random = random();
  let times = at_least(&mut random, 100);
  for _ in 0..times {
    let p1_lat = (f64::from(random.random::<f32>()) * 180.0 - 90.0) * DEGREES_TO_RADIANS;
    let p1_lon = (f64::from(random.random::<f32>()) * 360.0 - 180.0) * DEGREES_TO_RADIANS;
    let p2_lat = (f64::from(random.random::<f32>()) * 180.0 - 90.0) * DEGREES_TO_RADIANS;
    let p2_lon = (f64::from(random.random::<f32>()) * 360.0 - 180.0) * DEGREES_TO_RADIANS;
    let p1 = GeoPoint::new(&SPHERE, p1_lat, p1_lon)?;
    let p2 = GeoPoint::new(&SPHERE, p2_lat, p2_lon)?;
    let arc_distance = p1.arc_distance(&p2);
    // Compute ellipsoid distance. It should agree for a sphere.
    let surface_distance = SPHERE.surface_distance(&p1, &p2);
    assert!(f64_equals(arc_distance, surface_distance, 1e-6));
  }

  // Now try some WGS84 points (taken randomly and compared against a known-good implementation)
  assert!(f64_equals(
    1.1444648695765323,
    WGS84.surface_distance(
      &GeoPoint::new(&WGS84, 0.038203808753702884, -0.6701260455506466)?,
      &GeoPoint::new(&WGS84, -0.8453720422675458, 0.1737353153814496)?,
    ),
    1e-6,
  ));
  assert!(f64_equals(
    1.4345148695890722,
    WGS84.surface_distance(
      &GeoPoint::new(&WGS84, 0.5220926323378574, 0.6758041581907408)?,
      &GeoPoint::new(&WGS84, -0.8453720422675458, 0.1737353153814496)?,
    ),
    1e-6,
  ));
  assert!(f64_equals(
    2.32418144616446,
    WGS84.surface_distance(
      &GeoPoint::new(&WGS84, 0.09541335760967473, 1.2091829760623236)?,
      &GeoPoint::new(&WGS84, -0.8501591797459979, -2.3044806381627594)?,
    ),
    1e-6,
  ));
  assert!(f64_equals(
    2.018421047005435,
    WGS84.surface_distance(
      &GeoPoint::new(&WGS84, 0.3402853531962009, -0.43544195327249957)?,
      &GeoPoint::new(&WGS84, -0.8501591797459979, -2.3044806381627594)?,
    ),
    1e-6,
  ));
  Ok(())
}

/// The two arcs through a defined midpoint must add up to the original arc.
#[test]
fn test_bisection() -> Result<()> {
  let mut random = random();
  let times = at_least(&mut random, 100);
  for _ in 0..times {
    let p1_lat = (f64::from(random.random::<f32>()) * 180.0 - 90.0) * DEGREES_TO_RADIANS;
    let p1_lon = (f64::from(random.random::<f32>()) * 360.0 - 180.0) * DEGREES_TO_RADIANS;
    let p2_lat = (f64::from(random.random::<f32>()) * 180.0 - 90.0) * DEGREES_TO_RADIANS;
    let p2_lon = (f64::from(random.random::<f32>()) * 360.0 - 180.0) * DEGREES_TO_RADIANS;
    let p1 = GeoPoint::new(&WGS84, p1_lat, p1_lon)?;
    let p2 = GeoPoint::new(&WGS84, p2_lat, p2_lon)?;
    let p_mid = WGS84.bisection(&p1, &p2);
    if let Some(p_mid) = p_mid {
      let arc_distance = p1.arc_distance(&p2);
      let sum = p_mid.arc_distance(&p1) + p_mid.arc_distance(&p2);
      assert!(f64_equals(arc_distance, sum, 1e-6));
    }
  }
  Ok(())
}

/// Out-of-range angles in radians must fail during construction.
#[test]
fn test_bad_lat_lon() {
  let error = GeoPoint::new(&SPHERE, 50.0, 32.2).unwrap_err();
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
}
