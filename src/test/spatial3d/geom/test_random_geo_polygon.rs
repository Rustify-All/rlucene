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
use crate::core::util::numeric_utils::NumericUtils;
use crate::spatial3d::geom::distance_style::ARC;
use crate::spatial3d::geom::geo_complex_polygon::GeoComplexPolygon;
use crate::spatial3d::geom::geo_composite_polygon::GeoCompositePolygon;
use crate::spatial3d::geom::geo_outside_distance::GeoOutsideDistance;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_polygon_factory::{GeoPolygonFactory, PolygonDescription};
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::{PlanetModel, SPHERE};
use crate::spatial3d::geom::standard_objects::GeoPolygonEnum;
use crate::spatial3d::geom::vector::Vector;
use crate::test::spatial3d::random_geo_3d_shape_generator::{
  order_points, random_geo_point, random_planet_model,
};
use crate::test_framework::core::util::lucene_test_case::random;
use rand::{Rng, RngExt};
use std::f64::consts::PI;
use std::fmt::Write;
use std::sync::Arc;

/// Random tests for polygons.
#[allow(dead_code)] // for quick search
struct TestRandomGeoPolygon;

/// A very short edge and two longer edges with nearly equal initial bearings.
#[test]
fn test_random_lucene8157() -> Result<()> {
  let mut random = random();
  let planet_model = random_planet_model(&mut random)?;
  let start_point = random_geo_point(&mut random, &planet_model)?;
  let d = random.random::<f64>();
  let distance_small = d * 1e-9 + Vector::MINIMUM_ANGULAR_RESOLUTION;
  let distance_big = d * 1e-7 + Vector::MINIMUM_ANGULAR_RESOLUTION;
  let bearing = random.random::<f64>() * PI;
  let point1 =
    planet_model.surface_point_on_bearing(&start_point, distance_small, bearing * 1.001)?;
  let point2 = planet_model.surface_point_on_bearing(&start_point, distance_big, bearing)?;
  let point3 =
    planet_model.surface_point_on_bearing(&start_point, distance_big, bearing - 0.5 * PI)?;
  let points = vec![start_point, point1, point2, point3];
  let polygon = GeoPolygonFactory::make_geo_polygon(planet_model, points.clone())
    .unwrap_or_else(|_| panic!("{points:?}"));
  assert!(polygon.is_some());
  Ok(())
}

#[test]
fn test_lucene8157() -> Result<()> {
  let point1 = GeoPoint::new(&SPHERE, 0.281855362988772, -0.7816673189809037)?;
  let point2 = GeoPoint::new(&SPHERE, 0.28185536309057774, -0.7816673188511931)?;
  let point3 = GeoPoint::new(&SPHERE, 0.28186535556824205, -0.7816546103463846)?;
  let point4 = GeoPoint::new(&SPHERE, 0.28186757010406716, -0.7816777221140381)?;
  let points = vec![point1, point2, point3, point4];
  GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points.clone())
    .unwrap_or_else(|_| panic!("{points:?}"));
  Ok(())
}

#[test]
fn test_coplanarity_tile_polygon() -> Result<()> {
  // POLYGON((-90.55764 -0.34907,-90.55751 -0.34868,-90.55777 -0.34842,-90.55815
  // -0.34766,-90.55943 -0.34842,-90.55918 -0.34842,-90.55764 -0.34907))
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.34907),
      Geo3DUtil::from_degrees(-90.55764),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.34868),
      Geo3DUtil::from_degrees(-90.55751),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.34842),
      Geo3DUtil::from_degrees(-90.55777),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.34766),
      Geo3DUtil::from_degrees(-90.55815),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.34842),
      Geo3DUtil::from_degrees(-90.55943),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.34842),
      Geo3DUtil::from_degrees(-90.55918),
    )?,
  ];
  let Some(GeoPolygonEnum::GeoCompositePolygon(polygon)) =
    GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points)?
  else {
    panic!("Expected a composite polygon");
  };
  assert_eq!(polygon.size(), 3);
  Ok(())
}

/// Compares two implementations on large polygons with biased coordinates.
#[test]
fn test_compare_big_polygons() -> Result<()> {
  test_compare_polygons(PI)
}

/// Compares two implementations on small polygons with biased coordinates.
#[test]
fn test_compare_small_polygons() -> Result<()> {
  test_compare_polygons(1e-4 * PI)
}

