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
use crate::core::geo::component2d::Component2D;
use crate::core::geo::geometry::Geometry;
use crate::core::geo::xy_rectangle::XYRectangle;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::number::format_java_float;
use crate::test_framework::core::geo::ShapeTestUtil;
use crate::test_framework::core::util::lucene_test_case::{at_least, random};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;
#[allow(dead_code)] // for quick search
struct TestXYRectangle;

// Both axes have active Rust tests for inverted bounds. Check the reported
// values as well as the error kind.
#[test]
fn test_invalid_min_max_x() {
  let err = XYRectangle::new(5.0, 4.0, 3.0, 4.0);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  assert!(err.unwrap_err().to_string().contains("5.0 > 4.0"));
}

#[test]
fn test_invalid_min_max_y() {
  let err = XYRectangle::new(4.0, 5.0, 5.0, 4.0);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  assert!(err.unwrap_err().to_string().contains("5.0 > 4.0"));
}

/// Rejects NaN in each of the four bounds.
#[test]
fn test_nan() {
  let err = XYRectangle::new(f32::NAN, 4.0, 3.0, 4.0);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  assert!(err.unwrap_err().to_string().contains("invalid value NaN"));

  let err = XYRectangle::new(3.0, f32::NAN, 3.0, 4.0);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  assert!(err.unwrap_err().to_string().contains("invalid value NaN"));

  let err = XYRectangle::new(3.0, 4.0, f32::NAN, 4.0);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  assert!(err.unwrap_err().to_string().contains("invalid value NaN"));

  let err = XYRectangle::new(3.0, 4.0, 3.0, f32::NAN);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  assert!(err.unwrap_err().to_string().contains("invalid value NaN"));
}

/// Rejects positive infinity as either upper bound.
#[test]
fn test_positive_inf() {
  let err = XYRectangle::new(3.0, f32::INFINITY, 3.0, 4.0);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  assert!(err.unwrap_err().to_string().contains("invalid value Inf"));

  let err = XYRectangle::new(3.0, 4.0, 3.0, f32::INFINITY);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  assert!(err.unwrap_err().to_string().contains("invalid value Inf"));
}

/// Rejects negative infinity as either lower bound.
#[test]
fn test_negative_inf() {
  let err = XYRectangle::new(f32::NEG_INFINITY, 4.0, 3.0, 4.0);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  assert!(err.unwrap_err().to_string().contains("invalid value -Inf"));

  let err = XYRectangle::new(3.0, 4.0, f32::NEG_INFINITY, 4.0);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  assert!(err.unwrap_err().to_string().contains("invalid value -Inf"));
}

/// Checks equality and matching hashes for a copy. When the second random
/// sample differs, this test also expects its hash to differ.
#[test]
fn test_equals_and_hash_code() -> Result<()> {
  let mut rng = random();
  let rectangle = ShapeTestUtil::next_box(&mut rng)?;
  let copy = XYRectangle::new(
    rectangle.min_x,
    rectangle.max_x,
    rectangle.min_y,
    rectangle.max_y,
  )?;

  assert_eq!(rectangle, copy);
  use std::hash::{Hash, Hasher};
  let mut h1 = std::collections::hash_map::DefaultHasher::new();
  rectangle.hash(&mut h1);
  let mut h2 = std::collections::hash_map::DefaultHasher::new();
  copy.hash(&mut h2);
  assert_eq!(h1.finish(), h2.finish());

  let other_rectangle = ShapeTestUtil::next_box(&mut rng)?;
  if !CoreHelper::compare_f32(rectangle.min_x, other_rectangle.min_x).is_eq()
    || !CoreHelper::compare_f32(rectangle.max_x, other_rectangle.max_x).is_eq()
    || !CoreHelper::compare_f32(rectangle.min_y, other_rectangle.min_y).is_eq()
    || !CoreHelper::compare_f32(rectangle.max_y, other_rectangle.max_y).is_eq()
  {
    assert_ne!(rectangle, other_rectangle);

    let mut h1 = std::collections::hash_map::DefaultHasher::new();
    rectangle.hash(&mut h1);
    let mut h2 = std::collections::hash_map::DefaultHasher::new();
    other_rectangle.hash(&mut h2);
    assert_ne!(h1.finish(), h2.finish());
  } else {
    assert_eq!(rectangle, other_rectangle);

    let mut h1 = std::collections::hash_map::DefaultHasher::new();
    rectangle.hash(&mut h1);
    let mut h2 = std::collections::hash_map::DefaultHasher::new();
    other_rectangle.hash(&mut h2);
    assert_eq!(h1.finish(), h2.finish());
  }

  Ok(())
}

/// Checks that points accepted by the 2D component of a circle’s bounding
/// rectangle also satisfy that rectangle’s inclusive coordinate bounds.
#[test]
fn test_random_circle_to_bbox() -> Result<()> {
  let mut rng = random();
  let iters = at_least(&mut rng, 100);

  for _iter in 0..iters {
    let center_x = ShapeTestUtil::next_float(&mut rng);
    let center_y = ShapeTestUtil::next_float(&mut rng);

    let radius = if rng.random_bool(0.5) {
      rng.random::<f32>() * TestUtil::next_int(&mut rng, 1, 100000) as f32
    } else {
      ShapeTestUtil::next_float(&mut rng).abs()
    };

    let bbox = XYRectangle::from_point_distance(center_x, center_y, radius)?;
    let component_2d = bbox.to_component2d()?;

    // Probe near (center_x + radius, center_y + radius) on both sides of each coordinate.
    let num_points_to_try = 1000;
    for _ in 0..num_points_to_try {
      let x = if rng.random_bool(0.5) {
        CoreHelper::min_f64(
          f32::MAX as f64,
          (center_x + radius) as f64 + rng.random::<f64>(),
        )
      } else {
        CoreHelper::max_f64(
          -f32::MAX as f64,
          (center_x + radius) as f64 - rng.random::<f64>(),
        )
      };

      let y = if rng.random_bool(0.5) {
        CoreHelper::min_f64(
          f32::MAX as f64,
          (center_y + radius) as f64 + rng.random::<f64>(),
        )
      } else {
        CoreHelper::max_f64(
          -f32::MAX as f64,
          (center_y + radius) as f64 - rng.random::<f64>(),
        )
      };

      // The component was created from the bounding rectangle itself.
      let cartesian_says = component_2d.contains(x, y);
      // Check the same point directly against all four inclusive bounds.
      let bbox_says = x >= bbox.min_x as f64
        && x <= bbox.max_x as f64
        && y >= bbox.min_y as f64
        && y <= bbox.max_y as f64;

      // Only a point accepted by the component but outside the explicit bounds
      // is a failure. This test does not compute the distance to the center.
      if cartesian_says && !bbox_says {
        println!(
          "  centerX={} centerY={} radius={}",
          format_java_float(center_x),
          format_java_float(center_y),
          format_java_float(radius)
        );
        println!(
          "  bbox: x={} to {} y={} to {}",
          format_java_float(bbox.min_x),
          format_java_float(bbox.max_x),
          format_java_float(bbox.min_y),
          format_java_float(bbox.max_y)
        );
        println!(
          "  point: x={} y={}",
          format_java_float(x),
          format_java_float(y)
        );
        panic!(
          "point was within the distance according to cartesian distance, but the bbox doesn't contain it"
        );
      }
    }
  }

  Ok(())
}
