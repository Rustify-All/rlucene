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
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::geo_bbox_factory::GeoBBoxFactory;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::lat_lon_bounds::LatLonBounds;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::test_framework::f64_equals;
use std::sync::{Arc, LazyLock};

/// Test basic geometry on a non-spherical planet.
#[allow(dead_code)] // for quick search
struct TestGeoModel;

static SCALED_MODEL: LazyLock<Arc<PlanetModel>> =
  LazyLock::new(|| Arc::new(PlanetModel::new(1.2, 1.5).expect("valid scaled model")));

/// Check polar and non-polar circle bounds on the scaled model. Pending GeoStandardCircle.
#[test]
fn test_basic_circle() {}

/// Check membership on each side of a rectangle and recover its latitude and longitude bounds.
#[test]
fn test_basic_rectangle() -> Result<()> {
  let bbox = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SCALED_MODEL), 1.0, 0.0, 0.0, 1.0)?;
  let inside_point = GeoPoint::new(&SCALED_MODEL, 0.5, 0.5)?;
  assert!(bbox.is_within_vector(&inside_point)?);
  let top_outside_point = GeoPoint::new(&SCALED_MODEL, 1.01, 0.5)?;
  assert!(!bbox.is_within_vector(&top_outside_point)?);
  let bottom_outside_point = GeoPoint::new(&SCALED_MODEL, -0.01, 0.5)?;
  assert!(!bbox.is_within_vector(&bottom_outside_point)?);
  let left_outside_point = GeoPoint::new(&SCALED_MODEL, 0.5, -0.01)?;
  assert!(!bbox.is_within_vector(&left_outside_point)?);
  let right_outside_point = GeoPoint::new(&SCALED_MODEL, 0.5, 1.01)?;
  assert!(!bbox.is_within_vector(&right_outside_point)?);
  let mut bounds = LatLonBounds::new();
  bbox.get_bounds(&mut bounds)?;
  assert!(!bounds.check_no_longitude_bound());
  assert!(!bounds.check_no_top_latitude_bound());
  assert!(!bounds.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    1.0,
    bounds.get_max_latitude().expect("maximum latitude"),
    0.00001
  ));
  assert!(f64_equals(
    0.0,
    bounds.get_min_latitude().expect("minimum latitude"),
    0.00001
  ));
  assert!(f64_equals(
    1.0,
    bounds.get_right_longitude().expect("right longitude"),
    0.00001
  ));
  assert!(f64_equals(
    0.0,
    bounds.get_left_longitude().expect("left longitude"),
    0.00001
  ));
  Ok(())
}
