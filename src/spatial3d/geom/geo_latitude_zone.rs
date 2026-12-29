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
use crate::core::util::error::lucene_error::Result;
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

/// A band between two parallels extending through all longitudes.
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug)]
pub struct GeoLatitudeZone {
  base: BasePlanetObject,
  /// Northern latitude in radians.
  top_lat: f64,
  /// Southern latitude in radians.
  bottom_lat: f64,
  /// Cosine of the northern latitude.
  cos_top_lat: f64,
  /// Cosine of the southern latitude.
  cos_bottom_lat: f64,
  /// Northern boundary, oriented toward the interior.
  top_plane: SidedPlane,
  /// Southern boundary, oriented toward the interior.
  bottom_plane: SidedPlane,
  /// An interior point on the prime meridian.
  interior_point: GeoPoint,
  /// One sample on each of the two disjoint parallels.
  edge_points: [GeoPoint; 2],
}

impl GeoLatitudeZone {
  /// A parallel has no endpoints to use as notable points.
  const PLANE_POINTS: &'static [GeoPoint] = Plane::NO_POINTS;

  /// Builds the band between `top_lat` and `bottom_lat` in radians.
  ///
  /// # Errors
  ///
  /// Returns an error if a boundary plane cannot be oriented using the midpoint of the band.
  pub fn new(planet_model: Arc<PlanetModel>, top_lat: f64, bottom_lat: f64) -> Result<Self> {
    let base = BasePlanetObject::new(planet_model);
    let planet_model = base.get_planet_model();

    let sin_top_lat = pxfm::f_sin(top_lat);
    let sin_bottom_lat = pxfm::f_sin(bottom_lat);
    let cos_top_lat = pxfm::f_cos(top_lat);
    let cos_bottom_lat = pxfm::f_cos(bottom_lat);
    // Choose a point midway between the latitude limits on the prime meridian.
    let middle_lat = (top_lat + bottom_lat) * 0.5;
    let sin_middle_lat = pxfm::f_sin(middle_lat);
    let interior_point = GeoPoint::from_sin_cos(
      planet_model,
      sin_middle_lat,
      0.0,
      (1.0 - sin_middle_lat * sin_middle_lat).sqrt(),
      1.0,
    );
    // The two parallels never intersect, so each needs its own representative edge point.
    let top_boundary_point = GeoPoint::from_sin_cos(
      planet_model,
      sin_top_lat,
      0.0,
      (1.0 - sin_top_lat * sin_top_lat).sqrt(),
      1.0,
    );
    let bottom_boundary_point = GeoPoint::from_sin_cos(
      planet_model,
      sin_bottom_lat,
      0.0,
      (1.0 - sin_bottom_lat * sin_bottom_lat).sqrt(),
      1.0,
    );
    let top_plane = SidedPlane::horizontal(&interior_point, planet_model, sin_top_lat)?;
    let bottom_plane = SidedPlane::horizontal(&interior_point, planet_model, sin_bottom_lat)?;
    let edge_points = [top_boundary_point, bottom_boundary_point];
    Ok(Self {
      base,
      top_lat,
      bottom_lat,
      cos_top_lat,
      cos_bottom_lat,
      top_plane,
      bottom_plane,
      interior_point,
      edge_points,
    })
  }

  /// Reads the top and bottom latitudes.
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

impl PlanetObject for GeoLatitudeZone {
  /// Returns the planet used to construct the boundary planes.
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoBounds for GeoLatitudeZone {}
impl GeoBaseBounds for GeoLatitudeZone {}
impl GeoBaseShape for GeoLatitudeZone {}
impl GeoMembershipShape for GeoLatitudeZone {}
impl GeoBaseAreaShape for GeoLatitudeZone {}
impl GeoBaseBBox for GeoLatitudeZone {}

impl SerializableObject for GeoLatitudeZone {
  /// Writes the top and bottom latitudes.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    write_double(output_stream, self.top_lat)?;
    write_double(output_stream, self.bottom_lat)
  }
}

impl GeoBBox for GeoLatitudeZone {
  type Expanded = GeoBBoxEnum;

  /// Expands the limits by `angle` radians and lets the new extent determine the box type.
  fn expand(&self, angle: f64) -> Result<Self::Expanded> {
    let new_top_lat = self.top_lat + angle;
    let new_bottom_lat = self.bottom_lat - angle;
    GeoBBoxFactory::make_geo_bbox(
      self.base.planet_model.clone(),
      new_top_lat,
      new_bottom_lat,
      -PI,
      PI,
    )
  }
}

impl Membership for GeoLatitudeZone {
  /// Requires the point to be below the top parallel and above the bottom parallel.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(self.top_plane.is_within(x, y, z)? && self.bottom_plane.is_within(x, y, z)?)
  }
}

impl GeoSizeable for GeoLatitudeZone {
  type Center = GeoPoint;

