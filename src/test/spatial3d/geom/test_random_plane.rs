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
use crate::core::util::number::format_java_float;
use crate::spatial3d::geom::geo_polygon_factory::GeoPolygonFactory;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::sided_plane::SidedPlane;
use crate::spatial3d::geom::vector::Vector;
use crate::test::spatial3d::random_geo_3d_shape_generator::{
  random_geo_point, random_planet_model,
};
use crate::test_framework::core::util::lucene_test_case::random;
use rand::RngExt;
use std::f64::consts::PI;

/// Random tests for the accuracy of planes defined by nearly coincident points.
#[allow(dead_code)] // for quick search
struct TestRandomPlane;

/// Keep the first point fixed for each repetition and vary the short arc to the second.
#[test]
fn test_plane_accuracy() -> Result<()> {
  let mut random = random();
  for _ in 0..10 {
    let planet_model = random_planet_model(&mut random)?;
    let point1 = random_geo_point(&mut random, &planet_model)?;
    for _ in 0..1000 {
      let dist = random.random::<f64>() * Vector::MINIMUM_ANGULAR_RESOLUTION
        + Vector::MINIMUM_ANGULAR_RESOLUTION;
      let bearing = random.random::<f64>() * 2.0 * PI;
      let point2 = planet_model.surface_point_on_bearing(&point1, dist, bearing)?;
      let check = random_geo_point(&mut random, &planet_model)?;
      if !point1.is_numerically_identical(&point2) {
        let plane = SidedPlane::new(&check, &point1, &point2)?;
        let msg = format!(
          "{} point 1: {point1}, point 2: {point2} , check: {check}",
          format_java_float(dist)
        );
        assert!(plane.is_within_vector(&check)?, "{msg}");
        assert!(plane.is_within_vector(&point2)?, "{msg}");
        assert!(plane.is_within_vector(&point1)?, "{msg}");
      } else {
        panic!("numerically identical");
      }
    }
  }
  Ok(())
}

/// Choose the second point over a wide arc and the third close to the first.
/// All three defining points must lie on the accepted side within the tolerance.
#[test]
fn test_plane_three_points_accuracy() -> Result<()> {
  let mut random = random();
  for _ in 0..10 {
    let planet_model = random_planet_model(&mut random)?;
    for _ in 0..1000 {
      let point1 = random_geo_point(&mut random, &planet_model)?;
      let mut dist = random.random::<f64>() * PI - Vector::MINIMUM_ANGULAR_RESOLUTION;
      let mut bearing = random.random::<f64>() * 2.0 * PI;
      let point2 = planet_model.surface_point_on_bearing(&point1, dist, bearing)?;
      dist = random.random::<f64>() * Vector::MINIMUM_ANGULAR_RESOLUTION
        + Vector::MINIMUM_ANGULAR_RESOLUTION;
      bearing = random.random::<f64>() * 2.0 * PI;
      let point3 = planet_model.surface_point_on_bearing(&point1, dist, bearing)?;
      let check = random_geo_point(&mut random, &planet_model)?;
      let plane =
        SidedPlane::construct_normalized_three_point_sided_plane(&check, &point1, &point2, &point3);
      let msg = format!(
        "{planet_model} point 1: {point1}, point 2: {point2}, point 3: {point3} , check: {check}"
      );
      let Some(plane) = plane else {
        panic!("{msg}");
      };
      // The check point chooses the side. Only the three defining points are tested here.
      // The test does not require the following additional assertion.
      // assert!(plane.is_within_vector(&check)?, "{} {msg}", plane.evaluate(&check));
      let point1_msg = format!("{} {msg}", format_java_float(plane.evaluate(&point1)));
      assert!(plane.is_within_vector(&point1)?, "{point1_msg}");
      let point2_msg = format!("{} {msg}", format_java_float(plane.evaluate(&point2)));
      assert!(plane.is_within_vector(&point2)?, "{point2_msg}");
      let point3_msg = format!("{} {msg}", format_java_float(plane.evaluate(&point3)));
      assert!(plane.is_within_vector(&point3)?, "{point3_msg}");
    }
  }
  Ok(())
}

/// Construct a polygon from three nearby points.
#[test]
fn test_polygon_accuracy() -> Result<()> {
  let mut random = random();
  for _ in 0..10 {
    let planet_model = random_planet_model(&mut random)?;
    let point1 = random_geo_point(&mut random, &planet_model)?;
    for _ in 0..1000 {
      let dist = random.random::<f64>() * 1e-6 + Vector::MINIMUM_ANGULAR_RESOLUTION;
      let point2 = planet_model.surface_point_on_bearing(&point1, dist, 0.)?;
      let point3 = planet_model.surface_point_on_bearing(&point1, dist, 0.5 * PI)?;
      let points = vec![point1.clone(), point2, point3];
      GeoPolygonFactory::make_geo_polygon(planet_model.clone(), points)?;
    }
  }
  Ok(())
}
