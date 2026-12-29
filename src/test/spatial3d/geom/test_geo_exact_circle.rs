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
use crate::core::util::number::format_java_float;
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::geo_area::{DISJOINT, GeoArea, OVERLAPS};
use crate::spatial3d::geom::geo_bbox_factory::GeoBBoxFactory;
use crate::spatial3d::geom::geo_circle::GeoCircleEnum;
use crate::spatial3d::geom::geo_circle_factory::GeoCircleFactory;
use crate::spatial3d::geom::geo_exact_circle::GeoExactCircle;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::geo_sizeable::GeoSizeable;
use crate::spatial3d::geom::lat_lon_bounds::LatLonBounds;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::{PlanetModel, SPHERE, WGS84};
use crate::spatial3d::geom::standard_objects::GeoAreaShapeEnum;
use crate::spatial3d::geom::vector::Vector;
use crate::test::spatial3d::random_geo_3d_shape_generator::{
  EXACT_CIRCLE, random_geo_area_shape, random_geo_point, random_planet_model,
};
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::f64_equals;
use rand::RngExt;
use std::f64::consts::PI;
use std::sync::Arc;

/// Tests for GeoExactCircle.
#[allow(dead_code)] // for quick search
struct TestGeoExactCircle;

/// Construct a variety of circles to see how many actual planes are involved.
#[test]
fn test_exact_circle() -> Result<()> {
  // Vary the latitude to exercise the plane construction. Check containment at the equator and the
  // north pole.
  let c = GeoExactCircle::new(Arc::clone(&WGS84), 0.0, 0.0, 0.1, 1e-6)?;
  let mut gp = GeoPoint::new(&WGS84, 0.0, 0.2)?;
  assert!(!c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&WGS84, 0.0, 0.0)?;
  assert!(c.is_within_vector(&gp)?);

  GeoExactCircle::new(Arc::clone(&WGS84), 0.1, 0.0, 0.1, 1e-6)?;
  GeoExactCircle::new(Arc::clone(&WGS84), 0.2, 0.0, 0.1, 1e-6)?;
  GeoExactCircle::new(Arc::clone(&WGS84), 0.3, 0.0, 0.1, 1e-6)?;
  GeoExactCircle::new(Arc::clone(&WGS84), 0.4, 0.0, 0.1, 1e-6)?;

  let c = GeoExactCircle::new(Arc::clone(&WGS84), PI * 0.5, 0.0, 0.1, 1e-6)?;
  gp = GeoPoint::new(&WGS84, PI * 0.5 - 0.2, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&WGS84, PI * 0.5, 0.0)?;
  assert!(c.is_within_vector(&gp)?);
  Ok(())
}

/// Scaling both axes equally leaves angular distances and destination coordinates unchanged.
#[test]
fn test_surface_point_on_bearing_scale() -> Result<()> {
  let p1 = &WGS84;
  let p2 = PlanetModel::new(0.5 * WGS84.xy_scaling, 0.5 * WGS84.z_scaling)?;
  let point1_p1 = GeoPoint::new(p1, 0.0, 0.0)?;
  let point2_p1 = GeoPoint::new(p1, 1.0, 1.0)?;
  let point1_p2 = GeoPoint::new(&p2, point1_p1.get_latitude(), point1_p1.get_longitude())?;
  let point2_p2 = GeoPoint::new(&p2, point2_p1.get_latitude(), point2_p1.get_longitude())?;

  let dist = 0.2 * PI;
  let bearing = 0.2 * PI;

  let new1 = p1.surface_point_on_bearing(&point2_p1, dist, bearing)?;
  let new2 = p2.surface_point_on_bearing(&point2_p2, dist, bearing)?;

  assert!(f64_equals(new1.get_latitude(), new2.get_latitude(), 1e-12));
  assert!(f64_equals(
    new1.get_longitude(),
    new2.get_longitude(),
    1e-12
  ));
  // This holds if surface distance is always measured in radians.
  let d1 = p1.surface_distance(&point1_p1, &point2_p1);
  let d2 = p2.surface_distance(&point1_p2, &point2_p2);
  assert!(f64_equals(d1, d2, 1e-12));
  Ok(())
}

