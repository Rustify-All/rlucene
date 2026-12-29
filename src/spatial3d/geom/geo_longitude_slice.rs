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
use crate::spatial3d::geom::geo_area::GeoArea;
use crate::spatial3d::geom::geo_area_shape::GeoAreaShape;
use crate::spatial3d::geom::geo_base_area_shape::{self, GeoBaseAreaShape};
use crate::spatial3d::geom::geo_base_bbox::GeoBaseBBox;
use crate::spatial3d::geom::geo_base_bounds::{self, GeoBaseBounds};
use crate::spatial3d::geom::geo_base_membership_shape::{self, GeoBaseMembershipShape};
use crate::spatial3d::geom::geo_base_shape::GeoBaseShape;
use crate::spatial3d::geom::geo_bbox::{GeoBBox, GeoBBoxEnum};
use crate::spatial3d::geom::geo_bbox_factory::GeoBBoxFactory;
use crate::spatial3d::geom::geo_bounds::GeoBounds;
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
use std::borrow::Cow;
use std::f64::consts::PI;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::sync::Arc;

/// A pole-to-pole slice spanning at most π radians of longitude.
/// For larger spans, use [`GeoWideLongitudeSlice`](super::geo_wide_longitude_slice::GeoWideLongitudeSlice).
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug)]
pub struct GeoLongitudeSlice {
  base: BasePlanetObject,
  /// Western longitude in radians, before unwrapping.
  left_lon: f64,
  /// Eastern longitude in radians, before unwrapping.
  right_lon: f64,
  /// Western boundary, oriented toward the interior.
  left_plane: SidedPlane,
  /// Eastern boundary, oriented toward the interior.
  right_plane: SidedPlane,
  /// Plane through the origin whose normal points to the middle longitude.
  backing_plane: SidedPlane,
  /// Equatorial point halfway between the bounding meridians.
  center_point: GeoPoint,
}

impl GeoLongitudeSlice {
  /// Builds the slice eastward from `left_lon` to `right_lon` in radians.
  ///
  /// # Errors
  ///
  /// Returns an error if an endpoint is outside ±π, the span exceeds π, or a plane has no defined side.
  #[allow(clippy::manual_range_contains)]
  pub fn new(planet_model: Arc<PlanetModel>, left_lon: f64, right_lon: f64) -> Result<Self> {
    let base = BasePlanetObject::new(planet_model);
    let planet_model = base.get_planet_model();

    if left_lon < -PI || left_lon > PI {
      return Err(LuceneError::illegal_argument("Left longitude out of range"));
    }
    if right_lon < -PI || right_lon > PI {
      return Err(LuceneError::illegal_argument(
        "Right longitude out of range",
      ));
    }
    let mut extent = right_lon - left_lon;
    if extent < 0.0 {
      extent += 2.0 * PI;
    }
    if extent > PI {
      return Err(LuceneError::illegal_argument(
        "Width of rectangle too great",
      ));
    }
    let sin_left_lon = pxfm::f_sin(left_lon);
    let cos_left_lon = pxfm::f_cos(left_lon);
    let sin_right_lon = pxfm::f_sin(right_lon);
    let cos_right_lon = pxfm::f_cos(right_lon);
    // Bring the midpoint back into the longitude range accepted by GeoPoint.
    // Unwrap the interval only for the midpoint. Keep the original right longitude.
    let original_right_lon = right_lon;
    let mut right_lon = right_lon;
    while left_lon > right_lon {
      right_lon += PI * 2.0;
    }
    let middle_lon = (left_lon + right_lon) * 0.5;
    let sin_middle_lon = pxfm::f_sin(middle_lon);
    let cos_middle_lon = pxfm::f_cos(middle_lon);
    let center_point =
      GeoPoint::from_sin_cos(planet_model, 0.0, sin_middle_lon, 1.0, cos_middle_lon);
    let left_plane = SidedPlane::vertical(&center_point, cos_left_lon, sin_left_lon)?;
    let right_plane = SidedPlane::vertical(&center_point, cos_right_lon, sin_right_lon)?;
    // The normal points toward the middle longitude. The plane passes through
    // the origin, so its constant term is zero.
    let backing_plane =
      SidedPlane::from_coefficients(&center_point, cos_middle_lon, sin_middle_lon, 0.0, 0.0)?;
    Ok(Self {
      base,
      left_lon,
      right_lon: original_right_lon,
      left_plane,
      right_plane,
      backing_plane,
      center_point,
    })
  }

