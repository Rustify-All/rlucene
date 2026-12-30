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
use crate::core::geo::xy_polygon::XYPolygon;
use crate::core::util::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::test_framework::core::geo::ShapeTestUtil;
use crate::test_framework::core::util::lucene_test_case::random;
#[allow(dead_code)] // for quick search
struct TestXYPolygon;

// The polygon constructor requires an x vector, so the null-array case is ignored.
#[test]
#[ignore = "Java-only: Rust coordinate vectors cannot be null"]
fn test_polygon_null_poly_lats() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// The polygon constructor requires a y vector, so the null-array case is ignored.
#[test]
#[ignore = "Java-only: Rust coordinate vectors cannot be null"]
fn test_polygon_null_poly_lons() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

/// Even a closed ring needs at least four points, including the repeated endpoint.
#[test]
fn test_polygon_line() {
  let err = XYPolygon::new(vec![18.0, 18.0, 18.0], vec![-66.0, -65.0, -66.0], vec![]);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  if let Err(e) = err {
    assert!(e.to_string().contains("at least 4 polygon points required"));
  }
}

/// Rejects coordinate vectors of different lengths.
#[test]
fn test_polygon_bogus() {
  let err = XYPolygon::new(
    vec![18.0, 18.0, 19.0, 19.0],
    vec![-66.0, -65.0, -65.0, -66.0, -66.0],
    vec![],
  );
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  if let Err(e) = err {
    assert!(e.to_string().contains("must be equal length"));
  }
}

/// Rejects a polygon whose last vertex does not close the ring.
#[test]
fn test_polygon_not_closed() {
  let err = XYPolygon::new(
    vec![18.0, 18.0, 19.0, 19.0, 19.0],
    vec![-66.0, -65.0, -65.0, -66.0, -67.0],
    vec![],
  );
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  if let Err(e) = err {
    assert!(e.to_string().contains("it must close itself"), "{e}");
  }
}

/// Rejects NaN coordinates.
#[test]
fn test_polygon_nan() {
  let err = XYPolygon::new(
    vec![18.0, 18.0, 19.0, f32::NAN, 18.0],
    vec![-66.0, -65.0, -65.0, -66.0, -66.0],
    vec![],
  );
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  if let Err(e) = err {
    assert!(e.to_string().contains("invalid value NaN"), "{e}");
  }
}

/// Rejects positive infinite coordinates.
#[test]
fn test_polygon_positive_infinite() {
  let err = XYPolygon::new(
    vec![18.0, 18.0, 19.0, 19.0, 18.0],
    vec![-66.0, f32::INFINITY, -65.0, -66.0, -66.0],
    vec![],
  );
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  if let Err(e) = err {
    assert!(e.to_string().contains("invalid value Inf"), "{e}");
  }
}

/// Rejects negative infinite coordinates.
#[test]
fn test_polygon_negative_infinite() {
  let err = XYPolygon::new(
    vec![18.0, 18.0, 19.0, 19.0, 18.0],
    vec![-66.0, -65.0, -65.0, f32::NEG_INFINITY, -66.0],
    vec![],
  );
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  if let Err(e) = err {
    assert!(e.to_string().contains("invalid value -Inf"), "{e}");
  }
}

/// Checks equality and matching hashes for a copy. When the second random
/// sample differs, this test also expects its hash to differ.
#[test]
fn test_equals_and_hash_code() -> Result<()> {
  let mut rng = random();
  let polygon = ShapeTestUtil::next_polygon(&mut rng)?;
  let copy = XYPolygon::new(
    polygon.get_poly_x().to_vec(),
    polygon.get_poly_y().to_vec(),
    polygon.get_holes().to_vec(),
  )?;
  assert_eq!(polygon, copy);

  assert_eq!(
    CoreHelper::calculate_hash(&polygon),
    CoreHelper::calculate_hash(&copy)
  );

  let other_polygon = ShapeTestUtil::next_polygon(&mut rng)?;
  if !CoreHelper::array_equals_f32(polygon.get_poly_x(), other_polygon.get_poly_x())
    || !CoreHelper::array_equals_f32(polygon.get_poly_y(), other_polygon.get_poly_y())
    || polygon.get_holes() != other_polygon.get_holes()
  {
    assert_ne!(polygon, other_polygon);
    assert_ne!(
      CoreHelper::calculate_hash(&polygon),
      CoreHelper::calculate_hash(&other_polygon)
    );
  } else {
    assert_eq!(polygon, other_polygon);
    assert_eq!(
      CoreHelper::calculate_hash(&polygon),
      CoreHelper::calculate_hash(&other_polygon)
    );
  }

  Ok(())
}
