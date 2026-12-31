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
use crate::core::util::number::java_sin_cos;
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_bbox_factory::GeoBBoxFactory;
use crate::spatial3d::geom::geo_circle::GeoCircleEnum;
use crate::spatial3d::geom::geo_circle_factory::GeoCircleFactory;
use crate::spatial3d::geom::geo_complex_polygon::GeoComplexPolygon;
use crate::spatial3d::geom::geo_composite_area_shape::GeoCompositeAreaShape;
use crate::spatial3d::geom::geo_concave_polygon::GeoConcavePolygon;
use crate::spatial3d::geom::geo_convex_polygon::GeoConvexPolygon;
use crate::spatial3d::geom::geo_degenerate_point::GeoDegeneratePoint;
use crate::spatial3d::geom::geo_path_factory::GeoPathFactory;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_point_shape_factory::GeoPointShapeFactory;
use crate::spatial3d::geom::geo_polygon::GeoPolygon;
use crate::spatial3d::geom::geo_polygon_factory::{GeoPolygonFactory, PolygonDescription};
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::{PlanetModel, SPHERE, WGS84};
use crate::spatial3d::geom::standard_objects::{
  GeoAreaShapeEnum, GeoBBoxEnum, GeoPathEnum, GeoPolygonEnum,
};
use crate::test_framework::core::util::lucene_test_case::random_from_seed;
use rand::rngs::StdRng;
use rand::{Rng, RngExt};

use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Arc;

/// Generates random Geo3D shapes. Each constraint pairs a shape with the
/// relationship a candidate must have to it.
/// A polygon counts as concave here if it contains a pair of antipodal poles.
#[allow(dead_code)] // for quick search
struct RandomGeo3dShapeGenerator;

/// Maximum attempts to build a shape satisfying one set of constraints.
const MAX_SHAPE_ITERATIONS: usize = 20;
/// Maximum attempts to find a point satisfying one set of constraints.
const MAX_POINT_ITERATIONS: usize = 1000;

// Supported shapes.
pub(super) const CONVEX_POLYGON: i32 = 0;
pub(super) const CONVEX_POLYGON_WITH_HOLES: i32 = 1;
pub(super) const CONCAVE_POLYGON: i32 = 2;
pub(super) const CONCAVE_POLYGON_WITH_HOLES: i32 = 3;
pub(super) const COMPLEX_POLYGON: i32 = 4;
pub(super) const CIRCLE: i32 = 5;
pub(super) const RECTANGLE: i32 = 6;
pub(super) const PATH: i32 = 7;
pub(super) const COLLECTION: i32 = 8;
pub(super) const POINT: i32 = 9;
pub(super) const LINE: i32 = 10;
/// Selects an exact circle with a random surface radius and accuracy.
pub(super) const EXACT_CIRCLE: i32 = 11;

// Three-sided polygons used to build constraints.
pub(super) const CONVEX_SIMPLE_POLYGON: i32 = 500;
pub(super) const CONCAVE_SIMPLE_POLYGON: i32 = 501;

/// Forks a private generator from the current test's random stream.
fn random<R: Rng + ?Sized>(context: &mut R) -> StdRng {
  random_from_seed(context.random::<u64>())
}

/// Selects one of the supported planet models, the unit sphere or WGS84.
pub(in crate::test) fn random_planet_model<R: Rng + ?Sized>(
  context: &mut R,
) -> Result<Arc<PlanetModel>> {
  let shape_type = random(context).random_range(0..2);
  match shape_type {
    0 => Ok(Arc::clone(&SPHERE)),
    1 => Ok(Arc::clone(&WGS84)),
    _ => Err(LuceneError::illegal_state("Unexpected planet model")),
  }
}

/// Selects a code from all supported shapes.
pub(in crate::test) fn random_shape_type<R: Rng + ?Sized>(context: &mut R) -> i32 {
  random(context).random_range(0..12)
}

/// Selects a code from all supported area shapes.
pub(super) fn random_geo_area_shape_type<R: Rng + ?Sized>(context: &mut R) -> i32 {
  random(context).random_range(0..12)
}

