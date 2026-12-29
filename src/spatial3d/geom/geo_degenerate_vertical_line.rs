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

/// A segment of a meridian bounded by two parallels.
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug)]
pub struct GeoDegenerateVerticalLine {
  base: BasePlanetObject,
  /// Northern latitude in radians.
  top_lat: f64,
  /// Southern latitude in radians.
  bottom_lat: f64,
  /// Longitude of the meridian in radians.
  longitude: f64,
  /// Northern boundary, oriented toward the interior.
  top_plane: SidedPlane,
  /// Southern boundary, oriented toward the interior.
  bottom_plane: SidedPlane,
  /// Selects the requested meridian and excludes its antipodal half.
  bounding_plane: SidedPlane,
  /// Vertical plane through the meridian and its antipode.
  plane: Plane,
  /// Upper and lower endpoints on the meridian.
  plane_points: [GeoPoint; 2],
  /// Midpoint of the segment.
  center_point: GeoPoint,
}

impl GeoDegenerateVerticalLine {
  /// Builds the segment at `longitude` between `top_lat` and `bottom_lat` in radians.
  /// Latitudes must lie in `[-π/2, π/2]` and longitudes in `[-π, π]`.
  ///
  /// # Errors
  ///
  /// Returns an error if a coordinate is out of range, the top lies below the bottom, or a plane
  /// has no defined side.
  #[allow(clippy::manual_range_contains)]
  pub fn new(
    planet_model: Arc<PlanetModel>,
    top_lat: f64,
    bottom_lat: f64,
    longitude: f64,
  ) -> Result<Self> {
    let base = BasePlanetObject::new(planet_model);
    let planet_model = base.get_planet_model();

    if top_lat > PI * 0.5 || top_lat < -PI * 0.5 {
      return Err(LuceneError::illegal_argument("Top latitude out of range"));
    }
    if bottom_lat > PI * 0.5 || bottom_lat < -PI * 0.5 {
      return Err(LuceneError::illegal_argument(
        "Bottom latitude out of range",
      ));
    }
    if top_lat < bottom_lat {
      return Err(LuceneError::illegal_argument(
        "Top latitude less than bottom latitude",
      ));
    }
    if longitude < -PI || longitude > PI {
      return Err(LuceneError::illegal_argument("Longitude out of range"));
    }
    let sin_top_lat = pxfm::f_sin(top_lat);
    let cos_top_lat = pxfm::f_cos(top_lat);
    let sin_bottom_lat = pxfm::f_sin(bottom_lat);
    let cos_bottom_lat = pxfm::f_cos(bottom_lat);
    let sin_longitude = pxfm::f_sin(longitude);
    let cos_longitude = pxfm::f_cos(longitude);
    // Preserve the supplied angles at the two endpoints.
    let uhc = GeoPoint::from_sin_cos_with_lat_lon(
      planet_model,
      sin_top_lat,
      sin_longitude,
      cos_top_lat,
      cos_longitude,
      top_lat,
      longitude,
    )?;
    let lhc = GeoPoint::from_sin_cos_with_lat_lon(
      planet_model,
      sin_bottom_lat,
      sin_longitude,
      cos_bottom_lat,
      cos_longitude,
      bottom_lat,
      longitude,
    )?;
    let plane = Plane::vertical(cos_longitude, sin_longitude);
    let middle_lat = (top_lat + bottom_lat) * 0.5;
    let sin_middle_lat = pxfm::f_sin(middle_lat);
    let cos_middle_lat = pxfm::f_cos(middle_lat);
    let center_point = GeoPoint::from_sin_cos(
      planet_model,
      sin_middle_lat,
      sin_longitude,
      cos_middle_lat,
      cos_longitude,
    );
    let top_plane = SidedPlane::horizontal(&lhc, planet_model, sin_top_lat)?;
    let bottom_plane = SidedPlane::horizontal(&uhc, planet_model, sin_bottom_lat)?;
    debug_assert!(top_plane.is_within_vector(&center_point)?);
    debug_assert!(bottom_plane.is_within_vector(&center_point)?);
    let bounding_plane = SidedPlane::vertical(&center_point, -sin_longitude, cos_longitude)?;
    let plane_points = [uhc, lhc];
    Ok(Self {
      base,
      top_lat,
      bottom_lat,
      longitude,
      top_plane,
      bottom_plane,
      bounding_plane,
      plane,
      plane_points,
      center_point,
    })
  }

  /// Reads the top and bottom latitudes, then the longitude.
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

impl PlanetObject for GeoDegenerateVerticalLine {
  /// Returns the planet used to construct the boundary planes.
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoBounds for GeoDegenerateVerticalLine {}
impl GeoBaseBounds for GeoDegenerateVerticalLine {}
impl GeoBaseShape for GeoDegenerateVerticalLine {}
impl GeoMembershipShape for GeoDegenerateVerticalLine {}
impl GeoBaseAreaShape for GeoDegenerateVerticalLine {}
impl GeoBaseBBox for GeoDegenerateVerticalLine {}

impl SerializableObject for GeoDegenerateVerticalLine {
  /// Writes the top and bottom latitudes, then the longitude.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    write_double(output_stream, self.top_lat)?;
    write_double(output_stream, self.bottom_lat)?;
    write_double(output_stream, self.longitude)
  }
}

impl GeoBBox for GeoDegenerateVerticalLine {
  type Expanded = GeoBBoxEnum;