/// Check the four cardinal bearings from a random point on WGS84.
#[test]
fn random_point_bearing_wgs84_test() -> Result<()> {
  let mut random = random();
  for _ in 0..100 {
    let planet_model = &WGS84;
    let center = random_geo_point(&mut random, planet_model)?;
    let radius = random.random::<f64>() * PI;
    check_bearing_point(planet_model, &center, radius, 0.0)?;
    check_bearing_point(planet_model, &center, radius, 0.5 * PI)?;
    check_bearing_point(planet_model, &center, radius, PI)?;
    check_bearing_point(planet_model, &center, radius, 1.5 * PI)?;
  }
  Ok(())
}

/// Check the four cardinal bearings on randomly scaled planet models.
#[test]
fn random_point_bearing_cardinal_test() -> Result<()> {
  let mut random = random();
  for _ in 0..100 {
    // Surface distance calculations start failing to converge when
    // the absolute scaled flattening exceeds 0.4.
    let planet_model = loop {
      let ab = random.random::<f64>() * 2.0;
      let c = random.random::<f64>() * 2.0;
      let model = if random.random::<bool>() {
        PlanetModel::new(ab, c)?
      } else {
        PlanetModel::new(c, ab)?
      };
      if model.scaled_flattening.abs() > 0.4 {
        continue;
      }
      break model;
    };
    let center = random_geo_point(&mut random, &planet_model)?;
    let radius = random.random::<f64>() * 0.9 * planet_model.minimum_pole_distance;
    check_bearing_point(&planet_model, &center, radius, 0.0)?;
    check_bearing_point(&planet_model, &center, radius, 0.5 * PI)?;
    check_bearing_point(&planet_model, &center, radius, PI)?;
    check_bearing_point(&planet_model, &center, radius, 1.5 * PI)?;
  }
  Ok(())
}

/// The surface distance to the destination must not exceed the requested radius
/// by as much as the minimum angular resolution.
fn check_bearing_point(
  planet_model: &PlanetModel,
  center: &GeoPoint,
  radius: f64,
  bearing_angle: f64,
) -> Result<()> {
  let point = planet_model.surface_point_on_bearing(center, radius, bearing_angle)?;
  let surface_distance = planet_model.surface_distance(center, &point);
  let msg = format!(
    "{planet_model} {} {}",
    format_java_float(surface_distance - radius),
    format_java_float(radius)
  );
  assert!(
    surface_distance - radius < Vector::MINIMUM_ANGULAR_RESOLUTION,
    "{msg}"
  );
  Ok(())
}

/// Compare the bounds with the four cardinal points of a circle centered on the equator.
#[test]
fn test_exact_circle_bounds() -> Result<()> {
  let center = GeoPoint::new(&WGS84, 0.0, 0.0)?;
  // Use the points at the four cardinal bearings as reference bounds for the exact circle.
  let north_point = WGS84.surface_point_on_bearing(&center, 1.0, 0.0)?;
  let south_point = WGS84.surface_point_on_bearing(&center, 1.0, PI)?;
  let east_point = WGS84.surface_point_on_bearing(&center, 1.0, PI * 0.5)?;
  let west_point = WGS84.surface_point_on_bearing(&center, 1.0, PI * 1.5)?;

  let circle = GeoCircleFactory::make_exact_geo_circle(Arc::clone(&WGS84), 0.0, 0.0, 1.0, 1e-6)?;
  let mut bounds = LatLonBounds::new();
  circle.get_bounds(&mut bounds)?;
  assert!(f64_equals(
    north_point.get_latitude(),
    bounds.get_max_latitude().expect("maximum latitude"),
    1e-2
  ));
  assert!(f64_equals(
    south_point.get_latitude(),
    bounds.get_min_latitude().expect("minimum latitude"),
    1e-2
  ));
  assert!(f64_equals(
    west_point.get_longitude(),
    bounds.get_left_longitude().expect("left longitude"),
    1e-2
  ));
  assert!(f64_equals(
    east_point.get_longitude(),
    bounds.get_right_longitude().expect("right longitude"),
    1e-2
  ));
  Ok(())
}