  /// Reads the original left and right longitudes.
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
    )
  }
}

impl PlanetObject for GeoLongitudeSlice {
  /// Returns the planet used to construct the boundary planes.
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoBounds for GeoLongitudeSlice {}
impl GeoBaseBounds for GeoLongitudeSlice {}
impl GeoBaseShape for GeoLongitudeSlice {}
impl GeoMembershipShape for GeoLongitudeSlice {}
impl GeoBaseAreaShape for GeoLongitudeSlice {}
impl GeoBaseBBox for GeoLongitudeSlice {}

impl SerializableObject for GeoLongitudeSlice {
  /// Writes the original left and right longitudes.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    write_double(output_stream, self.left_lon)?;
    write_double(output_stream, self.right_lon)
  }
}

impl GeoBBox for GeoLongitudeSlice {
  type Expanded = GeoBBoxEnum;

  /// Expands the limits by `angle` radians and lets the new extent determine the box type.
  fn expand(&self, angle: f64) -> Result<Self::Expanded> {
    // Once the expanded span reaches a full turn, all longitudes are included.
    let mut current_lon_span = self.right_lon - self.left_lon;
    if current_lon_span < 0.0 {
      current_lon_span += PI * 2.0;
    }
    let mut new_left_lon = self.left_lon - angle;
    let mut new_right_lon = self.right_lon + angle;
    if current_lon_span + 2.0 * angle >= PI * 2.0 {
      new_left_lon = -PI;
      new_right_lon = PI;
    }
    GeoBBoxFactory::make_geo_bbox(
      self.base.planet_model.clone(),
      PI * 0.5,
      -PI * 0.5,
      new_left_lon,
      new_right_lon,
    )
  }
}

impl Membership for GeoLongitudeSlice {
  /// Checks the backing plane before the two meridian bounds.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(
      self.backing_plane.is_within(x, y, z)?
        && self.left_plane.is_within(x, y, z)?
        && self.right_plane.is_within(x, y, z)?,
    )
  }
}

impl GeoSizeable for GeoLongitudeSlice {
  type Center = GeoPoint;

  /// Uses the greater of the angular distance to a pole and half the longitude span.
  fn get_radius(&self) -> f64 {
    let mut extent = self.right_lon - self.left_lon;
    if extent < 0.0 {
      extent += PI * 2.0;
    }
    CoreHelper::max_f64(PI * 0.5, extent * 0.5)
  }

  /// Returns the equatorial midpoint of the eastward span.
  fn get_center(&self) -> &Self::Center {
    &self.center_point
  }
}

impl GeoShape for GeoLongitudeSlice {
  /// Returns the north pole, shared by both meridians.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Cow::Borrowed(std::slice::from_ref(&self.base.planet_model.north_pole))
  }

  /// Tests the left meridian first and clips each meridian by the other.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    let plane_points = [
      &self.base.planet_model.north_pole,
      &self.base.planet_model.south_pole,
    ];
    Ok(
      p.intersects(
        &self.base.planet_model,
        &self.left_plane,
        notable_points,
        &plane_points,
        bounds,
        &[&self.right_plane],
      )? || p.intersects(
        &self.base.planet_model,
        &self.right_plane,
        notable_points,
        &plane_points,
        bounds,
        &[&self.left_plane],
      )?,
    )
  }
}