  /// Expands the limits by `angle` radians and lets the new extent determine the box type.
  fn expand(&self, angle: f64) -> Result<Self::Expanded> {
    let new_top_lat = self.top_lat + angle;
    let new_bottom_lat = self.bottom_lat - angle;
    let mut new_left_lon = self.longitude - angle;
    let mut new_right_lon = self.longitude + angle;
    let current_lon_span = 2.0 * angle;
    if current_lon_span + 2.0 * angle >= PI * 2.0 {
      new_left_lon = -PI;
      new_right_lon = PI;
    }
    GeoBBoxFactory::make_geo_bbox(
      self.base.planet_model.clone(),
      new_top_lat,
      new_bottom_lat,
      new_left_lon,
      new_right_lon,
    )
  }
}

impl Membership for GeoDegenerateVerticalLine {
  /// Checks the meridian plane and its selected half before the latitude limits.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(
      self.plane.evaluate_is_zero_xyz(x, y, z)
        && self.bounding_plane.is_within(x, y, z)?
        && self.top_plane.is_within(x, y, z)?
        && self.bottom_plane.is_within(x, y, z)?,
    )
  }
}

impl GeoSizeable for GeoDegenerateVerticalLine {
  type Center = GeoPoint;

  /// Uses the farther of the two endpoints.
  fn get_radius(&self) -> f64 {
    let [uhc, lhc] = &self.plane_points;
    let top_angle = self.center_point.arc_distance(uhc);
    let bottom_angle = self.center_point.arc_distance(lhc);
    CoreHelper::max_f64(top_angle, bottom_angle)
  }

  /// Returns the point midway between the endpoint latitudes.
  fn get_center(&self) -> &Self::Center {
    &self.center_point
  }
}

impl GeoShape for GeoDegenerateVerticalLine {
  /// Returns the midpoint of the meridian segment.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Cow::Borrowed(std::slice::from_ref(&self.center_point))
  }

  /// Tests the selected half of the meridian between its endpoint latitudes.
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
      &self.plane_points,
      bounds,
      &[&self.bounding_plane, &self.top_plane, &self.bottom_plane],
    )
  }
}

impl GeoAreaShape for GeoDegenerateVerticalLine {
  /// Tests the boundary of `geo_shape` for a crossing. Containment alone need not give a crossing.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    geo_shape.intersects(
      &self.plane,
      &self.plane_points,
      &[&self.bounding_plane, &self.top_plane, &self.bottom_plane],
    )
  }
}

impl Bounded for GeoDegenerateVerticalLine {
  /// Adds the clipped meridian followed by the upper and lower endpoints.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    let [uhc, lhc] = &self.plane_points;
    geo_base_bounds::get_bounds(self, bounds)?;
    bounds
      .add_vertical_plane(
        &self.base.planet_model,
        self.longitude,
        &self.plane,
        &[&self.bounding_plane, &self.top_plane, &self.bottom_plane],
      )?
      .add_point(uhc)
      .add_point(lhc);
    Ok(())
  }
}

impl GeoArea for GeoDegenerateVerticalLine {
  /// Checks for a crossing before testing whether `path` contains a representative point.
  fn get_relationship<S: GeoShape>(&self, path: &S) -> Result<i32> {
    // eprintln!("Relationship of {self} to {path:p}");
    if self.intersects_shape(path)? {
      // eprintln!("overlaps");
      return Ok(OVERLAPS);
    }
    if path.is_within_vector(&self.center_point)? {
      // eprintln!("contains");
      return Ok(CONTAINS);
    }
    // eprintln!("disjoint");
    Ok(DISJOINT)
  }
}

impl GeoOutsideDistance for GeoDegenerateVerticalLine {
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

impl GeoBaseMembershipShape for GeoDegenerateVerticalLine {
  /// Compares the distance to the meridian segment with both endpoint distances.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let [uhc, lhc] = &self.plane_points;
    // For distance, apply the two endpoint bounds before the meridian constraint.
    let distance = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.plane,
      x,
      y,
      z,
      &[&self.top_plane, &self.bottom_plane, &self.bounding_plane],
    )?;
    let uhc_distance = distance_style.compute_distance_xyz(uhc, x, y, z);
    let lhc_distance = distance_style.compute_distance_xyz(lhc, x, y, z);
    Ok(CoreHelper::min_f64(
      distance,
      CoreHelper::min_f64(uhc_distance, lhc_distance),
    ))
  }
}

impl PartialEq for GeoDegenerateVerticalLine {
  /// Compares the planet first, then the two endpoints.
  fn eq(&self, other: &Self) -> bool {
    let [uhc, lhc] = &self.plane_points;
    let [other_uhc, other_lhc] = &other.plane_points;
    self.base == other.base && other_uhc == uhc && other_lhc == lhc
  }
}

impl GeoDegenerateVerticalLine {
  /// Computes the hash from the planet model and the defining endpoints.
  pub fn hash_code(&self) -> i32 {
    let [uhc, lhc] = &self.plane_points;
    let mut result = self.base.hash_code();
    result = result.wrapping_mul(31).wrapping_add(uhc.hash_code());
    result = result.wrapping_mul(31).wrapping_add(lhc.hash_code());
    result
  }
}

impl Hash for GeoDegenerateVerticalLine {
  /// Hashes the same fields as equality, treating signed zeros alike.
  fn hash<H: Hasher>(&self, state: &mut H) {
    let [uhc, lhc] = &self.plane_points;
    self.base.hash(state);
    uhc.hash(state);
    lhc.hash(state);
  }
}

impl Display for GeoDegenerateVerticalLine {
  /// Displays the defining angles in radians and degrees.
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "GeoDegenerateVerticalLine: {{longitude={}({}), toplat={}({}), bottomlat={}({})}}",
      format_java_float(self.longitude),
      format_java_float(self.longitude * 180.0 / PI),
      format_java_float(self.top_lat),
      format_java_float(self.top_lat * 180.0 / PI),
      format_java_float(self.bottom_lat),
      format_java_float(self.bottom_lat * 180.0 / PI)
    )
  }
}
