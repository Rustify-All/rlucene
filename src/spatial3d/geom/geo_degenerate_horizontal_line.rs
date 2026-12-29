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

/// A segment of a parallel spanning at most π radians of longitude.
/// For larger spans, use [`GeoWideDegenerateHorizontalLine`](super::geo_wide_degenerate_horizontal_line::GeoWideDegenerateHorizontalLine).
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug)]
pub struct GeoDegenerateHorizontalLine {
  base: BasePlanetObject,
  /// Latitude of the parallel in radians.
  latitude: f64,
  /// Western longitude in radians, before unwrapping.
  left_lon: f64,
  /// Eastern longitude in radians, before unwrapping.
  right_lon: f64,
  /// Horizontal plane through the parallel.
  plane: Plane,
  /// Western boundary, oriented toward the interior.
  left_plane: SidedPlane,
  /// Eastern boundary, oriented toward the interior.
  right_plane: SidedPlane,
  /// Left and right endpoints on the parallel.
  plane_points: [GeoPoint; 2],
  /// Midpoint of the segment.
  center_point: GeoPoint,
}

impl GeoDegenerateHorizontalLine {
  /// Builds the segment at `latitude` from `left_lon` east to `right_lon` in radians.
  /// Latitudes must lie in `[-π/2, π/2]` and longitudes in `[-π, π]`.
  ///
  /// # Errors
  ///
  /// Returns an error if a coordinate is out of range, the span exceeds π, or an end plane has no defined side.
  #[allow(clippy::manual_range_contains)]
  pub fn new(
    planet_model: Arc<PlanetModel>,
    latitude: f64,
    left_lon: f64,
    right_lon: f64,
  ) -> Result<Self> {
    let base = BasePlanetObject::new(planet_model);
    let planet_model = base.get_planet_model();

    if latitude > PI * 0.5 || latitude < -PI * 0.5 {
      return Err(LuceneError::illegal_argument("Latitude out of range"));
    }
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
    let sin_latitude = pxfm::f_sin(latitude);
    let cos_latitude = pxfm::f_cos(latitude);
    let sin_left_lon = pxfm::f_sin(left_lon);
    let cos_left_lon = pxfm::f_cos(left_lon);
    let sin_right_lon = pxfm::f_sin(right_lon);
    let cos_right_lon = pxfm::f_cos(right_lon);
    // Preserve the supplied angles at the two endpoints.
    let lhc = GeoPoint::from_sin_cos_with_lat_lon(
      planet_model,
      sin_latitude,
      sin_left_lon,
      cos_latitude,
      cos_left_lon,
      latitude,
      left_lon,
    )?;
    let rhc = GeoPoint::from_sin_cos_with_lat_lon(
      planet_model,
      sin_latitude,
      sin_right_lon,
      cos_latitude,
      cos_right_lon,
      latitude,
      right_lon,
    )?;
    let plane = Plane::horizontal(planet_model, sin_latitude);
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
    let center_point = GeoPoint::from_sin_cos(
      planet_model,
      sin_latitude,
      sin_middle_lon,
      cos_latitude,
      cos_middle_lon,
    );
    let left_plane = SidedPlane::vertical(&rhc, cos_left_lon, sin_left_lon)?;
    let right_plane = SidedPlane::vertical(&lhc, cos_right_lon, sin_right_lon)?;
    debug_assert!(left_plane.is_within_vector(&center_point)?);
    debug_assert!(right_plane.is_within_vector(&center_point)?);
    let plane_points = [lhc, rhc];
    Ok(Self {
      base,
      latitude,
      left_lon,
      right_lon: original_right_lon,
      plane,
      left_plane,
      right_plane,
      plane_points,
      center_point,
    })
  }

  /// Reads the latitude, then the original left and right longitudes.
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

impl PlanetObject for GeoDegenerateHorizontalLine {
  /// Returns the planet used to construct the boundary planes.
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoBounds for GeoDegenerateHorizontalLine {}
impl GeoBaseBounds for GeoDegenerateHorizontalLine {}
impl GeoBaseShape for GeoDegenerateHorizontalLine {}
impl GeoMembershipShape for GeoDegenerateHorizontalLine {}
impl GeoBaseAreaShape for GeoDegenerateHorizontalLine {}
impl GeoBaseBBox for GeoDegenerateHorizontalLine {}

impl SerializableObject for GeoDegenerateHorizontalLine {
  /// Writes the latitude, then the original left and right longitudes.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    write_double(output_stream, self.latitude)?;
    write_double(output_stream, self.left_lon)?;
    write_double(output_stream, self.right_lon)
  }
}

impl GeoBBox for GeoDegenerateHorizontalLine {
  type Expanded = GeoBBoxEnum;