/// Selects a shape code that is not classified as concave.
pub(super) fn random_convex_shape_type<R: Rng + ?Sized>(context: &mut R) -> i32 {
  let mut shape_type = random_shape_type(context);
  while is_concave(shape_type) {
    shape_type = random_shape_type(context);
  }
  shape_type
}

/// Selects a concave shape code.
#[cfg(feature = "nightly")]
pub(super) fn random_concave_shape_type<R: Rng + ?Sized>(context: &mut R) -> i32 {
  let mut shape_type = random_shape_type(context);
  while !is_concave(shape_type) {
    shape_type = random_shape_type(context);
  }
  shape_type
}

/// A concave ring wrapped by a convex hole is classified as convex.
pub(super) fn is_concave(shape_type: i32) -> bool {
  shape_type == CONCAVE_POLYGON
}

/// Starts a fresh set of constraints for an unrestricted sample.
pub(super) fn get_empty_constraint() -> Constraints {
  Constraints::default()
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
pub(super) fn random_geo_point_with_constraints<R: Rng + ?Sized>(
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
/// constraints until successful.
pub(in crate::test) fn random_geo_area_shape<R: Rng + ?Sized>(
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
pub(super) fn random_geo_area_shape_with_constraints<R: Rng + ?Sized>(
  context: &mut R,
  shape_type: i32,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoAreaShapeEnum>> {
  random_geo_shape_with_constraints(context, shape_type, planet_model, constraints)
}

/// Generate a shape without constraints, retrying until one is available.
pub(super) fn random_geo_shape<R: Rng + ?Sized>(
  context: &mut R,
  shape_type: i32,
  planet_model: &Arc<PlanetModel>,
) -> Result<GeoAreaShapeEnum> {
  loop {
    if let Some(shape) =
      random_geo_shape_with_constraints(context, shape_type, planet_model, &Constraints::default())?
    {
      return Ok(shape);
    }
  }
}

/// Generates the requested `shape_type` on `planet_model` subject to `constraints`.
/// All supported generators produce areas, including the point and degenerate path.
/// Returns `None` if construction fails within the attempt limit and an error for
/// an unsupported shape code.
pub(super) fn random_geo_shape_with_constraints<R: Rng + ?Sized>(
  context: &mut R,
  shape_type: i32,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoAreaShapeEnum>> {
  match shape_type {
    CONVEX_POLYGON => Ok(convex_polygon(context, planet_model, constraints)?.map(Into::into)),
    CONVEX_POLYGON_WITH_HOLES => {
      Ok(convex_polygon_with_holes(context, planet_model, constraints)?.map(Into::into))
    },
    CONCAVE_POLYGON => Ok(concave_polygon(context, planet_model, constraints)?.map(Into::into)),
    CONCAVE_POLYGON_WITH_HOLES => {
      Ok(concave_polygon_with_holes(context, planet_model, constraints)?.map(Into::into))
    },
    COMPLEX_POLYGON => Ok(complex_polygon(context, planet_model, constraints)?.map(Into::into)),
    CIRCLE => Ok(circle(context, planet_model, constraints)?.map(Into::into)),
    RECTANGLE => Ok(rectangle(context, planet_model, constraints)?.map(Into::into)),
    PATH => Ok(path(context, planet_model, constraints)?.map(Into::into)),
    COLLECTION => Ok(collection(context, planet_model, constraints)?.map(Into::into)),
    POINT => Ok(point(context, planet_model, constraints)?.map(Into::into)),
    LINE => Ok(line(context, planet_model, constraints)?.map(Into::into)),
    CONVEX_SIMPLE_POLYGON => {
      Ok(simple_convex_polygon(context, planet_model, constraints)?.map(Into::into))
    },
    CONCAVE_SIMPLE_POLYGON => {
      Ok(concave_simple_polygon(context, planet_model, constraints)?.map(Into::into))
    },
    EXACT_CIRCLE => Ok(exact_circle(context, planet_model, constraints)?.map(Into::into)),
    _ => Err(LuceneError::illegal_state("Unexpected shape type")),
  }
}

/// Samples a point shape with the required relationships.
fn point<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoDegeneratePoint>> {
  for _ in 0..MAX_SHAPE_ITERATIONS {
    let Some(point) = random_geo_point_with_constraints(context, planet_model, constraints)? else {
      continue;
    };
    let candidate = (|| -> Result<_> {
      let shape = GeoPointShapeFactory::make_geo_point_shape(
        Arc::clone(planet_model),
        point.get_latitude(),
        point.get_longitude(),
      )?;
      if !constraints.valid(Some(&shape))? {
        return Ok(None);
      }
      Ok(Some(shape))
    })();
    match candidate {
      Ok(None) => continue,
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      result => return result,
    }
  }
  Ok(None)
}

/// Samples a circle with a constrained center and random radius.
fn circle<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoCircleEnum>> {
  for _ in 0..MAX_SHAPE_ITERATIONS {
    let Some(center) = random_geo_point_with_constraints(context, planet_model, constraints)?
    else {
      continue;
    };
    let radius = random_cutoff_angle(context);
    let candidate = (|| -> Result<_> {
      let shape = GeoCircleFactory::make_geo_circle(
        Arc::clone(planet_model),
        center.get_latitude(),
        center.get_longitude(),
        radius,
      )?;
      if !constraints.valid(Some(&shape))? {
        return Ok(None);
      }
      Ok(Some(shape))
    })();
    match candidate {
      Ok(None) => continue,
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      result => return result,
    }
  }
  Ok(None)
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

/// Builds a box from the extrema of two constrained points.
fn rectangle<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoBBoxEnum>> {
  for _ in 0..MAX_SHAPE_ITERATIONS {
    let Some(point1) = random_geo_point_with_constraints(context, planet_model, constraints)?
    else {
      continue;
    };
    let Some(point2) = random_geo_point_with_constraints(context, planet_model, constraints)?
    else {
      continue;
    };
    let min_lat = point1.get_latitude().min(point2.get_latitude());
    let max_lat = point1.get_latitude().max(point2.get_latitude());
    let min_lon = point1.get_longitude().min(point2.get_longitude());
    let max_lon = point1.get_longitude().max(point2.get_longitude());
    let candidate = (|| -> Result<_> {
      let shape = GeoBBoxFactory::make_geo_bbox(
        Arc::clone(planet_model),
        max_lat,
        min_lat,
        min_lon,
        max_lon,
      )?;
      if !constraints.valid(Some(&shape))? {
        return Ok(None);
      }
      Ok(Some(shape))
    })();
    match candidate {
      Ok(None) => continue,
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      result => return result,
    }
  }
  Ok(None)
}

/// Builds a degenerate path from two or three points.
fn line<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoPathEnum>> {
  for _ in 0..MAX_SHAPE_ITERATIONS {
    let vertex_count = random(context).random_range(0..2) + 2;
    let geo_points = points(context, vertex_count, planet_model, constraints)?;
    if geo_points.len() < 2 {
      continue;
    }

    let candidate = (|| -> Result<_> {
      let shape = GeoPathFactory::make_geo_path(Arc::clone(planet_model), 0.0, geo_points)?;
      if !constraints.valid(Some(&shape))? {
        return Ok(None);
      }
      Ok(Some(shape))
    })();
    match candidate {
      Ok(None) => continue,
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      result => return result,
    }
  }
  Ok(None)
}

/// Builds a path with a random width.
fn path<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoPathEnum>> {
  for _ in 0..MAX_SHAPE_ITERATIONS {
    let vertex_count = random(context).random_range(0..2) + 2;
    let geo_points = points(context, vertex_count, planet_model, constraints)?;
    if geo_points.len() < 2 {
      continue;
    }
    let width = random_cutoff_angle(context);
    let candidate = (|| -> Result<_> {
      let shape = GeoPathFactory::make_geo_path(Arc::clone(planet_model), width, geo_points)?;
      if !constraints.valid(Some(&shape))? {
        return Ok(None);
      }
      Ok(Some(shape))
    })();
    match candidate {
      Ok(None) => continue,
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      result => return result,
    }
  }
  Ok(None)
}

/// Builds a nonempty collection. Each member must satisfy the constraints.
fn collection<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoCompositeAreaShape>> {
  for _ in 0..MAX_SHAPE_ITERATIONS {
    let number_shapes = random(context).random_range(0..3) + 2;
    let mut collection = GeoCompositeAreaShape::new(Arc::clone(planet_model));
    for _ in 0..number_shapes {
      if let Some(member) = convex_polygon(context, planet_model, constraints)? {
        collection.add_shape(member)?;
      }
    }
    if collection.size() == 0 {
      continue;
    }
    return Ok(Some(collection));
  }
  Ok(None)
}

/// Orders vertices and rejects polygons containing antipodal poles.
fn convex_polygon<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoPolygonEnum>> {
  let vertex_count = random(context).random_range(0..4) + 3;
  for _ in 0..MAX_SHAPE_ITERATIONS {
    let geo_points = points(context, vertex_count, planet_model, constraints)?;
    if geo_points.len() < 3 {
      continue;
    }
    let ordered_geo_points = order_points(&geo_points);
    let candidate = (|| -> Result<_> {
      let polygon =
        GeoPolygonFactory::make_geo_polygon(Arc::clone(planet_model), ordered_geo_points)?;
      if !constraints.valid(polygon.as_ref())?
        || is_polygon_concave(planet_model, polygon.as_ref().unwrap())?
      {
        return Ok(None);
      }
      let polygon = polygon.unwrap();
      Ok(Some(polygon))
    })();
    match candidate {
      Ok(None) => continue,
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      result => return result,
    }
  }
  Ok(None)
}

/// Carves one or more concave holes out of a convex ring.
fn convex_polygon_with_holes<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoPolygonEnum>> {
  let vertex_count = random(context).random_range(0..4) + 3;
  for _ in 0..MAX_SHAPE_ITERATIONS {
    let geo_points = points(context, vertex_count, planet_model, constraints)?;
    if geo_points.len() < 3 {
      continue;
    }
    let ordered_geo_points = order_points(&geo_points);
    let candidate = (|| -> Result<_> {
      let polygon =
        GeoPolygonFactory::make_geo_polygon(Arc::clone(planet_model), ordered_geo_points.clone())?;
      // Apply the contains, within and disjoint constraints to the outer ring.
      let mut polygon_constraints = Constraints::default();
      polygon_constraints.put_all(constraints.get_contains());
      polygon_constraints.put_all(constraints.get_within());
      polygon_constraints.put_all(constraints.get_disjoint());
      if !polygon_constraints.valid(polygon.as_ref())?
        || is_polygon_concave(planet_model, polygon.as_ref().unwrap())?
      {
        return Ok(None);
      }
      let polygon = polygon.unwrap();
      // The hole must overlap the polygon and satisfy any CONTAINS constraint.
      let mut hole_constraints = Constraints::default();
      hole_constraints.put_all(constraints.get_contains());
      hole_constraints.put(polygon.clone().into(), OVERLAPS);
      // Points must be inside the ring and satisfy CONTAINS and DISJOINT.
      let mut points_constraints = Constraints::default();
      points_constraints.put(polygon.clone().into(), WITHIN);
      points_constraints.put_all(constraints.get_contains());
      points_constraints.put_all(constraints.get_disjoint());
      let holes = concave_polygon_holes(
        context,
        planet_model,
        &polygon,
        &hole_constraints,
        &mut points_constraints,
      )?;
      if holes.is_empty() {
        return Ok(None);
      }
      let polygon = GeoPolygonFactory::make_geo_polygon_with_holes(
        Arc::clone(planet_model),
        ordered_geo_points,
        Some(holes),
      )?;
      if !constraints.valid(polygon.as_ref())?
        || is_polygon_concave(planet_model, polygon.as_ref().unwrap())?
      {
        return Ok(None);
      }
      let polygon = polygon.unwrap();
      Ok(Some(polygon))
    })();
    match candidate {
      Ok(None) => continue,
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      result => return result,
    }
  }
  Ok(None)
}

/// Builds convex holes by reversing the ring of a contained convex polygon.
/// Vertices and completed holes have separate constraints.
fn concave_polygon_holes<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  polygon: &GeoPolygonEnum,
  hole_constraints: &Constraints,
  point_constraints: &mut Constraints,
) -> Result<Vec<GeoPolygonEnum>> {
  let holes_count = random(context).random_range(0..3) + 1;
  let mut holes = Vec::new();
  for _ in 0..MAX_SHAPE_ITERATIONS {
    let vertex_count = random(context).random_range(0..3) + 3;
    let geo_points = points(context, vertex_count, planet_model, point_constraints)?;
    if geo_points.len() < 3 {
      continue;
    }
    let mut geo_points = order_points(&geo_points);
    let Some(inverse_polygon) =
      GeoPolygonFactory::make_geo_polygon(Arc::clone(planet_model), geo_points.clone())?
    else {
      continue;
    };
    // The convex polygon must be within the outer ring.
    if polygon.get_relationship(&inverse_polygon)? != WITHIN {
      continue;
    }
    // Reverse the ring to make it concave.
    geo_points.reverse();
    let candidate = (|| -> Result<_> {
      let hole = GeoPolygonFactory::make_geo_polygon(Arc::clone(planet_model), geo_points)?;
      if !hole_constraints.valid(hole.as_ref())?
        || is_polygon_convex(planet_model, hole.as_ref().unwrap())?
      {
        return Ok(None);
      }
      Ok(hole)
    })();
    let hole = match candidate {
      Ok(None) => continue,
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      result => result?.unwrap(),
    };
    holes.push(hole);
    if holes.len() == holes_count {
      return Ok(holes);
    }
    point_constraints.put(holes.last().unwrap().clone().into(), DISJOINT);
  }
  Ok(holes)
}

/// Reverses the ring and requires a pair of antipodal poles inside.
fn concave_polygon<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoPolygonEnum>> {
  let vertex_count = random(context).random_range(0..4) + 3;
  for _ in 0..MAX_SHAPE_ITERATIONS {
    let geo_points = points(context, vertex_count, planet_model, constraints)?;
    if geo_points.len() < 3 {
      continue;
    }
    let mut ordered_geo_points = order_points(&geo_points);
    ordered_geo_points.reverse();
    let candidate = (|| -> Result<_> {
      let polygon =
        GeoPolygonFactory::make_geo_polygon(Arc::clone(planet_model), ordered_geo_points)?;
      if !constraints.valid(polygon.as_ref())?
        || is_polygon_convex(planet_model, polygon.as_ref().unwrap())?
      {
        return Ok(None);
      }
      let polygon = polygon.unwrap();
      Ok(Some(polygon))
    })();
    match candidate {
      Ok(None) => continue,
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      result => return result,
    }
  }
  Ok(None)
}

/// Wraps a concave ring with a convex hole. The resulting polygon is convex.
fn concave_polygon_with_holes<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoPolygonEnum>> {
  let vertex_count = random(context).random_range(0..4) + 3;
  for _ in 0..MAX_SHAPE_ITERATIONS {
    // Build the hole first, omitting disjoint constraints.
    let mut hole_constraints = Constraints::default();
    hole_constraints.put_all(constraints.get_contains());
    hole_constraints.put_all(constraints.get_within());
    hole_constraints.put_all(constraints.get_overlaps());
    let Some(hole) = convex_polygon(context, planet_model, &hole_constraints)? else {
      continue;
    };
    // Require points within the hole that also satisfy CONTAINS.
    let mut point_constraints = Constraints::default();
    point_constraints.put(hole.clone().into(), WITHIN);
    point_constraints.put_all(constraints.get_contains());
    let geo_points = points(context, vertex_count, planet_model, &point_constraints)?;
    if geo_points.len() < 3 {
      continue;
    }
    let candidate = (|| -> Result<_> {
      let mut ordered_geo_points = order_points(&geo_points);
      // Test containment using the original list, then reverse the ordered ring.
      let Some(inverse_polygon) =
        GeoPolygonFactory::make_geo_polygon(Arc::clone(planet_model), geo_points)?
      else {
        return Ok(None);
      };
      if hole.get_relationship(&inverse_polygon)? != WITHIN {
        return Ok(None);
      }
      ordered_geo_points.reverse();
      let polygon = GeoPolygonFactory::make_geo_polygon_with_holes(
        Arc::clone(planet_model),
        ordered_geo_points,
        Some(vec![hole]),
      )?;
      // The final polygon must be convex.
      if !constraints.valid(polygon.as_ref())?
        || is_polygon_concave(planet_model, polygon.as_ref().unwrap())?
      {
        return Ok(None);
      }
      let polygon = polygon.unwrap();
      Ok(Some(polygon))
    })();
    match candidate {
      Ok(None) => continue,
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      result => return result,
    }
  }
  Ok(None)
}

/// Builds a complex polygon from one or two descriptions.
fn complex_polygon<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoComplexPolygon>> {
  let polygons_count = random(context).random_range(0..2) + 1;
  for _ in 0..MAX_SHAPE_ITERATIONS {
    let mut pol_description = Vec::new();
    while pol_description.len() < polygons_count {
      let vertex_count = random(context).random_range(0..14) + 3;
      let geo_points = points(context, vertex_count, planet_model, constraints)?;
      if geo_points.len() < 3 {
        break;
      }
      // The description uses the original list. Ordering returns a new list.
      order_points(&geo_points);
      pol_description.push(PolygonDescription::new(geo_points));
    }
    let candidate = (|| -> Result<_> {
      let polygon =
        GeoPolygonFactory::make_large_geo_polygon(Arc::clone(planet_model), &pol_description)?;
      if !constraints.valid(Some(&polygon))? {
        return Ok(None);
      }
      Ok(Some(polygon))
    })();
    match candidate {
      Ok(None) => continue,
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      result => return result,
    }
  }
  Ok(None)
}

/// Builds a convex triangle for use as a constraint.
fn simple_convex_polygon<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoConvexPolygon>> {
  for _ in 0..MAX_SHAPE_ITERATIONS {
    let points = points(context, 3, planet_model, constraints)?;
    if points.len() < 3 {
      continue;
    }
    let points = order_points(&points);

    let candidate = (|| -> Result<_> {
      let polygon = GeoPolygonFactory::make_geo_convex_polygon(Arc::clone(planet_model), points)?;
      if !constraints.valid(Some(&polygon))? || is_polygon_concave(planet_model, &polygon)? {
        return Ok(None);
      }
      Ok(Some(polygon))
    })();
    match candidate {
      Ok(None) => continue,
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      result => return result,
    }
  }
  Ok(None)
}

/// Builds a concave triangle for use as a constraint.
fn concave_simple_polygon<R: Rng + ?Sized>(
  context: &mut R,
  planet_model: &Arc<PlanetModel>,
  constraints: &Constraints,
) -> Result<Option<GeoConcavePolygon>> {
  for _ in 0..MAX_SHAPE_ITERATIONS {
    let points = points(context, 3, planet_model, constraints)?;
    if points.len() < 3 {
      continue;
    }
    let mut points = order_points(&points);
    points.reverse();
    let candidate = (|| -> Result<_> {
      let polygon = GeoPolygonFactory::make_geo_concave_polygon(Arc::clone(planet_model), points)?;
      if !constraints.valid(Some(&polygon))? || is_polygon_convex(planet_model, &polygon)? {
        return Ok(None);
      }
      Ok(Some(polygon))
    })();
    match candidate {
      Ok(None) => continue,
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      result => return result,
    }
  }
  Ok(None)
}

/// Sampling may yield fewer than the requested number of points.
fn points<R: Rng + ?Sized>(
  context: &mut R,
  count: usize,
  planet_model: &PlanetModel,
  constraints: &Constraints,
) -> Result<Vec<GeoPoint>> {
  let mut geo_points = Vec::with_capacity(count);
  for _ in 0..count {
    if let Some(point) = random_geo_point_with_constraints(context, planet_model, constraints)? {
      geo_points.push(point);
    }
  }
  Ok(geo_points)
}

/// Checks for antipodal poles on the Z, X and Y axes in that order.
fn is_polygon_concave<P: GeoPolygon>(planet_model: &PlanetModel, shape: &P) -> Result<bool> {
  Ok(
    (shape.is_within_vector(&planet_model.north_pole)?
      && shape.is_within_vector(&planet_model.south_pole)?)
      || (shape.is_within_vector(&planet_model.max_x_pole)?
        && shape.is_within_vector(&planet_model.min_x_pole)?)
      || (shape.is_within_vector(&planet_model.max_y_pole)?
        && shape.is_within_vector(&planet_model.min_y_pole)?),
  )
}

/// A convex polygon contains no antipodal pair of poles.
fn is_polygon_convex<P: GeoPolygon>(planet_model: &PlanetModel, shape: &P) -> Result<bool> {
  Ok(!is_polygon_concave(planet_model, shape)?)
}
/// Sample a cutoff angle in radians from zero up to π.
fn random_cutoff_angle<R: Rng + ?Sized>(context: &mut R) -> f64 {
  context.random::<f64>() * PI
}

/// Orders points counterclockwise about their center of mass to avoid crossing edges.
pub(super) fn order_points(points: &[GeoPoint]) -> Vec<GeoPoint> {
  let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
  for point in points {
    x += point.x;
    y += point.y;
    z += point.z;
  }
  // Key by the raw Double representation so signed zeroes remain distinct.
  let mut point_with_angle = HashMap::new();
  for point in points {
    let size = points.len() as f64;
    let center = GeoPoint::from_xyz(x / size, y / size, z / size);
    let (sin_center, cos_center) = java_sin_cos(center.get_latitude());
    let (sin_point, cos_point) = java_sin_cos(point.get_latitude());
    let (sin_delta, cos_delta) = java_sin_cos(point.get_longitude() - center.get_longitude());
    let cs = sin_center * sin_point + cos_center * cos_point * cos_delta;
    let pos_ang = libm::atan2(
      cos_center * cos_point * sin_delta,
      sin_point - sin_center * cs,
    );
    point_with_angle.insert(pos_ang.to_bits(), point);
  }
  let mut angles: Vec<_> = point_with_angle
    .keys()
    .copied()
    .map(f64::from_bits)
    .collect();
  angles.sort_by(f64::total_cmp);
  angles.reverse();
  angles
    .into_iter()
    .map(|angle| point_with_angle[&angle.to_bits()].clone())
    .collect()
}

/// Each area constrains the relationship of the shape being generated.
/// Shape equality is partial. Keep the few entries in a list so matching
/// keys can be replaced without requiring Eq on floating-point geometry.
#[derive(Default)]
pub(super) struct Constraints {
  relationships: Vec<(GeoAreaShapeEnum, i32)>,
}

impl Constraints {
  /// Insert or replace the relationship for an area.
  pub(super) fn put(&mut self, area: GeoAreaShapeEnum, relationship: i32) {
    if let Some((_, value)) = self
      .relationships
      .iter_mut()
      .find(|(shape, _)| *shape == area)
    {
      *value = relationship;
    } else {
      self.relationships.push((area, relationship));
    }
  }

  /// Merge the selected relationships into this set of constraints.
  fn put_all(&mut self, other: Self) {
    for (shape, relationship) in other.relationships {
      self.put(shape, relationship);
    }
  }

  /// A candidate must exist and satisfy the relationship with each constraining area.
  fn valid<S: GeoShape>(&self, shape: Option<&S>) -> Result<bool> {
    let Some(shape) = shape else {
      return Ok(false);
    };
    for (constraint, relationship) in &self.relationships {
      if constraint.get_relationship(shape)? != *relationship {
        return Ok(false);
      }
    }
    Ok(true)
  }

  /// Rejects a candidate as soon as it violates any point constraint.
  fn is_within(&self, point: &GeoPoint) -> Result<bool> {
    for (shape, relationship) in &self.relationships {
      if !self.valid_point(point, shape, *relationship)? {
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

  /// Collect all CONTAINS constraints.
  fn get_contains(&self) -> Self {
    self.get_constraints_of_type(CONTAINS)
  }

  /// Collect all WITHIN constraints.
  fn get_within(&self) -> Self {
    self.get_constraints_of_type(WITHIN)
  }

  /// Collect all OVERLAPS constraints.
  fn get_overlaps(&self) -> Self {
    self.get_constraints_of_type(OVERLAPS)
  }

  /// Collect all DISJOINT constraints.
  fn get_disjoint(&self) -> Self {
    self.get_constraints_of_type(DISJOINT)
  }

  fn get_constraints_of_type(&self, relationship: i32) -> Self {
    let mut constraints = Self::default();
    for (shape, value) in &self.relationships {
      if relationship == *value {
        constraints.put(shape.clone(), relationship);
      }
    }
    constraints
  }
}