fn test_compare_polygons(limit_distance: f64) -> Result<()> {
  let mut random = random();
  let planet_model = random_planet_model(&mut random)?;
  // Create vertices within a maximum distance of a reference point.
  let reference_point = if random.random::<bool>() {
    get_biased_point(&mut random, &planet_model)?
  } else {
    random_geo_point(&mut random, &planet_model)?
  };
  let n = random.random_range(0..4) + 4;
  let (ordered_points, polygon, large_polygon) = loop {
    let mut points = Vec::with_capacity(n);
    let mut max_distance = random.random::<f64>() * limit_distance;
    // Distances that are too small may prevent polygon construction.
    while max_distance < 1e-7 {
      max_distance = random.random::<f64>() * limit_distance;
    }
    for _ in 0..n {
      loop {
        let distance = BiasedNumbers::random_double_between(&mut random, 0.0, max_distance);
        let bearing = random.random::<f64>() * 2.0 * PI;
        let p = planet_model.surface_point_on_bearing(&reference_point, distance, bearing)?;
        if !contains(&p, &points) {
          if points.len() > 1
            && Plane::are_points_coplanar(&points[points.len() - 1], &points[points.len() - 2], &p)?
          {
            continue;
          }
          points.push(p);
          break;
        }
      }
    }
    // Order points to avoid crossing edges.
    let mut ordered_points = order_points(&points);
    if random.random::<bool>() && random.random::<bool>() {
      ordered_points.reverse();
    }
    let polygon_description = PolygonDescription::new(ordered_points);
    let polygon = GeoPolygonFactory::make_geo_polygon_from_description(
      Arc::clone(&planet_model),
      &polygon_description,
    )
    .unwrap_or_else(|error| {
      panic!(
        "Polygon failed to build with an exception:\n{points:?}\nWKT:{}{error}",
        get_wkt(&polygon_description.points)
      )
    })
    .unwrap_or_else(|| {
      panic!(
        "Polygon failed to build:\n{points:?}\nWKT:{}",
        get_wkt(&polygon_description.points)
      )
    });
    let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
      Arc::clone(&planet_model),
      std::slice::from_ref(&polygon_description),
    )
    .unwrap_or_else(|error| {
      panic!(
        "Large polygon failed to build with an exception:\n{points:?}\nWKT:{}{error}",
        get_wkt(&polygon_description.points)
      )
    });
    // Retry if the regular factory fell back to the same complex representation.
    if let GeoPolygonEnum::GeoCompositePolygon(polygon) = polygon {
      break (polygon_description.points, polygon, large_polygon);
    }
  };
  // Constructed center-of-mass points can be misleading. Compare surface samples.
  for _ in 0..100000 {
    let point = if random.random::<bool>() {
      get_biased_point(&mut random, &planet_model)?
    } else {
      random_geo_point(&mut random, &planet_model)?
    };
    check_point(&polygon, &large_polygon, &point, &ordered_points)?;
  }
  Ok(())
}

fn check_point(
  polygon: &GeoCompositePolygon,
  large_polygon: &GeoComplexPolygon,
  point: &GeoPoint,
  ordered_points: &[GeoPoint],
) -> Result<()> {
  let within1 = polygon.is_within_vector(point)?;
  let within2 = large_polygon.is_within_vector(point)?;
  let mut buffer = String::new();
  if within1 != within2 {
    // Bounding planes make the two representations slightly different near edges.
    // Exclude disagreements only if both outside distances are zero.
    let d1 = polygon.compute_outside_distance(&ARC, point)?;
    let d2 = large_polygon.compute_outside_distance(&ARC, point)?;
    if d1 == 0.0 && d2 == 0.0 {
      return Ok(());
    }
    buffer = format!(
      "\nStandard polygon: {polygon}\n\nLarge polygon: {large_polygon}\n\nPoint: {point}\n\nWKT: {}\nWKT: POINT({} {})\nnormal polygon: {within1}\nlarge polygon: {within2}\n",
      get_wkt(ordered_points),
      Geo3DUtil::to_degrees(point.get_longitude()),
      Geo3DUtil::to_degrees(point.get_latitude())
    );
  }
  assert!(within1 == within2, "{buffer}");
  Ok(())
}

fn get_biased_point<R: Rng + ?Sized>(
  random: &mut R,
  planet_model: &PlanetModel,
) -> Result<GeoPoint> {
  let mut lat = BiasedNumbers::random_double_between(random, 0.0, PI / 2.0);
  if random.random::<bool>() {
    lat = -lat;
  }
  let mut lon = BiasedNumbers::random_double_between(random, 0.0, PI);
  if random.random::<bool>() {
    lon = -lon;
  }
  GeoPoint::new(planet_model, lat, lon)
}

