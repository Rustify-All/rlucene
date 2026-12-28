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
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::{PlanetModel, SPHERE, WGS84};
use crate::spatial3d::geom::standard_objects::GeoAreaShapeEnum;
use crate::test_framework::core::util::lucene_test_case::random_from_seed;
use rand::rngs::StdRng;
use rand::{Rng, RngExt};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Arc;
#[allow(dead_code)] // for quick search
struct RandomGeo3dShapeGenerator;

/// Maximum attempts to find a point satisfying one set of constraints.
const MAX_POINT_ITERATIONS: usize = 1000;

/// Forks a private generator from the current test's random stream.
fn random<R: Rng + ?Sized>(context: &mut R) -> StdRng {
  random_from_seed(context.random::<u64>())
}

/// Selects one of the supported planet models, the unit sphere or WGS84.
pub(super) fn random_planet_model<R: Rng + ?Sized>(context: &mut R) -> Result<Arc<PlanetModel>> {
  let shape_type = random(context).random_range(0..2);
  match shape_type {
    0 => Ok(Arc::clone(&SPHERE)),
    1 => Ok(Arc::clone(&WGS84)),
    _ => Err(LuceneError::illegal_state("Unexpected planet model")),
  }
}

/// Starts a fresh set of constraints for an unrestricted sample.
fn get_empty_constraint() -> Constraints {
  Constraints {
    relationships: HashMap::new(),
  }
}

/// Samples a point on the selected planet, retrying until a point is available.
pub(super) fn random_geo_point<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &PlanetModel,
) -> Result<GeoPoint> {
  loop {
    if let Some(point) =
      random_geo_point_with_constraints(context, planet_model, &get_empty_constraint())?
    {
      return Ok(point);
    }
  }
}

/// Samples latitude and longitude magnitudes from the test stream and uses
/// a separate fork for each sign. Returns `None` when the attempt limit is reached.
fn random_geo_point_with_constraints<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &PlanetModel,
  constraints: &Constraints,
) -> Result<Option<GeoPoint>> {
  let mut iterations = 0;
  while iterations < MAX_POINT_ITERATIONS {
    let mut lat = context.random::<f64>() * PI / 2.0;
    if random(context).random::<bool>() {
      lat = -lat;
    }
    let mut lon = context.random::<f64>() * PI;
    if random(context).random::<bool>() {
      lon = -lon;
    }
    iterations += 1;
    let point = GeoPoint::new(planet_model, lat, lon)?;
    if constraints.is_within(&point)? {
      return Ok(Some(point));
    }
  }
  Ok(None)
}

/// Each area constrains the relationship of the shape being generated.
struct Constraints {
  relationships: HashMap<GeoAreaShapeEnum, i32>,
}

impl Constraints {
  /// Rejects a candidate as soon as it violates any point constraint.
  fn is_within(&self, point: &GeoPoint) -> Result<bool> {
    for (shape, &relationship) in &self.relationships {
      if !self.valid_point(point, shape, relationship)? {
        return Ok(false);
      }
    }
    Ok(true)
  }

  /// Tests one point while building a shape with the requested relationship.
  fn valid_point(
    &self,
    point: &GeoPoint,
    shape: &GeoAreaShapeEnum,
    relationship: i32,
  ) -> Result<bool> {
    // The first-component shortcut for GeoCompositeMembershipShape does not
    // apply here. Only area shapes can serve as keys in this constraint map.
    match relationship {
      DISJOINT => Ok(!shape.is_within_vector(point)?),
      OVERLAPS => Ok(true),
      CONTAINS => Ok(!shape.is_within_vector(point)?),
      WITHIN => shape.is_within_vector(point),
      _ => Ok(true),
    }
  }
}
