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
use crate::core::geo::xy_circle::XYCircle;
use crate::core::util::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::test_framework::core::geo::ShapeTestUtil;
use crate::test_framework::core::util::lucene_test_case::random;
#[allow(dead_code)] // for quick search
struct TestXYCircle;

/// Rejects NaN coordinates.
#[test]
fn test_nan() {
  let err = XYCircle::new(f32::NAN, 45.23, 35.5);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  if let Err(e) = err {
    assert!(e.to_string().contains("invalid value NaN"));
  }

  let err = XYCircle::new(43.5, f32::NAN, 35.5);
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
fn test_positive_inf() {
  let err = XYCircle::new(f32::INFINITY, 45.23, 35.5);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  if let Err(e) = err {
    assert!(e.to_string().contains("invalid value Inf"));
  }

  let err = XYCircle::new(43.5, f32::INFINITY, 35.5);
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
fn test_negative_inf() {
  let err = XYCircle::new(f32::NEG_INFINITY, 45.23, 35.5);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  if let Err(e) = err {
    assert!(e.to_string().contains("invalid value -Inf"));
  }

  let err = XYCircle::new(43.5, f32::NEG_INFINITY, 35.5);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  if let Err(e) = err {
    assert!(e.to_string().contains("invalid value -Inf"), "{e}");
  }
}

/// Rejects a negative radius.
#[test]
fn test_negative_radius() {
  let err = XYCircle::new(43.5, 45.23, -1000.0);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  if let Err(e) = err {
    assert!(
      e.to_string()
        .contains("radius must be bigger than 0, got -1000.0"),
      "{e}"
    );
  }
}

/// Rejects an infinite radius.
#[test]
fn test_infinite_radius() {
  let err = XYCircle::new(43.5, 45.23, f32::INFINITY);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  if let Err(e) = err {
    assert!(
      e.to_string()
        .contains("radius must be finite, got Infinity"),
      "{e}"
    );
  }
}

/// Checks equality and matching hashes for a copy. When the second random
/// sample differs, this test also expects its hash to differ.
#[test]
fn test_equals_and_hash_code() -> Result<()> {
  let mut rng = random();
  let circle = ShapeTestUtil::next_circle(&mut rng)?;
  let copy = XYCircle::new(circle.get_x(), circle.get_y(), circle.get_radius())?;
  assert_eq!(circle, copy);

  assert_eq!(
    CoreHelper::calculate_hash(&circle),
    CoreHelper::calculate_hash(&copy)
  );

  let other_circle = ShapeTestUtil::next_circle(&mut rng)?;
  if !CoreHelper::compare_f32(circle.get_x(), other_circle.get_x()).is_eq()
    || !CoreHelper::compare_f32(circle.get_y(), other_circle.get_y()).is_eq()
    || !CoreHelper::compare_f32(circle.get_radius(), other_circle.get_radius()).is_eq()
  {
    assert_ne!(circle, other_circle);
    assert_ne!(
      CoreHelper::calculate_hash(&circle),
      CoreHelper::calculate_hash(&other_circle)
    );
  } else {
    assert_eq!(circle, other_circle);
    assert_eq!(
      CoreHelper::calculate_hash(&circle),
      CoreHelper::calculate_hash(&other_circle)
    );
  }

  Ok(())
}