  /// Expands the limits by `angle` radians and lets the new extent determine the box type.
  fn expand(&self, angle: f64) -> Result<Self::Expanded> {
    let new_top_lat = self.latitude + angle;
    let new_bottom_lat = self.latitude - angle;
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
      new_top_lat,
      new_bottom_lat,
      new_left_lon,
      new_right_lon,
    )
  }
}

impl Membership for GeoDegenerateHorizontalLine {
  /// Checks the parallel before testing both longitude limits.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(
      self.plane.evaluate_is_zero_xyz(x, y, z)
        && self.left_plane.is_within(x, y, z)?
        && self.right_plane.is_within(x, y, z)?,
    )
  }
}

impl GeoSizeable for GeoDegenerateHorizontalLine {
  type Center = GeoPoint;

  /// Uses the farther of the two endpoints.
  fn get_radius(&self) -> f64 {
    let [lhc, rhc] = &self.plane_points;
    let top_angle = self.center_point.arc_distance(rhc);
    let bottom_angle = self.center_point.arc_distance(lhc);
    CoreHelper::max_f64(top_angle, bottom_angle)
  }

  /// Returns the point midway along the parallel.
  fn get_center(&self) -> &Self::Center {
    &self.center_point
  }
}

impl GeoShape for GeoDegenerateHorizontalLine {
  /// Returns the midpoint of the arc.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Cow::Borrowed(std::slice::from_ref(&self.center_point))
  }

  /// Intersects the parallel subject to the two endpoint planes.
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
      &[&self.left_plane, &self.right_plane],
    )
  }
}

impl GeoAreaShape for GeoDegenerateHorizontalLine {
  /// Tests the boundary of `geo_shape` for a crossing. Containment alone need not give a crossing.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    geo_shape.intersects(
      &self.plane,
      &self.plane_points,
      &[&self.left_plane, &self.right_plane],
    )
  }
}

impl Bounded for GeoDegenerateHorizontalLine {
  /// Adds the clipped parallel followed by the left and right endpoints.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    let [lhc, rhc] = &self.plane_points;
    geo_base_bounds::get_bounds(self, bounds)?;
    bounds
      .add_horizontal_plane(
        &self.base.planet_model,
        self.latitude,
        &self.plane,
        &[&self.left_plane, &self.right_plane],
      )?
      .add_point(lhc)
      .add_point(rhc);
    Ok(())
  }
}

impl GeoArea for GeoDegenerateHorizontalLine {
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

impl GeoOutsideDistance for GeoDegenerateHorizontalLine {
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

impl GeoBaseMembershipShape for GeoDegenerateHorizontalLine {
  /// Compares the distance to the clipped parallel with both endpoint distances.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let [lhc, rhc] = &self.plane_points;
    let distance = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.plane,
      x,
      y,
      z,
      &[&self.left_plane, &self.right_plane],
    )?;
    let lhc_distance = distance_style.compute_distance_xyz(lhc, x, y, z);
    let rhc_distance = distance_style.compute_distance_xyz(rhc, x, y, z);
    Ok(CoreHelper::min_f64(
      distance,
      CoreHelper::min_f64(lhc_distance, rhc_distance),
    ))
  }
}

impl PartialEq for GeoDegenerateHorizontalLine {
  /// Compares the planet first, then the two endpoints.
  fn eq(&self, other: &Self) -> bool {
    let [lhc, rhc] = &self.plane_points;
    let [other_lhc, other_rhc] = &other.plane_points;
    self.base == other.base && other_lhc == lhc && other_rhc == rhc
  }
}

impl GeoDegenerateHorizontalLine {
  /// Computes the hash from the planet model and the defining endpoints.
  pub fn hash_code(&self) -> i32 {
    let [lhc, rhc] = &self.plane_points;
    let mut result = self.base.hash_code();
    result = result.wrapping_mul(31).wrapping_add(lhc.hash_code());
    result = result.wrapping_mul(31).wrapping_add(rhc.hash_code());
    result
  }
}

impl Hash for GeoDegenerateHorizontalLine {
  /// Hashes the same fields as equality, treating signed zeros alike.
  fn hash<H: Hasher>(&self, state: &mut H) {
    let [lhc, rhc] = &self.plane_points;
    self.base.hash(state);
    lhc.hash(state);
    rhc.hash(state);
  }
}

impl Display for GeoDegenerateHorizontalLine {
  /// Displays the defining angles in radians and degrees.
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "GeoDegenerateHorizontalLine: {{planetmodel={}, latitude={}({}), leftlon={}({}), rightLon={}({})}}",
      self.base.planet_model,
      format_java_float(self.latitude),
      format_java_float(self.latitude * 180.0 / PI),
      format_java_float(self.left_lon),
      format_java_float(self.left_lon * 180.0 / PI),
      format_java_float(self.right_lon),
      format_java_float(self.right_lon * 180.0 / PI)
    )
  }
}