impl GeoAreaShape for GeoLongitudeSlice {
  /// Tests the boundary of `geo_shape` for a crossing. Containment alone need not give a crossing.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    let plane_points = [
      &self.base.planet_model.north_pole,
      &self.base.planet_model.south_pole,
    ];
    Ok(
      geo_shape.intersects(&self.left_plane, &plane_points, &[&self.right_plane])?
        || geo_shape.intersects(&self.right_plane, &plane_points, &[&self.left_plane])?,
    )
  }
}

impl Bounded for GeoLongitudeSlice {
  /// Clips each meridian by the other before adding the poles.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    geo_base_bounds::get_bounds(self, bounds)?;
    bounds
      .add_vertical_plane(
        &self.base.planet_model,
        self.left_lon,
        &self.left_plane,
        &[&self.right_plane],
      )?
      .add_vertical_plane(
        &self.base.planet_model,
        self.right_lon,
        &self.right_plane,
        &[&self.left_plane],
      )?
      // Omit the intersection of the two meridian planes. The points below
      // account for the endpoints of the bounded edges.
      .add_point(&self.base.planet_model.north_pole)
      .add_point(&self.base.planet_model.south_pole);
    Ok(())
  }
}

impl GeoArea for GeoLongitudeSlice {
  /// Classifies the two boundaries before testing for an intersection.
  fn get_relationship<S: GeoShape>(&self, path: &S) -> Result<i32> {
    geo_base_area_shape::get_relationship(self, path)
  }
}

impl GeoOutsideDistance for GeoLongitudeSlice {
  /// Measures from a surface point using its Cartesian coordinates.
  fn compute_outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    geo_base_membership_shape::compute_outside_distance(self, distance_style, point)
  }

  /// Returns zero inside the shape and measures from the nearest boundary otherwise.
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

impl GeoBaseMembershipShape for GeoLongitudeSlice {
  /// Compares the two polar distances with the distances to the bounded meridians.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let left_distance = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.left_plane,
      x,
      y,
      z,
      &[&self.right_plane],
    )?;
    let right_distance = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.right_plane,
      x,
      y,
      z,
      &[&self.left_plane],
    )?;
    let north_distance =
      distance_style.compute_distance_xyz(&self.base.planet_model.north_pole, x, y, z);
    let south_distance =
      distance_style.compute_distance_xyz(&self.base.planet_model.south_pole, x, y, z);
    Ok(CoreHelper::min_f64(
      CoreHelper::min_f64(north_distance, south_distance),
      CoreHelper::min_f64(left_distance, right_distance),
    ))
  }
}

impl PartialEq for GeoLongitudeSlice {
  /// Compares the planet first, then the defining angles.
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base && other.left_lon == self.left_lon && other.right_lon == self.right_lon
  }
}

impl GeoLongitudeSlice {
  /// Combines the planet hash with the original angle bits using wrapping arithmetic.
  pub fn hash_code(&self) -> i32 {
    let mut result = self.base.hash_code();
    let temp = BitUtil::double_to_long_bits(self.left_lon) as u64;
    result = result
      .wrapping_mul(31)
      .wrapping_add((temp ^ (temp >> 32)) as i32);
    let temp = BitUtil::double_to_long_bits(self.right_lon) as u64;
    result = result
      .wrapping_mul(31)
      .wrapping_add((temp ^ (temp >> 32)) as i32);
    result
  }
}

impl Hash for GeoLongitudeSlice {
  /// Hashes the same fields as equality, treating signed zeros alike.
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    CoreHelper::hash_bits_f64_for_primitive_eq(self.left_lon).hash(state);
    CoreHelper::hash_bits_f64_for_primitive_eq(self.right_lon).hash(state);
  }
}

impl Display for GeoLongitudeSlice {
  /// Displays the defining angles in radians and degrees.
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "GeoLongitudeSlice: {{planetmodel={}, leftlon={}({}), rightlon={}({})}}",
      self.base.planet_model,
      format_java_float(self.left_lon),
      format_java_float(self.left_lon * 180.0 / PI),
      format_java_float(self.right_lon),
      format_java_float(self.right_lon * 180.0 / PI)
    )
  }
}
