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
use crate::core::util::CoreHelper;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::format_java_float;
use crate::spatial3d::geom::base_planet_object::BasePlanetObject;
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::bounds::Bounds;
use crate::spatial3d::geom::distance_style::DistanceStyle;
use crate::spatial3d::geom::geo_area::{GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_area_shape::GeoAreaShape;
use crate::spatial3d::geom::geo_base_area_shape::{self, GeoBaseAreaShape};
use crate::spatial3d::geom::geo_base_bounds::{self, GeoBaseBounds};
use crate::spatial3d::geom::geo_base_circle::GeoBaseCircle;
use crate::spatial3d::geom::geo_base_distance_shape::{self, GeoBaseDistanceShape};
use crate::spatial3d::geom::geo_base_membership_shape::{self, GeoBaseMembershipShape};
use crate::spatial3d::geom::geo_base_shape::GeoBaseShape;
use crate::spatial3d::geom::geo_bounds::GeoBounds;
use crate::spatial3d::geom::geo_circle::GeoCircle;
use crate::spatial3d::geom::geo_distance::GeoDistance;
use crate::spatial3d::geom::geo_distance_shape::GeoDistanceShape;
use crate::spatial3d::geom::geo_membership_shape::GeoMembershipShape;
use crate::spatial3d::geom::geo_outside_distance::GeoOutsideDistance;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::geo_sizeable::GeoSizeable;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::planet_object::PlanetObject;
use crate::spatial3d::geom::serializable_object::{SerializableObject, read_double, write_double};
use crate::spatial3d::geom::sided_plane::SidedPlane;
use crate::spatial3d::geom::vector::Vector;
use std::borrow::Cow;
use std::f64::consts::PI;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::sync::Arc;

/// A circular area cut from the planet by a plane. The cutoff angle sets the
/// latitude offsets from the center used to construct the plane. The boundary
/// is a circle on a sphere and generally an ellipse on an ellipsoid.
///
/// This API is experimental.
#[derive(Clone, Debug)]
pub struct GeoStandardCircle {
  base: BasePlanetObject,
  /// Center of the circle on the planet's surface.
  center: GeoPoint,
  /// Angular cutoff in radians. On an ellipsoid the distance to the edge varies.
  cutoff_angle: f64,
  /// The whole planet has neither a cutting plane nor an edge point.
  boundary: Option<CircleBoundary>,
}

/// The cutting plane and a sample of its intersection with the planet.
#[derive(Clone, Debug)]
struct CircleBoundary {
  /// Plane whose intersection with the planet is a circle on a sphere and
  /// generally an ellipse on a nonspherical planet.
  circle_plane: SidedPlane,
  /// A point on both the planet's surface and the cutting plane.
  edge_point: GeoPoint,
}

impl GeoStandardCircle {
  /// A circle has no distinguished points for testing coincident planes.
  const CIRCLE_POINTS: &'static [GeoPoint] = &[];

  /// Constructs a circle centered at latitude `lat` and longitude `lon`.
  /// All angles are in radians. A cutoff within [the minimum resolution](Vector::MINIMUM_RESOLUTION)
  /// of π covers the whole planet.
  ///
  /// # Errors
  ///
  /// Returns an error for a latitude outside ±π/2, a longitude outside ±π,
  /// a cutoff below the minimum resolution or above π, or a boundary that
  /// cannot be constructed at the available precision.
  #[allow(clippy::manual_range_contains)]
  pub fn new(
    planet_model: Arc<PlanetModel>,
    lat: f64,
    lon: f64,
    cutoff_angle: f64,
  ) -> Result<Self> {
    let base = BasePlanetObject::new(planet_model);
    let planet_model = base.get_planet_model();

    if lat < -PI * 0.5 || lat > PI * 0.5 {
      return Err(LuceneError::illegal_argument("Latitude out of bounds"));
    }
    if lon < -PI || lon > PI {
      return Err(LuceneError::illegal_argument("Longitude out of bounds"));
    }
    if cutoff_angle < 0.0 || cutoff_angle > PI {
      return Err(LuceneError::illegal_argument("Cutoff angle out of bounds"));
    }
    if cutoff_angle < Vector::MINIMUM_RESOLUTION {
      return Err(LuceneError::illegal_argument(
        "Cutoff angle cannot be effectively zero",
      ));
    }
    let center = GeoPoint::new(planet_model, lat, lon)?;
    // On an ellipsoid, use the side of the cutting plane to decide membership.
    // A single distance from the center cannot describe the entire boundary.

    // Find two points at the cutoff angle along the center's meridian. Crossing
    // a pole reflects the latitude and shifts the longitude by half a turn.
    let mut upper_lat = lat + cutoff_angle;
    let mut upper_lon = lon;
    if upper_lat > PI * 0.5 {
      upper_lon += PI;
      if upper_lon > PI {
        upper_lon -= 2.0 * PI;
      }
      upper_lat = PI - upper_lat;
    }
    let mut lower_lat = lat - cutoff_angle;
    let mut lower_lon = lon;
    if lower_lat < -PI * 0.5 {
      lower_lon += PI;
      if lower_lon > PI {
        lower_lon -= 2.0 * PI;
      }
      lower_lat = -PI - lower_lat;
    }
    let upper_point = GeoPoint::new(planet_model, upper_lat, upper_lon)?;
    let lower_point = GeoPoint::new(planet_model, lower_lat, lower_lon)?;

    let boundary = if (cutoff_angle - PI).abs() < Vector::MINIMUM_RESOLUTION {
      // The circle covers the whole planet.
      None
    } else {
      // Use the point with the longest XY projection to define the meridian plane.
      let normal_plane =
        Plane::construct_normalized_z_plane_from_points(&[&upper_point, &lower_point, &center])?
          .ok_or_else(|| LuceneError::illegal_state("Cannot construct circle normal plane"))?;
      // The cutting plane passes through both points. Its normal lies in
      // the meridian plane, and the center selects the interior side.
      let circle_plane = SidedPlane::construct_normalized_perpendicular_sided_plane(
        &center,
        &normal_plane,
        &upper_point,
        &lower_point,
      )?
      .ok_or_else(|| {
        LuceneError::illegal_argument(format!(
          "Couldn't construct circle plane, probably too small?  Cutoff angle = {}; \
           upperPoint = {upper_point}; lowerPoint = {lower_point}",
          format_java_float(cutoff_angle)
        ))
      })?;
      let recomputed_intersection_point = circle_plane
        .get_sample_intersection_point(planet_model, &normal_plane)?
        .ok_or_else(|| {
          LuceneError::illegal_argument(format!(
            "Couldn't construct intersection point, probably circle too small?  \
             Plane = {circle_plane}"
          ))
        })?;
      Some(CircleBoundary {
        circle_plane,
        edge_point: recomputed_intersection_point,
      })
    };
    Ok(Self {
      base,
      center,
      cutoff_angle,
      boundary,
    })
  }

  /// Reads the center latitude, center longitude and cutoff angle in that order.
  ///
  /// # Errors
  ///
  /// Propagates stream errors and errors from [`Self::new`].
  pub fn read<R: Read + ?Sized>(
    planet_model: Arc<PlanetModel>,
    input_stream: &mut R,
  ) -> Result<Self> {
    Self::new(
      planet_model,
      read_double(input_stream)?,
      read_double(input_stream)?,
      read_double(input_stream)?,
    )
  }
}

impl PlanetObject for GeoStandardCircle {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoBounds for GeoStandardCircle {}
impl GeoBaseBounds for GeoStandardCircle {}
impl GeoBaseShape for GeoStandardCircle {}
impl GeoMembershipShape for GeoStandardCircle {}
impl GeoBaseAreaShape for GeoStandardCircle {}
impl GeoCircle for GeoStandardCircle {}
impl GeoBaseCircle for GeoStandardCircle {}

impl SerializableObject for GeoStandardCircle {
  /// Writes the center coordinates and cutoff angle in radians.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    write_double(output_stream, self.center.get_latitude())?;
    write_double(output_stream, self.center.get_longitude())?;
    write_double(output_stream, self.cutoff_angle)
  }
}

impl GeoSizeable for GeoStandardCircle {
  type Center = GeoPoint;

  /// Returns the angle used to position the cutting plane.
  fn get_radius(&self) -> f64 {
    self.cutoff_angle
  }

  fn get_center(&self) -> &Self::Center {
    &self.center
  }
}

impl GeoDistance for GeoStandardCircle {
  fn compute_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    geo_base_distance_shape::compute_distance(self, distance_style, point)
  }

  fn compute_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    geo_base_distance_shape::compute_distance_xyz(self, distance_style, x, y, z)
  }

  fn compute_delta_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    geo_base_distance_shape::compute_delta_distance(self, distance_style, point)
  }

  fn compute_delta_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    geo_base_distance_shape::compute_delta_distance_xyz(self, distance_style, x, y, z)
  }
}