  /// Estimates the angular radius of a circle enclosing the zone about its center.
  /// Uses the full angular bound when the band straddles the equator.
  fn get_radius(&self) -> f64 {
    if self.top_lat > 0.0 && self.bottom_lat < 0.0 {
      return PI;
    }
    // The parallel nearest the equator has the larger cosine.
    let mut max_cos_lat = self.cos_top_lat;
    if max_cos_lat < self.cos_bottom_lat {
      max_cos_lat = self.cos_bottom_lat;
    }
    max_cos_lat * PI
  }

  /// Uses the midpoint latitude on the prime meridian.
  fn get_center(&self) -> &Self::Center {
    &self.interior_point
  }
}

impl GeoShape for GeoLatitudeZone {
  /// Returns one point on each disjoint boundary parallel.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Cow::Borrowed(&self.edge_points)
  }

  /// Tests the top parallel before the bottom, clipping each by the opposite plane.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    Ok(
      p.intersects(
        &self.base.planet_model,
        &self.top_plane,
        notable_points,
        Self::PLANE_POINTS,
        bounds,
        &[&self.bottom_plane],
      )? || p.intersects(
        &self.base.planet_model,
        &self.bottom_plane,
        notable_points,
        Self::PLANE_POINTS,
        bounds,
        &[&self.top_plane],
      )?,
    )
  }
}

impl GeoAreaShape for GeoLatitudeZone {
  /// Tests the boundary of `geo_shape` for a crossing. Containment alone need not give a crossing.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    Ok(
      geo_shape.intersects(&self.top_plane, Self::PLANE_POINTS, &[&self.bottom_plane])?
        || geo_shape.intersects(&self.bottom_plane, Self::PLANE_POINTS, &[&self.top_plane])?,
    )
  }
}

impl Bounded for GeoLatitudeZone {
  /// Adds both parallels without restricting longitude.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    geo_base_bounds::get_bounds(self, bounds)?;
    bounds
      .no_longitude_bound()
      .add_horizontal_plane(
        &self.base.planet_model,
        self.top_lat,
        &self.top_plane,
        Plane::NO_BOUNDS,
      )?
      .add_horizontal_plane(
        &self.base.planet_model,
        self.bottom_lat,
        &self.bottom_plane,
        Plane::NO_BOUNDS,
      )?;
    Ok(())
  }
}

impl GeoArea for GeoLatitudeZone {
  /// Classifies the two boundaries before testing for an intersection.
  fn get_relationship<S: GeoShape>(&self, path: &S) -> Result<i32> {
    geo_base_area_shape::get_relationship(self, path)
  }
}

impl GeoOutsideDistance for GeoLatitudeZone {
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

impl GeoBaseMembershipShape for GeoLatitudeZone {
  /// Takes the shorter distance to the two bounding parallels.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let top_distance = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.top_plane,
      x,
      y,
      z,
      &[&self.bottom_plane],
    )?;
    let bottom_distance = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.bottom_plane,
      x,
      y,
      z,
      &[&self.top_plane],
    )?;
    Ok(CoreHelper::min_f64(top_distance, bottom_distance))
  }
}

impl PartialEq for GeoLatitudeZone {
  /// Compares the planet first, then the two boundary points.
  fn eq(&self, other: &Self) -> bool {
    let [top_boundary_point, bottom_boundary_point] = &self.edge_points;
    let [other_top_boundary_point, other_bottom_boundary_point] = &other.edge_points;
    self.base == other.base
      && other_top_boundary_point == top_boundary_point
      && other_bottom_boundary_point == bottom_boundary_point
  }
}

impl GeoLatitudeZone {
  /// Computes the hash from the planet model and the defining boundary points.
  pub fn hash_code(&self) -> i32 {
    let [top_boundary_point, bottom_boundary_point] = &self.edge_points;
    let mut result = self.base.hash_code();
    result = result
      .wrapping_mul(31)
      .wrapping_add(top_boundary_point.hash_code());
    result = result
      .wrapping_mul(31)
      .wrapping_add(bottom_boundary_point.hash_code());
    result
  }
}

impl Hash for GeoLatitudeZone {
  /// Hashes the same fields as equality, treating signed zeros alike.
  fn hash<H: Hasher>(&self, state: &mut H) {
    let [top_boundary_point, bottom_boundary_point] = &self.edge_points;
    self.base.hash(state);
    top_boundary_point.hash(state);
    bottom_boundary_point.hash(state);
  }
}

impl Display for GeoLatitudeZone {
  /// Displays the defining angles in radians and degrees.
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "GeoLatitudeZone: {{planetmodel={}, toplat={}({}), bottomlat={}({})}}",
      self.base.planet_model,
      format_java_float(self.top_lat),
      format_java_float(self.top_lat * 180.0 / PI),
      format_java_float(self.bottom_lat),
      format_java_float(self.bottom_lat * 180.0 / PI)
    )
  }
}
