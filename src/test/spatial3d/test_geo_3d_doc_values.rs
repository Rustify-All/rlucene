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
use crate::spatial3d::geo_3d_util::Geo3DUtil;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::planet_model::{CLARKE_1866, WGS84};
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::test_util::TestUtil;
use crate::test_framework::f64_equals;
use rand::{Rng, RngExt};

/// Test the Cartesian coordinates packed into Geo3D doc values.
#[allow(dead_code)] // for quick search
struct TestGeo3DDocValues;

/// Exercise fixed locations followed by a random sample across the globe.
#[test]
fn test_basic() -> Result<()> {
  let mut random = random();
  check_point_encoding(&mut random, 0.0, 0.0)?;
  check_point_encoding(&mut random, 45.0, 72.0)?;
  check_point_encoding(&mut random, -45.0, -100.0)?;
  let test_amt = TestUtil::next_int(&mut random, 1000, 2000);
  for _ in 0..test_amt {
    let latitude = random.random::<f64>() * 180.0 - 90.0;
    let longitude = random.random::<f64>() * 360.0 - 180.0;
    check_point_encoding(&mut random, latitude, longitude)?;
  }
  Ok(())
}

/// Re-encoding the decoded point must preserve all three coordinates.
fn check_point_encoding<R: Rng + ?Sized>(
  random: &mut R,
  latitude: f64,
  longitude: f64,
) -> Result<()> {
  let planet_model = [&WGS84, &CLARKE_1866][random.random_range(0..2)];
  let point = GeoPoint::new(
    planet_model,
    Geo3DUtil::from_degrees(latitude),
    Geo3DUtil::from_degrees(longitude),
  )?;
  let mut point_value = planet_model.get_doc_value_encoder().encode_point(&point)?;
  let x = planet_model
    .get_doc_value_encoder()
    .decode_x_value(point_value);
  let y = planet_model
    .get_doc_value_encoder()
    .decode_y_value(point_value);
  let z = planet_model
    .get_doc_value_encoder()
    .decode_z_value(point_value);
  let point_r = GeoPoint::from_xyz(x, y, z);
  // Check stability.
  point_value = planet_model
    .get_doc_value_encoder()
    .encode_point_xyz(x, y, z)?;
  assert!(f64_equals(
    x,
    planet_model
      .get_doc_value_encoder()
      .decode_x_value(point_value),
    0.0
  ));
  assert!(f64_equals(
    y,
    planet_model
      .get_doc_value_encoder()
      .decode_y_value(point_value),
    0.0
  ));
  assert!(f64_equals(
    z,
    planet_model
      .get_doc_value_encoder()
      .decode_z_value(point_value),
    0.0
  ));
  // Check that the decoded point remains close to the original.
  assert!(f64_equals(0.0, point.arc_distance(&point_r), 0.02));
  Ok(())
}
