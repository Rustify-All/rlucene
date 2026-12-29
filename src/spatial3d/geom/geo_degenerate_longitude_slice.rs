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
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, GeoArea, OVERLAPS};
use crate::spatial3d::geom::geo_area_shape::GeoAreaShape;
use crate::spatial3d::geom::geo_base_area_shape::GeoBaseAreaShape;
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

/// A single meridian running from the north pole to the south pole.
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug)]
pub struct GeoDegenerateLongitudeSlice {
  base: BasePlanetObject,
  /// Longitude of the meridian in radians.
  longitude: f64,
  /// Selects the requested meridian and excludes its antipodal half.
  bounding_plane: SidedPlane,
  /// Vertical plane through the meridian and its antipode.
  plane: Plane,
  /// Equatorial point on the meridian.
  interior_point: GeoPoint,
}

impl GeoDegenerateLongitudeSlice {
  /// Builds the meridian at `longitude` in radians.
  ///
  /// # Errors
  ///
  /// Returns an error if the longitude is outside ±π or the bounding plane has no defined side.
  #[allow(clippy::manual_range_contains)]
  pub fn new(planet_model: Arc<PlanetModel>, longitude: f64) -> Result<Self> {
    let base = BasePlanetObject::new(planet_model);
    let planet_model = base.get_planet_model();

    if longitude < -PI || longitude > PI {
      return Err(LuceneError::illegal_argument("Longitude out of range"));
    }
    let sin_longitude = pxfm::f_sin(longitude);
    let cos_longitude = pxfm::f_cos(longitude);
    let plane = Plane::vertical(cos_longitude, sin_longitude);
    let interior_point =
      GeoPoint::from_sin_cos(planet_model, 0.0, sin_longitude, 1.0, cos_longitude);
    // Keep the side of the perpendicular plane containing (0, longitude).
    let bounding_plane = SidedPlane::vertical(&interior_point, -sin_longitude, cos_longitude)?;
    Ok(Self {
      base,
      longitude,
      bounding_plane,
      plane,
      interior_point,
    })
  }

  /// Reads the longitude of the meridian.
  ///
  /// # Errors
  ///
  /// Propagates stream errors and errors from [`Self::new`].
  pub fn read<R: Read + ?Sized>(
    planet_model: Arc<PlanetModel>,
    input_stream: &mut R,
  ) -> Result<Self> {
    Self::new(planet_model, read_double(input_stream)?)
  }
}

impl PlanetObject for GeoDegenerateLongitudeSlice {
  /// Returns the planet used to construct the boundary planes.
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoBounds for GeoDegenerateLongitudeSlice {}
impl GeoBaseBounds for GeoDegenerateLongitudeSlice {}
impl GeoBaseShape for GeoDegenerateLongitudeSlice {}
impl GeoMembershipShape for GeoDegenerateLongitudeSlice {}
impl GeoBaseAreaShape for GeoDegenerateLongitudeSlice {}
impl GeoBaseBBox for GeoDegenerateLongitudeSlice {}

impl SerializableObject for GeoDegenerateLongitudeSlice {
  /// Writes the longitude of the meridian.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    write_double(output_stream, self.longitude)
  }
}

impl GeoBBox for GeoDegenerateLongitudeSlice {
  type Expanded = GeoBBoxEnum;

  /// Expands the limits by `angle` radians and lets the new extent determine the box type.
  fn expand(&self, angle: f64) -> Result<Self::Expanded> {
    // Once the expanded span reaches a full turn, all longitudes are included.
    let mut new_left_lon = self.longitude - angle;
    let mut new_right_lon = self.longitude + angle;
    let current_lon_span = 2.0 * angle;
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

impl Membership for GeoDegenerateLongitudeSlice {
  /// Tests the meridian plane first, then excludes the opposite meridian.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(self.plane.evaluate_is_zero_xyz(x, y, z) && self.bounding_plane.is_within(x, y, z)?)
  }
}

impl GeoSizeable for GeoDegenerateLongitudeSlice {
  type Center = GeoPoint;