/// Check a large valid circle before trying a radius beyond the WGS84 limit.
#[test]
fn exact_circle_large_test() -> Result<()> {
  // Construction should succeed.
  GeoCircleFactory::make_exact_geo_circle(
    Arc::new(PlanetModel::new(0.99, 1.05)?),
    0.25 * PI,
    0.0,
    0.35 * PI,
    1e-12,
  )?;
  // Construction should return an error.
  let error =
    GeoCircleFactory::make_exact_geo_circle(Arc::clone(&WGS84), 0.25 * PI, 0.0, 0.9996 * PI, 1e-12)
      .unwrap_err();
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}

/// Reject a circle near the north pole that does not fit on WGS84.
#[test]
fn test_exact_circle_does_not_fit() {
  let error = GeoCircleFactory::make_exact_geo_circle(
    Arc::clone(&WGS84),
    1.5633796542562415,
    -1.0387149580695152,
    3.1409865861032844,
    1e-12,
  )
  .unwrap_err();
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
}

/// A near-world circle must contain the south pole.
#[test]
#[allow(clippy::approx_constant)]
fn test_big_circle_in_sphere() -> Result<()> {
  // On a sphere, a radius close to π can produce circle slices larger than
  // half a hemisphere. Divide the circle into at least four slices.
  let circle1 = GeoCircleFactory::make_exact_geo_circle(
    Arc::clone(&SPHERE),
    1.1306735252307394,
    -0.7374283438171261,
    3.1415760537549234,
    4.816939220262406E-12,
  )?;
  let point = GeoPoint::new(&SPHERE, -1.5707963267948966, 0.0)?;
  assert!(circle1.is_within_vector(&point)?);
  Ok(())
}

/// LUCENE-8054 exposed problems with nearby edges of exact circles.
/// Generate concentric circles with slightly different radii.
#[test]
fn test_random_lucene_8054() -> Result<()> {
  let mut random = random();
  for _ in 0..100 {
    let planet_model = random_planet_model(&mut random)?;
    let circle1 = match random_geo_area_shape(&mut random, EXACT_CIRCLE, &planet_model)? {
      GeoAreaShapeEnum::GeoDegeneratePoint(point) => GeoCircleEnum::GeoDegeneratePoint(point),
      GeoAreaShapeEnum::GeoStandardCircle(circle) => GeoCircleEnum::GeoStandardCircle(circle),
      GeoAreaShapeEnum::GeoExactCircle(circle) => GeoCircleEnum::GeoExactCircle(circle),
      _ => panic!("expected a circle"),
    };
    // Shrink the radius by a random fraction of up to one percent.
    let radius = circle1.get_radius() * (1.0 - 0.01 * random.random::<f64>());
    // Circle with the same center and new radius.
    let circle2 = GeoCircleFactory::make_exact_geo_circle(
      planet_model,
      circle1.get_center().get_latitude(),
      circle1.get_center().get_longitude(),
      radius,
      1e-5,
    )?;
    let b = format!("circle1: {circle1}\ncircle2: {circle2}");
    // It cannot be disjoint, same center!
    assert!(circle1.get_relationship(&circle2)? != DISJOINT, "{b}");
  }
  Ok(())
}

