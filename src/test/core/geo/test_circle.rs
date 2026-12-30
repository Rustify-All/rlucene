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
use crate::core::geo::circle::Circle;
use crate::core::util::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::test_framework::core::geo::geo_test_util::GeoTestUtil;
use crate::test_framework::core::util::lucene_test_case::random;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
#[allow(dead_code)] // for quick search
struct TestCircle;
/// Rejects a center outside the legal latitude range.
#[test]
fn test_invalid_lat() {
  let err = Circle::new(134.14, 45.23, 1000.0);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  let err = err.unwrap_err();
  assert!(
    err
      .to_string()
      .contains("invalid latitude 134.14; must be between -90.0 and 90.0")
  );
}

/// Rejects a center outside the legal longitude range.
#[test]
fn test_invalid_lon() {
  let err = Circle::new(43.5, 180.5, 1000.0);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  let err = err.unwrap_err();
  assert!(
    err
      .to_string()
      .contains("invalid longitude 180.5; must be between -180.0 and 180.0")
  );
}

/// Rejects a negative radius.
#[test]
fn test_negative_radius() {
  let err = Circle::new(43.5, 45.23, -1000.0);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  let err = err.unwrap_err();
  assert!(
    err
      .to_string()
      .contains("radiusMeters: '-1000.0' is invalid")
  );
}

/// Rejects an infinite radius.
#[test]
fn test_infinite_radius() {
  let err = Circle::new(43.5, 45.23, f64::INFINITY);
  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  let err = err.unwrap_err();
  assert!(
    err
      .to_string()
      .contains("radiusMeters: 'Infinity' is invalid")
  );
}

/// Checks equality and matching hashes for a copy. When the second random
/// sample differs, this test also expects its hash to differ.
#[test]
fn test_equals_and_hash_code() -> Result<()> {
  let mut rng = random();
  let circle = GeoTestUtil::next_circle(&mut rng)?;
  let copy = Circle::new(circle.get_lat(), circle.get_lon(), circle.get_radius())?;
  assert_eq!(circle, copy);

  let mut h1 = DefaultHasher::new();
  circle.hash(&mut h1);
  let mut h2 = DefaultHasher::new();
  copy.hash(&mut h2);
  assert_eq!(h1.finish(), h2.finish());

  let other_circle = GeoTestUtil::next_circle(&mut rng)?;
  if !CoreHelper::compare_f64(circle.get_lon(), other_circle.get_lon()).is_eq()
    || !CoreHelper::compare_f64(circle.get_lat(), other_circle.get_lat()).is_eq()
    || !CoreHelper::compare_f64(circle.get_radius(), other_circle.get_radius()).is_eq()
  {
    assert_ne!(circle, other_circle);

    let mut h1 = DefaultHasher::new();
    circle.hash(&mut h1);
    let mut h2 = DefaultHasher::new();
    other_circle.hash(&mut h2);
    assert_ne!(h1.finish(), h2.finish());
  } else {
    assert_eq!(circle, other_circle);

    let mut h1 = DefaultHasher::new();
    circle.hash(&mut h1);
    let mut h2 = DefaultHasher::new();
    other_circle.hash(&mut h2);
    assert_eq!(h1.finish(), h2.finish());
  }

  Ok(())
}