impl GeoDistanceShape for GeoStandardCircle {
  fn get_distance_bounds<B: Bounds, D: DistanceStyle>(
    &self,
    bounds: &mut B,
    distance_style: &D,
    distance_value: f64,
  ) -> Result<()> {
    geo_base_distance_shape::get_distance_bounds(self, bounds, distance_style, distance_value)
  }
}

impl GeoBaseDistanceShape for GeoStandardCircle {
  /// Measures an interior point's distance from the center.
  fn distance<D: DistanceStyle>(&self, distance_style: &D, x: f64, y: f64, z: f64) -> Result<f64> {
    Ok(distance_style.compute_distance_xyz(&self.center, x, y, z))
  }

  /// Uses the whole circle as a conservative bound for any distance limit.
  /// A tighter bound would depend on the distance style and the requested limit.
  fn distance_bounds<B: Bounds, D: DistanceStyle>(
    &self,
    bounds: &mut B,
    _distance_style: &D,
    _distance_value: f64,
  ) -> Result<()> {
    self.get_bounds(bounds)
  }
}

impl GeoOutsideDistance for GeoStandardCircle {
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

impl GeoBaseMembershipShape for GeoStandardCircle {
  /// Measures the distance to the cutting plane after the point has been
  /// classified as exterior. A whole-planet circle has no exterior points.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let boundary = self
      .boundary
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("A world circle has no boundary plane"))?;
    distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &boundary.circle_plane,
      x,
      y,
      z,
      Plane::NO_BOUNDS,
    )
  }
}