/// The centers are closer than the radius, so these circles cannot be disjoint.
#[test]
fn test_lucene_8054() -> Result<()> {
  let circle1 = GeoCircleFactory::make_exact_geo_circle(
    Arc::clone(&WGS84),
    -1.0394053553992673,
    -1.9037325881389144,
    1.1546166170607672,
    4.231100485201301E-4,
  )?;
  let circle2 = GeoCircleFactory::make_exact_geo_circle(
    Arc::clone(&WGS84),
    -1.3165961602008989,
    -1.887137823746273,
    1.432516663588956,
    3.172052880854355E-4,
  )?;
  let rel = circle1.get_relationship(&circle2)?;
  assert!(rel != DISJOINT);
  Ok(())
}

/// A circle can overlap a bounding box without containing its center.
#[test]
fn test_lucene_8056() -> Result<()> {
  let circle = GeoCircleFactory::make_exact_geo_circle(
    Arc::clone(&WGS84),
    0.647941905154693,
    0.8542472362428436,
    0.8917883700569315,
    1.2173787103955335E-8,
  )?;
  let bbox = GeoBBoxFactory::make_geo_bbox(
    Arc::clone(&WGS84),
    0.5890486225480862,
    0.4908738521234052,
    1.9634954084936207,
    2.159844949342983,
  )?;
  // The center is outside the shape.
  assert!(!circle.is_within_vector(bbox.get_center())?);
  // The edge point is inside the shape.
  assert!(circle.is_within_vector(&bbox.get_edge_points()[0])?);
  // The shapes should intersect.
  assert!(bbox.get_relationship(&circle)? == OVERLAPS);
  Ok(())
}

/// Regression case for concentric circles with nearby edges.
#[test]
fn test_exact_circle_lucene_8054() -> Result<()> {
  // Failing pair of exact circles on WGS84. First circle
  // {planetmodel=PlanetModel.WGS84, center=[lat=-1.2097332228999564,
  // lon=0.749061883738567([X=0.25823775418663625, Y=0.2401212674846636, Z=-0.9338185278804293])],
  //  radius=0.20785254459485322(11.909073566339822), accuracy=6.710701666727661E-9}
  // Second circle {planetmodel=PlanetModel.WGS84,
  // center=[lat=-1.2097332228999564, lon=0.749061883738567([X=0.25823775418663625,
  // Y=0.2401212674846636, Z=-0.9338185278804293])],
  // radius=0.20701584142315682(11.861134005896407), accuracy=1.0E-5}
  let c1 = GeoExactCircle::new(
    Arc::clone(&WGS84),
    -1.2097332228999564,
    0.749061883738567,
    0.20785254459485322,
    6.710701666727661E-9,
  )?;
  let c2 = GeoExactCircle::new(
    Arc::clone(&WGS84),
    -1.2097332228999564,
    0.749061883738567,
    0.20701584142315682,
    1.0E-5,
  )?;
  assert!(c1.get_relationship(&c2)? != DISJOINT, "cannot be disjoint");
  Ok(())
}

/// Circle planes are convex.
#[test]
fn test_lucene_8065() -> Result<()> {
  // Check that the convex plane approximation preserves the overlap between these circles.
  let circle1 = GeoCircleFactory::make_exact_geo_circle(
    Arc::clone(&WGS84),
    0.03186456479560385,
    -2.2254294002683617,
    1.5702573535090856,
    8.184299676008562E-6,
  )?;
  let circle2 = GeoCircleFactory::make_exact_geo_circle(
    Arc::clone(&WGS84),
    0.03186456479560385,
    -2.2254294002683617,
    1.5698163157923914,
    1.0E-5,
  )?;
  assert!(circle1.get_relationship(&circle2)? != DISJOINT);
  Ok(())
}

/// Reject an invalid exact circle on a strongly flattened planet.
#[test]
fn test_lucene_8080() -> Result<()> {
  let planet_model = Arc::new(PlanetModel::new(1.6304230055804751, 1.0199671157571204)?);
  let error = GeoCircleFactory::make_exact_geo_circle(
    planet_model,
    0.8853814403571284,
    0.9784990176851283,
    0.9071033527030907,
    1e-11,
  )
  .unwrap_err();
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}
