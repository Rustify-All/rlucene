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
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::spatial3d::geom::base_planet_object::BasePlanetObject;
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::bounds::Bounds;
use crate::spatial3d::geom::distance_style::DistanceStyle;
use crate::spatial3d::geom::geo_area::GeoArea;
use crate::spatial3d::geom::geo_area_shape::GeoAreaShape;
use crate::spatial3d::geom::geo_base_area_shape::{self, GeoBaseAreaShape};
use crate::spatial3d::geom::geo_base_bounds::{self, GeoBaseBounds};
use crate::spatial3d::geom::geo_base_membership_shape::{self, GeoBaseMembershipShape};
use crate::spatial3d::geom::geo_base_polygon::GeoBasePolygon;
use crate::spatial3d::geom::geo_base_shape::GeoBaseShape;
use crate::spatial3d::geom::geo_bounds::GeoBounds;
use crate::spatial3d::geom::geo_membership_shape::GeoMembershipShape;
use crate::spatial3d::geom::geo_outside_distance::GeoOutsideDistance;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_polygon::GeoPolygon;
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::planet_object::PlanetObject;
use crate::spatial3d::geom::serializable_object::{SerializableObject, read_object, write_object};
use crate::spatial3d::geom::sided_plane::SidedPlane;
use std::borrow::Cow;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::sync::Arc;

/// A convex polygon representing an S2 cell.
///
/// The four corners must be in counterclockwise order. Each edge is the
/// portion of its plane bounded by the two adjacent sides. The constructor
/// assumes convexity without checking it.
///
/// This is an internal implementation detail of Geo3D.
#[derive(Debug, Clone)]
pub struct GeoS2Shape {
  base: BasePlanetObject,
  // Each vertex is shared by the two adjacent edges. Borrow the endpoints
  // in edge order when a plane needs its notable points.
  /// First corner, also used as the cell's representative edge point.
  point1: GeoPoint,
  /// Second corner, shared by the first and second edges.
  point2: GeoPoint,
  /// Third corner, shared by the second and third edges.
  point3: GeoPoint,
  /// Fourth corner, shared by the third and fourth edges.
  point4: GeoPoint,
  /// Inward-facing plane through `point1` and `point2`.
  plane1: SidedPlane,
  /// Inward-facing plane through `point2` and `point3`.
  plane2: SidedPlane,
  /// Inward-facing plane through `point3` and `point4`.
  plane3: SidedPlane,
  /// Inward-facing plane through `point4` and `point1`, closing the cell.
  plane4: SidedPlane,
}

impl GeoS2Shape {
  /// Builds the four sides from the supplied counterclockwise corners.
  /// The four points must form a convex polygon on `planet_model`.
  ///
  /// # Errors
  ///
  /// Returns an error if a plane or its interior side cannot be determined.
  pub fn new(
    planet_model: Arc<PlanetModel>,
    point1: GeoPoint,
    point2: GeoPoint,
    point3: GeoPoint,
    point4: GeoPoint,
  ) -> Result<Self> {
    let base = BasePlanetObject::new(planet_model);

    // Use the preceding corner to select the inside of each edge plane.
    let plane1 = SidedPlane::new(&point4, &point1, &point2)?;
    let plane2 = SidedPlane::new(&point1, &point2, &point3)?;
    let plane3 = SidedPlane::new(&point2, &point3, &point4)?;
    let plane4 = SidedPlane::new(&point3, &point4, &point1)?;
    Ok(Self {
      base,
      point1,
      point2,
      point3,
      point4,
      plane1,
      plane2,
      plane3,
      plane4,
    })
  }

  /// Reads four individually tagged points in order. The stream constructor
  /// for each point takes no planet model.
  pub fn read<R: Read + ?Sized>(planet_model: Arc<PlanetModel>, input: &mut R) -> Result<Self> {
    Self::new(
      planet_model,
      GeoPoint::try_from(read_object(input)?)?,
      GeoPoint::try_from(read_object(input)?)?,
      GeoPoint::try_from(read_object(input)?)?,
      GeoPoint::try_from(read_object(input)?)?,
    )
  }
}

impl SerializableObject for GeoS2Shape {
  /// Writes each corner with its type tag.
  fn write<W: Write + ?Sized>(&self, out: &mut W) -> Result<()> {
    write_object(out, &self.point1)?;
    write_object(out, &self.point2)?;
    write_object(out, &self.point3)?;
    write_object(out, &self.point4)
  }
}

impl PlanetObject for GeoS2Shape {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoBounds for GeoS2Shape {}
impl GeoBaseBounds for GeoS2Shape {}
impl GeoBaseShape for GeoS2Shape {}
impl GeoMembershipShape for GeoS2Shape {}
impl GeoBaseAreaShape for GeoS2Shape {}
impl GeoPolygon for GeoS2Shape {}
impl GeoBasePolygon for GeoS2Shape {}

impl Membership for GeoS2Shape {
  /// Tests all four half-spaces, stopping at the first rejection.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(
      self.plane1.is_within(x, y, z)?
        && self.plane2.is_within(x, y, z)?
        && self.plane3.is_within(x, y, z)?
        && self.plane4.is_within(x, y, z)?,
    )
  }
}