  /// Returns the angle from the equator to either pole.
  fn get_radius(&self) -> f64 {
    PI * 0.5
  }

  /// Uses the equatorial point on the meridian.
  fn get_center(&self) -> &Self::Center {
    &self.interior_point
  }
}

impl GeoShape for GeoDegenerateLongitudeSlice {
  /// Returns the equatorial sample on the meridian.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Cow::Borrowed(std::slice::from_ref(&self.interior_point))
  }

  /// Tests the meridian between the poles, excluding its opposite half.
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
    p.intersects(
      &self.base.planet_model,
      &self.plane,
      notable_points,
      &plane_points,
      bounds,
      &[&self.bounding_plane],
    )
  }
}

impl GeoAreaShape for GeoDegenerateLongitudeSlice {
  /// Tests the boundary of `geo_shape` for a crossing. Containment alone need not give a crossing.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    let plane_points = [
      &self.base.planet_model.north_pole,
      &self.base.planet_model.south_pole,
    ];
    geo_shape.intersects(&self.plane, &plane_points, &[&self.bounding_plane])
  }
}

impl Bounded for GeoDegenerateLongitudeSlice {
  /// Adds the meridian, then the north and south poles.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    geo_base_bounds::get_bounds(self, bounds)?;
    bounds
      .add_vertical_plane(
        &self.base.planet_model,
        self.longitude,
        &self.plane,
        &[&self.bounding_plane],
      )?
      .add_point(&self.base.planet_model.north_pole)
      .add_point(&self.base.planet_model.south_pole);
    Ok(())
  }
}

impl GeoArea for GeoDegenerateLongitudeSlice {
  /// Checks for a crossing before testing whether `path` contains a representative point.
  fn get_relationship<S: GeoShape>(&self, path: &S) -> Result<i32> {
    if self.intersects_shape(path)? {
      return Ok(OVERLAPS);
    }
    if path.is_within_vector(&self.interior_point)? {
      return Ok(CONTAINS);
    }
    Ok(DISJOINT)
  }
}

impl GeoOutsideDistance for GeoDegenerateLongitudeSlice {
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

impl GeoBaseMembershipShape for GeoDegenerateLongitudeSlice {
  /// Takes the least distance to the meridian and its two poles.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let distance = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.plane,
      x,
      y,
      z,
      &[&self.bounding_plane],
    )?;
    let north_distance =
      distance_style.compute_distance_xyz(&self.base.planet_model.north_pole, x, y, z);
    let south_distance =
      distance_style.compute_distance_xyz(&self.base.planet_model.south_pole, x, y, z);
    Ok(CoreHelper::min_f64(
      distance,
      CoreHelper::min_f64(north_distance, south_distance),
    ))
  }
}

impl PartialEq for GeoDegenerateLongitudeSlice {
  /// Compares the planet first, then the defining angles.
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base && other.longitude == self.longitude
  }
}

impl GeoDegenerateLongitudeSlice {
  /// Combines the planet hash with the original angle bits using wrapping arithmetic.
  pub fn hash_code(&self) -> i32 {
    let mut result = self.base.hash_code();
    let temp = BitUtil::double_to_long_bits(self.longitude) as u64;
    result = result
      .wrapping_mul(31)
      .wrapping_add((temp ^ (temp >> 32)) as i32);
    result
  }
}

impl Hash for GeoDegenerateLongitudeSlice {
  /// Hashes the same fields as equality, treating signed zeros alike.
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    CoreHelper::hash_bits_f64_for_primitive_eq(self.longitude).hash(state);
  }
}

impl Display for GeoDegenerateLongitudeSlice {
  /// Displays the defining angles in radians and degrees.
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "GeoDegenerateLongitudeSlice: {{planetmodel={}, longitude={}({})}}",
      self.base.planet_model,
      format_java_float(self.longitude),
      format_java_float(self.longitude * 180.0 / PI)
    )
  }
}