impl Membership for GeoStandardCircle {
  /// Tests the side of the plane directly, without computing a distance.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    let Some(boundary) = &self.boundary else {
      return Ok(true);
    };
    boundary.circle_plane.is_within(x, y, z)
  }
}

impl GeoShape for GeoStandardCircle {
  /// Returns one sample on the edge, or an empty slice for the whole planet.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    match &self.boundary {
      Some(boundary) => Cow::Borrowed(std::slice::from_ref(&boundary.edge_point)),
      None => Cow::Borrowed(Plane::NO_POINTS),
    }
  }

  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    let Some(boundary) = &self.boundary else {
      return Ok(false);
    };
    boundary.circle_plane.intersects(
      &self.base.planet_model,
      p,
      notable_points,
      Self::CIRCLE_POINTS,
      bounds,
      Plane::NO_BOUNDS,
    )
  }
}

impl GeoAreaShape for GeoStandardCircle {
  /// Tests the other shape against the entire circle plane.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    let Some(boundary) = &self.boundary else {
      return Ok(false);
    };
    geo_shape.intersects(
      &boundary.circle_plane,
      Self::CIRCLE_POINTS,
      Plane::NO_BOUNDS,
    )
  }
}

impl GeoArea for GeoStandardCircle {
  fn get_relationship<S: GeoShape>(&self, geo_shape: &S) -> Result<i32> {
    if self.boundary.is_none() {
      // As for GeoWorld, a shape with an edge lies within the world.
      // Two shapes without edges overlap.
      if !geo_shape.get_edge_points().is_empty() {
        return Ok(WITHIN);
      }
      return Ok(OVERLAPS);
    }
    geo_base_area_shape::get_relationship(self, geo_shape)
  }
}

impl Bounded for GeoStandardCircle {
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    geo_base_bounds::get_bounds(self, bounds)?;
    let Some(boundary) = &self.boundary else {
      // The planet's extreme points already cover the whole world.
      return Ok(());
    };
    bounds.add_point(&self.center);
    bounds.add_plane(
      &self.base.planet_model,
      &boundary.circle_plane,
      Plane::NO_BOUNDS,
    )?;
    Ok(())
  }
}

impl PartialEq for GeoStandardCircle {
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base
      && other.center == self.center
      && other.cutoff_angle == self.cutoff_angle
  }
}

impl GeoStandardCircle {
  /// Combines the planet and center hashes with the bits of the cutoff angle.
  pub fn hash_code(&self) -> i32 {
    let mut result = self.base.hash_code();
    result = result
      .wrapping_mul(31)
      .wrapping_add(self.center.hash_code());
    let temp = BitUtil::double_to_long_bits(self.cutoff_angle) as u64;
    result = result
      .wrapping_mul(31)
      .wrapping_add((temp ^ (temp >> 32)) as i32);
    result
  }
}

impl Hash for GeoStandardCircle {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.center.hash(state);
    CoreHelper::hash_bits_f64_for_primitive_eq(self.cutoff_angle).hash(state);
  }
}

impl Display for GeoStandardCircle {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "GeoStandardCircle: {{planetmodel={}, center={}, radius={}({})}}",
      self.base.planet_model,
      self.center,
      format_java_float(self.cutoff_angle),
      format_java_float(self.cutoff_angle * 180.0 / PI)
    )
  }
}
