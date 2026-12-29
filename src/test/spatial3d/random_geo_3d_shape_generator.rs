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
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_circle::GeoCircleEnum;
use crate::spatial3d::geom::geo_circle_factory::GeoCircleFactory;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::{PlanetModel, SPHERE, WGS84};
use crate::spatial3d::geom::standard_objects::GeoAreaShapeEnum;
use crate::test_framework::core::util::lucene_test_case::random_from_seed;
use rand::rngs::StdRng;
use rand::{Rng, RngExt};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Arc;
/// Utilities for generating random Geo3D shapes. Each constraint pairs a shape with
/// the relationship a candidate must have to it. The generators implemented here
/// sample points and exact circles on the supported planet models.
#[allow(dead_code)] // for quick search
struct RandomGeo3dShapeGenerator;

/// Maximum attempts to build a shape satisfying one set of constraints.
const MAX_SHAPE_ITERATIONS: usize = 20;
/// Maximum attempts to find a point satisfying one set of constraints.
const MAX_POINT_ITERATIONS: usize = 1000;

/// The supported shape code selects an exact circle with a random surface radius and accuracy.
pub(super) const EXACT_CIRCLE: i32 = 11;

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

/// Finds a point on `planet_model` satisfying all the supplied `constraints`.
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

/// Generates an area of type `shape_type` on `planet_model`, retrying with fresh
/// constraints until successful. The supported type is [`EXACT_CIRCLE`].
pub(super) fn random_geo_area_shape<R: Rng + ?Sized>(
  context: &mut R,
  shape_type: i32,
  planet_model: &Arc<PlanetModel>,
) -> Result<GeoAreaShapeEnum> {
  loop {
    if let Some(shape) = random_geo_area_shape_with_constraints(
      context,
      shape_type,
      planet_model,
      &Constraints::default(),
    )? {
      return Ok(shape);
    }
  }
}

/// Generates an area of type `shape_type` on `planet_model` subject to `constraints`.
/// Returns `None` when no such area is found within the attempt limit.
fn random_geo_area_shape_with_constraints<R: Rng + ?Sized>(
  context: &mut R,
  shape_type: i32,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoAreaShapeEnum>> {
  random_geo_shape_with_constraints(context, shape_type, planet_model, constraints)
}

/// Generates the requested `shape_type` on `planet_model` subject to `constraints`.
/// Returns `None` if construction fails within the attempt limit and an error for
/// an unsupported shape code.
fn random_geo_shape_with_constraints<R: Rng + ?Sized>(
  context: &mut R,
  shape_type: i32,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoAreaShapeEnum>> {
  match shape_type {
    EXACT_CIRCLE => Ok(exact_circle(context, planet_model, constraints)?.map(Into::into)),
    _ => Err(LuceneError::illegal_state("Unexpected shape type")),
  }
}

/// Generates a random exact circle on `planet_model` satisfying `constraints`.
/// Returns `None` when all attempts fail.
/// Try a new center, radius and accuracy if a circle cannot be constructed or
/// fails a required relationship. Only illegal arguments are retried.
fn exact_circle<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoCircleEnum>> {
  let mut iterations = 0;
  while iterations < MAX_SHAPE_ITERATIONS {
    iterations += 1;
    let Some(center) = random_geo_point_with_constraints(context, planet_model, constraints)?
    else {
      continue;
    };
    let radius = random_cutoff_angle(context);
    let pow: i32 = random(context).random_range(0..10) + 3;
    let accuracy = random(context).random::<f64>() * 10.0_f64.powi(-pow);
    let candidate = GeoCircleFactory::make_exact_geo_circle(
      Arc::clone(planet_model),
      center.get_latitude(),
      center.get_longitude(),
      radius,
      accuracy,
    )
    .and_then(|circle| {
      if !constraints.valid(Some(&circle))? {
        return Ok(None);
      }
      Ok(Some(circle))
    });
    match candidate {
      Ok(None) => continue,
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      result => return result,
    }
  }
  Ok(None)
}

/// Sample a cutoff angle in radians from zero up to π.
fn random_cutoff_angle<R: Rng + ?Sized>(context: &mut R) -> f64 {
  context.random::<f64>() * PI
}

/// Each area constrains the relationship of the shape being generated.
#[derive(Default)]
struct Constraints {
  relationships: HashMap<GeoAreaShapeEnum, i32>,
}

impl Constraints {
  /// A candidate must exist and satisfy the relationship with each constraining area.
  fn valid<S: GeoShape>(&self, shape: Option<&S>) -> Result<bool> {
    let Some(shape) = shape else {
      return Ok(false);
    };
    for (constraint, &relationship) in &self.relationships {
      if constraint.get_relationship(shape)? != relationship {
        return Ok(false);
      }
    }
    Ok(true)
  }

  /// Rejects a candidate as soon as it violates any point constraint.
  fn is_within(&self, point: &GeoPoint) -> Result<bool> {
    for (shape, &relationship) in &self.relationships {
      if !self.valid_point(point, shape, relationship)? {
        return Ok(false);
      }
    }
    Ok(true)
  }

  /// Returns whether `point` satisfies one constraint, given by `shape` and
  /// `relationship`, while constructing a candidate.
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