fn get_wkt(points: &[GeoPoint]) -> String {
  let mut buffer = String::from("POLYGON((");
  for point in points {
    write!(
      buffer,
      "{} {},",
      Geo3DUtil::to_degrees(point.get_longitude()),
      Geo3DUtil::to_degrees(point.get_latitude())
    )
    .unwrap();
  }
  writeln!(
    buffer,
    "{} {}))",
    Geo3DUtil::to_degrees(points[0].get_longitude()),
    Geo3DUtil::to_degrees(points[0].get_latitude())
  )
  .unwrap();
  buffer
}

fn contains(p: &GeoPoint, points: &[GeoPoint]) -> bool {
  points.iter().any(|point| point.is_numerically_identical(p))
}

/// Double-valued sampler from the randomized testing fixture. Bias the inputs
/// toward range ends, tiny values and their adjacent representations.
struct BiasedNumbers;

impl BiasedNumbers {
  const EVIL_RANGE_LEFT: i32 = 1;
  const EVIL_RANGE_RIGHT: i32 = 1;
  const EVIL_VERY_CLOSE_RANGE_ENDS: i32 = 20;
  const EVIL_ZERO_OR_NEAR: i32 = 5;
  const EVIL_SIMPLE_PROPORTION: i32 = 10;
  const EVIL_RANDOM_REPRESENTATION_BITS: i32 = 10;

  fn random_double_between<R: Rng + ?Sized>(random: &mut R, mut min: f64, mut max: f64) -> f64 {
    assert!(max >= min, "max must be >= min: {min}, {max}");
    assert!(!min.is_nan() && !max.is_nan());

    let has_zero = min <= 0.0 && max >= 0.0;
    let mut pick = random.random_range(
      0..Self::EVIL_RANGE_LEFT
        + Self::EVIL_RANGE_RIGHT
        + Self::EVIL_VERY_CLOSE_RANGE_ENDS
        + if has_zero { Self::EVIL_ZERO_OR_NEAR } else { 0 }
        + Self::EVIL_SIMPLE_PROPORTION
        + Self::EVIL_RANDOM_REPRESENTATION_BITS,
    );

    // Exact range ends
    pick -= Self::EVIL_RANGE_LEFT;
    if pick < 0 || min == max {
      return min;
    }
    pick -= Self::EVIL_RANGE_RIGHT;
    if pick < 0 {
      return max;
    }

    // If we're dealing with infinities, adjust them to discrete values.
    assert!(min != max);
    if min.is_infinite() {
      min = min.next_up();
    }
    if max.is_infinite() {
      max = max.next_down();
    }

    // Numbers a few floating point representation steps (ulps) away from range ends.
    pick -= Self::EVIL_VERY_CLOSE_RANGE_ENDS;
    if pick < 0 {
      if random.random::<bool>() {
        return Self::fuzz_up(random, min, max);
      } else {
        return Self::fuzz_down(random, max, min);
      }
    }

    // Zero or near-zero values, if within the range.
    if has_zero {
      pick -= Self::EVIL_ZERO_OR_NEAR;
      if pick < 0 {
        return match random.random_range(0..4) {
          0 => 0.0,
          1 => -0.0,
          2 => Self::fuzz_down(random, 0.0, min),
          3 => Self::fuzz_up(random, 0.0, max),
          _ => unreachable!(),
        };
      }
    }

    // Simple proportional selection.
    pick -= Self::EVIL_SIMPLE_PROPORTION;
    if pick < 0 {
      return min + (max - min) * random.random::<f64>();
    }

    // Random representation space selection overselects tiny values, if allowed.
    pick -= Self::EVIL_RANDOM_REPRESENTATION_BITS;
    if pick < 0 {
      let from = NumericUtils::double_to_sortable_long(min);
      let to = NumericUtils::double_to_sortable_long(max);
      return NumericUtils::sortable_long_to_double(random.random_range(from..=to));
    }
    unreachable!()
  }

  fn fuzz_down<R: Rng + ?Sized>(random: &mut R, mut v: f64, min: f64) -> f64 {
    assert!(v >= min);
    let mut steps = random.random_range(1..=10);
    while steps > 0 && v > min {
      v = v.next_down();
      steps -= 1;
    }
    v
  }

  fn fuzz_up<R: Rng + ?Sized>(random: &mut R, mut v: f64, max: f64) -> f64 {
    assert!(v <= max);
    let mut steps = random.random_range(1..=10);
    while steps > 0 && v < max {
      v = v.next_up();
      steps -= 1;
    }
    v
  }
}