impl GeoShape for GeoS2Shape {
  /// The first corner represents the single connected boundary.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Cow::Borrowed(std::slice::from_ref(&self.point1))
  }

  /// Intersects the four edges in order, restricting each by its two neighbors.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    Ok(
      p.intersects(
        &self.base.planet_model,
        &self.plane1,
        notable_points,
        &[&self.point1, &self.point2],
        bounds,
        &[&self.plane2, &self.plane4],
      )? || p.intersects(
        &self.base.planet_model,
        &self.plane2,
        notable_points,
        &[&self.point2, &self.point3],
        bounds,
        &[&self.plane3, &self.plane1],
      )? || p.intersects(
        &self.base.planet_model,
        &self.plane3,
        notable_points,
        &[&self.point3, &self.point4],
        bounds,
        &[&self.plane4, &self.plane2],
      )? || p.intersects(
        &self.base.planet_model,
        &self.plane4,
        notable_points,
        &[&self.point4, &self.point1],
        bounds,
        &[&self.plane1, &self.plane3],
      )?,
    )
  }
}

impl GeoAreaShape for GeoS2Shape {
  /// Tests the other shape against each bounded edge of this cell.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    Ok(
      geo_shape.intersects(
        &self.plane1,
        &[&self.point1, &self.point2],
        &[&self.plane2, &self.plane4],
      )? || geo_shape.intersects(
        &self.plane2,
        &[&self.point2, &self.point3],
        &[&self.plane3, &self.plane1],
      )? || geo_shape.intersects(
        &self.plane3,
        &[&self.point3, &self.point4],
        &[&self.plane4, &self.plane2],
      )? || geo_shape.intersects(
        &self.plane4,
        &[&self.point4, &self.point1],
        &[&self.plane1, &self.plane3],
      )?,
    )
  }
}

impl GeoArea for GeoS2Shape {
  fn get_relationship<S: GeoShape>(&self, geo_shape: &S) -> Result<i32> {
    geo_base_area_shape::get_relationship(self, geo_shape)
  }
}

impl Bounded for GeoS2Shape {
  /// Adds the planet extrema inside the cell, the four bounded planes and
  /// finally the four corners.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    geo_base_bounds::get_bounds(self, bounds)?;
    bounds
      .add_plane(
        &self.base.planet_model,
        &self.plane1,
        &[&self.plane2, &self.plane4],
      )?
      .add_plane(
        &self.base.planet_model,
        &self.plane2,
        &[&self.plane3, &self.plane1],
      )?
      .add_plane(
        &self.base.planet_model,
        &self.plane3,
        &[&self.plane4, &self.plane2],
      )?
      .add_plane(
        &self.base.planet_model,
        &self.plane4,
        &[&self.plane1, &self.plane3],
      )?
      .add_point(&self.point1)
      .add_point(&self.point2)
      .add_point(&self.point3)
      .add_point(&self.point4);
    Ok(())
  }
}

impl GeoOutsideDistance for GeoS2Shape {
  fn compute_outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    geo_base_membership_shape::compute_outside_distance(self, distance_style, point)
  }

  fn compute_outside_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    geo_base_membership_shape::compute_outside_distance_xyz(self, distance_style, x, y, z)
  }
}

impl GeoBaseMembershipShape for GeoS2Shape {
  /// Measure all four bounded edges and all four corners. The closest
  /// projection onto an edge plane can fall outside the edge itself.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let plane_distance1 = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.plane1,
      x,
      y,
      z,
      &[&self.plane2, &self.plane4],
    )?;
    let plane_distance2 = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.plane2,
      x,
      y,
      z,
      &[&self.plane3, &self.plane1],
    )?;
    let plane_distance3 = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.plane3,
      x,
      y,
      z,
      &[&self.plane4, &self.plane2],
    )?;
    let plane_distance4 = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.plane4,
      x,
      y,
      z,
      &[&self.plane1, &self.plane3],
    )?;
    let point_distance1 = distance_style.compute_distance_xyz(&self.point1, x, y, z);
    let point_distance2 = distance_style.compute_distance_xyz(&self.point2, x, y, z);
    let point_distance3 = distance_style.compute_distance_xyz(&self.point3, x, y, z);
    let point_distance4 = distance_style.compute_distance_xyz(&self.point4, x, y, z);
    Ok(CoreHelper::min_f64(
      CoreHelper::min_f64(
        CoreHelper::min_f64(plane_distance1, plane_distance2),
        CoreHelper::min_f64(plane_distance3, plane_distance4),
      ),
      CoreHelper::min_f64(
        CoreHelper::min_f64(point_distance1, point_distance2),
        CoreHelper::min_f64(point_distance3, point_distance4),
      ),
    ))
  }
}

impl PartialEq for GeoS2Shape {
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base
      && other.point1 == self.point1
      && other.point2 == self.point2
      && other.point3 == self.point3
      && other.point4 == self.point4
  }
}

impl GeoS2Shape {
  /// Combines the model and the four corner hashes in vertex order.
  pub fn hash_code(&self) -> i32 {
    let mut result = self.base.hash_code();
    result = result
      .wrapping_mul(31)
      .wrapping_add(self.point1.hash_code());
    result = result
      .wrapping_mul(31)
      .wrapping_add(self.point2.hash_code());
    result = result
      .wrapping_mul(31)
      .wrapping_add(self.point3.hash_code());
    result = result
      .wrapping_mul(31)
      .wrapping_add(self.point4.hash_code());
    result
  }
}

impl Hash for GeoS2Shape {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.point1.hash(state);
    self.point2.hash(state);
    self.point3.hash(state);
    self.point4.hash(state);
  }
}

impl Display for GeoS2Shape {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "GeoS2Shape: {{planetmodel={}, point1={}, point2={}, point3={}, point4={}}}",
      self.base.planet_model, self.point1, self.point2, self.point3, self.point4
    )
  }
}
