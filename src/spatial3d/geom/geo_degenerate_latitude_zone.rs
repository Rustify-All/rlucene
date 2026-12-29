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
use crate::core::util::error::lucene_error::Result;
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
use std::borrow::Cow;
use std::f64::consts::PI;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::sync::Arc;

/// A single parallel with no longitude limits.
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug)]
pub struct GeoDegenerateLatitudeZone {
  base: BasePlanetObject,
  /// Latitude of the parallel in radians.
  latitude: f64,
  /// Sine of the latitude used in the Cartesian membership test.
  sin_latitude: f64,
  /// Horizontal plane through the parallel.
  plane: Plane,
  /// An interior point on the prime meridian.
  interior_point: GeoPoint,
}

impl GeoDegenerateLatitudeZone {
  /// A parallel has no endpoints to use as notable points.
  const PLANE_POINTS: &'static [GeoPoint] = Plane::NO_POINTS;

  /// Builds the parallel at `latitude` in radians.
  pub fn new(planet_model: Arc<PlanetModel>, latitude: f64) -> Self {
    let base = BasePlanetObject::new(planet_model);
    let planet_model = base.get_planet_model();

    let sin_latitude = pxfm::f_sin(latitude);
    let cos_latitude = pxfm::f_cos(latitude);
    let plane = Plane::horizontal(planet_model, sin_latitude);
    let interior_point = GeoPoint::from_sin_cos(planet_model, sin_latitude, 0.0, cos_latitude, 1.0);
    Self {
      base,
      latitude,
      sin_latitude,
      plane,
      interior_point,
    }
  }

  /// Reads the latitude of the parallel.
  ///
  /// # Errors
  ///
  /// Propagates stream errors.
  pub fn read<R: Read + ?Sized>(
    planet_model: Arc<PlanetModel>,
    input_stream: &mut R,
  ) -> Result<Self> {
    Ok(Self::new(planet_model, read_double(input_stream)?))
  }
}

impl PlanetObject for GeoDegenerateLatitudeZone {
  /// Returns the planet used to construct the boundary planes.
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoBounds for GeoDegenerateLatitudeZone {}
impl GeoBaseBounds for GeoDegenerateLatitudeZone {}
impl GeoBaseShape for GeoDegenerateLatitudeZone {}
impl GeoMembershipShape for GeoDegenerateLatitudeZone {}
impl GeoBaseAreaShape for GeoDegenerateLatitudeZone {}
impl GeoBaseBBox for GeoDegenerateLatitudeZone {}

impl SerializableObject for GeoDegenerateLatitudeZone {
  /// Writes the latitude of the parallel.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    write_double(output_stream, self.latitude)
  }
}

impl GeoBBox for GeoDegenerateLatitudeZone {
  type Expanded = GeoBBoxEnum;

  /// Expands the limits by `angle` radians and lets the new extent determine the box type.
  fn expand(&self, angle: f64) -> Result<Self::Expanded> {
    let new_top_lat = self.latitude + angle;
    let new_bottom_lat = self.latitude - angle;
    GeoBBoxFactory::make_geo_bbox(
      self.base.planet_model.clone(),
      new_top_lat,
      new_bottom_lat,
      -PI,
      PI,
    )
  }
}

impl Membership for GeoDegenerateLatitudeZone {
  /// Compares z directly with the sine of the latitude using a tolerance of 1e-10.
  fn is_within(&self, _x: f64, _y: f64, z: f64) -> Result<bool> {
    Ok((z - self.sin_latitude).abs() < 1e-10)
  }
}

impl GeoSizeable for GeoDegenerateLatitudeZone {
  type Center = GeoPoint;

  /// Returns π for the complete parallel.
  fn get_radius(&self) -> f64 {
    PI
  }

  /// Arbitrarily uses the point at longitude zero on the parallel.
  fn get_center(&self) -> &Self::Center {
    &self.interior_point
  }
}

impl GeoShape for GeoDegenerateLatitudeZone {
  /// Returns the center as the sample on the parallel.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Cow::Borrowed(std::slice::from_ref(&self.interior_point))
  }

  /// Tests the full parallel with the supplied membership constraints.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    p.intersects(
      &self.base.planet_model,
      &self.plane,
      notable_points,
      Self::PLANE_POINTS,
      bounds,
      Plane::NO_BOUNDS,
    )
  }
}

impl GeoAreaShape for GeoDegenerateLatitudeZone {
  /// Tests the boundary of `geo_shape` for a crossing. Containment alone need not give a crossing.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    geo_shape.intersects(&self.plane, Self::PLANE_POINTS, Plane::NO_BOUNDS)
  }
}

impl Bounded for GeoDegenerateLatitudeZone {
  /// Adds the single parallel without restricting longitude.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    geo_base_bounds::get_bounds(self, bounds)?;
    bounds.no_longitude_bound().add_horizontal_plane(
      &self.base.planet_model,
      self.latitude,
      &self.plane,
      Plane::NO_BOUNDS,
    )?;
    Ok(())
  }
}

impl GeoArea for GeoDegenerateLatitudeZone {
  /// Checks for a crossing before testing whether `path` contains a representative point.
  fn get_relationship<S: GeoShape>(&self, path: &S) -> Result<i32> {
    // A full parallel has no endpoints. Test for crossings before sampling the edge.
    // println!("latitude={} path={path:p}", self.latitude);
    if self.intersects_shape(path)? {
      return Ok(OVERLAPS);
    }
    if path.is_within_vector(&self.interior_point)? {
      return Ok(CONTAINS);
    }
    Ok(DISJOINT)
  }
}

impl GeoOutsideDistance for GeoDegenerateLatitudeZone {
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

impl GeoBaseMembershipShape for GeoDegenerateLatitudeZone {
  /// Measures the distance to the plane of the parallel.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.plane,
      x,
      y,
      z,
      Plane::NO_BOUNDS,
    )
  }
}

impl PartialEq for GeoDegenerateLatitudeZone {
  /// Compares the planet first, then the defining angles.
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base && other.latitude == self.latitude
  }
}

impl GeoDegenerateLatitudeZone {
  /// Combines the planet hash with the original angle bits using wrapping arithmetic.
  pub fn hash_code(&self) -> i32 {
    let mut result = self.base.hash_code();
    let temp = BitUtil::double_to_long_bits(self.latitude) as u64;
    result = result
      .wrapping_mul(31)
      .wrapping_add((temp ^ (temp >> 32)) as i32);
    result
  }
}

impl Hash for GeoDegenerateLatitudeZone {
  /// Hashes the same fields as equality, treating signed zeros alike.
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    CoreHelper::hash_bits_f64_for_primitive_eq(self.latitude).hash(state);
  }
}

impl Display for GeoDegenerateLatitudeZone {
  /// Displays the defining angles in radians and degrees.
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "GeoDegenerateLatitudeZone: {{planetmodel={}, lat={}({})}}",
      self.base.planet_model,
      format_java_float(self.latitude),
      format_java_float(self.latitude * 180.0 / PI)
    )
  }
}
