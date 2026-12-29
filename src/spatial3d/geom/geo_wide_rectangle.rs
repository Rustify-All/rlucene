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
use crate::spatial3d::geom::vector::Vector;
use std::borrow::Cow;
use std::f64::consts::PI;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::sync::Arc;

/// A rectangle bounded by two parallels and two meridians.
/// The longitude span covers at least half the planet, within angular resolution.
/// A point between the latitude limits need only lie on the accepted side of one meridian.
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug)]
pub struct GeoWideRectangle {
  /// Planet on which the boundary planes and corner points are defined.
  base: BasePlanetObject,
  /// Latitude of the upper edge, in radians.
  top_lat: f64,
  /// Latitude of the lower edge, in radians.
  bottom_lat: f64,
  /// Longitude of the left edge, in radians.
  left_lon: f64,
  /// Original longitude of the right edge, before unwrapping the interval.
  right_lon: f64,
  /// Cosine of the middle latitude used to scale the angular width.
  cos_middle_lat: f64,
  /// Upper left corner.
  ulhc: GeoPoint,
  /// Upper right corner.
  urhc: GeoPoint,
  /// Lower right corner.
  lrhc: GeoPoint,
  /// Lower left corner.
  llhc: GeoPoint,
  /// Horizontal plane bounding the rectangle from above.
  top_plane: SidedPlane,
  /// Horizontal plane bounding the rectangle from below.
  bottom_plane: SidedPlane,
  /// Point midway along both the latitude and longitude spans.
  center_point: GeoPoint,
  /// Both meridian planes and the union of their accepted sides.
  either_bound: EitherBound,
}

impl GeoWideRectangle {
  /// Smallest span treated as wide, allowing one angular resolution below π.
  pub const MIN_WIDE_EXTENT: f64 = PI - Vector::MINIMUM_ANGULAR_RESOLUTION;

  /// Builds a rectangle from its top and bottom latitudes and its two meridians.
  /// Latitudes must lie in `[-π/2, π/2]` with the top at or above the bottom.
  /// Longitudes must lie in `[-π, π]`. The eastward span from left to right
  /// must be at least `Self::MIN_WIDE_EXTENT`.
  ///
  /// Returns an error if the limits are out of range or a boundary plane
  /// has no distinguishable interior side.
  #[allow(clippy::manual_range_contains)]
  pub fn new(
    planet_model: Arc<PlanetModel>,
    top_lat: f64,
    bottom_lat: f64,
    left_lon: f64,
    right_lon: f64,
  ) -> Result<Self> {
    let base = BasePlanetObject::new(planet_model);
    let planet_model = base.get_planet_model();

    // Check each limit before measuring the eastward span.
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
    if extent < Self::MIN_WIDE_EXTENT {
      return Err(LuceneError::illegal_argument(
        "Width of rectangle too small",
      ));
    }

    let original_right_lon = right_lon;

    let sin_top_lat = pxfm::f_sin(top_lat);
    let cos_top_lat = pxfm::f_cos(top_lat);
    let sin_bottom_lat = pxfm::f_sin(bottom_lat);
    let cos_bottom_lat = pxfm::f_cos(bottom_lat);
    let sin_left_lon = pxfm::f_sin(left_lon);
    let cos_left_lon = pxfm::f_cos(left_lon);
    let sin_right_lon = pxfm::f_sin(right_lon);
    let cos_right_lon = pxfm::f_cos(right_lon);

    // Build all four corners using the original longitudes.
    let ulhc = GeoPoint::from_sin_cos_with_lat_lon(
      planet_model,
      sin_top_lat,
      sin_left_lon,
      cos_top_lat,
      cos_left_lon,
      top_lat,
      left_lon,
    )?;
    let urhc = GeoPoint::from_sin_cos_with_lat_lon(
      planet_model,
      sin_top_lat,
      sin_right_lon,
      cos_top_lat,
      cos_right_lon,
      top_lat,
      right_lon,
    )?;
    let lrhc = GeoPoint::from_sin_cos_with_lat_lon(
      planet_model,
      sin_bottom_lat,
      sin_right_lon,
      cos_bottom_lat,
      cos_right_lon,
      bottom_lat,
      right_lon,
    )?;
    let llhc = GeoPoint::from_sin_cos_with_lat_lon(
      planet_model,
      sin_bottom_lat,
      sin_left_lon,
      cos_bottom_lat,
      cos_left_lon,
      bottom_lat,
      left_lon,
    )?;

    let middle_lat = (top_lat + bottom_lat) * 0.5;
    let sin_middle_lat = pxfm::f_sin(middle_lat);
    let cos_middle_lat = pxfm::f_cos(middle_lat);

    // Unwrap a span crossing the date line before taking its midpoint.
    let mut right_lon = right_lon;
    while left_lon > right_lon {
      right_lon += PI * 2.0;
    }
    let middle_lon = (left_lon + right_lon) * 0.5;
    let sin_middle_lon = pxfm::f_sin(middle_lon);
    let cos_middle_lon = pxfm::f_cos(middle_lon);

    let center_point = GeoPoint::from_sin_cos(
      planet_model,
      sin_middle_lat,
      sin_middle_lon,
      cos_middle_lat,
      cos_middle_lon,
    );

    // The center selects the interior side of each plane.
    let top_plane = SidedPlane::horizontal(&center_point, planet_model, sin_top_lat)?;
    let bottom_plane = SidedPlane::horizontal(&center_point, planet_model, sin_bottom_lat)?;
    let left_plane = SidedPlane::vertical(&center_point, cos_left_lon, sin_left_lon)?;
    let right_plane = SidedPlane::vertical(&center_point, cos_right_lon, sin_right_lon)?;

    let either_bound = EitherBound::new(left_plane, right_plane);

    Ok(Self {
      base,
      top_lat,
      bottom_lat,
      left_lon,
      right_lon: original_right_lon,
      cos_middle_lat,
      ulhc,
      urhc,
      lrhc,
      llhc,
      top_plane,
      bottom_plane,
      center_point,
      either_bound,
    })
  }

  /// Reads the top and bottom latitudes, then the left and right longitudes.
  /// Propagates read errors and checks the same limits as [`Self::new`].
  pub fn read<R: Read + ?Sized>(
    planet_model: Arc<PlanetModel>,
    input_stream: &mut R,
  ) -> Result<Self> {
    Self::new(
      planet_model,
      read_double(input_stream)?,
      read_double(input_stream)?,
      read_double(input_stream)?,
      read_double(input_stream)?,
    )
  }
}

impl PlanetObject for GeoWideRectangle {
  /// Returns the planet used to construct the corners and boundary planes.
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoBounds for GeoWideRectangle {}
impl GeoBaseBounds for GeoWideRectangle {}
impl GeoBaseShape for GeoWideRectangle {}
impl GeoMembershipShape for GeoWideRectangle {}
impl GeoBaseAreaShape for GeoWideRectangle {}
impl GeoBaseBBox for GeoWideRectangle {}

impl SerializableObject for GeoWideRectangle {
  /// Writes the two latitudes followed by the original left and right longitudes.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    write_double(output_stream, self.top_lat)?;
    write_double(output_stream, self.bottom_lat)?;
    write_double(output_stream, self.left_lon)?;
    write_double(output_stream, self.right_lon)
  }
}

impl GeoBBox for GeoWideRectangle {
  type Expanded = GeoBBoxEnum;

  /// Expands each edge by `angle` radians. The resulting extent determines
  /// which bounding box the factory constructs.
  fn expand(&self, angle: f64) -> Result<Self::Expanded> {
    let new_top_lat = self.top_lat + angle;
    let new_bottom_lat = self.bottom_lat - angle;

    // Measure the original span across the date line so an expansion through
    // a full turn selects all longitudes instead of wrapping to a narrow span.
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

impl Membership for GeoWideRectangle {
  /// Checks the latitude limits first, then accepts either meridian half-space.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(
      self.top_plane.is_within(x, y, z)?
        && self.bottom_plane.is_within(x, y, z)?
        && (self.either_bound.left_plane.is_within(x, y, z)?
          || self.either_bound.right_plane.is_within(x, y, z)?),
    )
  }
}

impl GeoSizeable for GeoWideRectangle {
  type Center = GeoPoint;

  /// Returns the angular radius of the enclosing circle.
  fn get_radius(&self) -> f64 {
    // Take the largest of the distances to an upper corner, a lower corner
    // and a side at the middle latitude.
    let center_angle =
      (self.right_lon - (self.right_lon + self.left_lon) * 0.5) * self.cos_middle_lat;
    let top_angle = self.center_point.arc_distance(&self.urhc);
    let bottom_angle = self.center_point.arc_distance(&self.llhc);
    CoreHelper::max_f64(center_angle, CoreHelper::max_f64(top_angle, bottom_angle))
  }

  /// Returns the center of the circle enclosing the rectangle.
  fn get_center(&self) -> &Self::Center {
    &self.center_point
  }
}

impl GeoShape for GeoWideRectangle {
  /// Uses the upper left corner as a representative point on the boundary.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Cow::Borrowed(std::slice::from_ref(&self.ulhc))
  }

  /// Checks each bounded edge against `p`, stopping on the first intersection
  /// or failure to evaluate an additional membership constraint.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    // The accepted meridian hemispheres overlap. Leaving one requires entering
    // the other, so each meridian can be tested using only the latitude limits.
    // The parallels still need the union of the two longitude bounds.
    Ok(
      p.intersects(
        &self.base.planet_model,
        &self.top_plane,
        notable_points,
        &[&self.ulhc, &self.urhc],
        bounds,
        &[
          &HorizontalBound::Latitude(&self.bottom_plane),
          &HorizontalBound::Longitude(&self.either_bound),
        ],
      )? || p.intersects(
        &self.base.planet_model,
        &self.bottom_plane,
        notable_points,
        &[&self.llhc, &self.lrhc],
        bounds,
        &[
          &HorizontalBound::Latitude(&self.top_plane),
          &HorizontalBound::Longitude(&self.either_bound),
        ],
      )? || p.intersects(
        &self.base.planet_model,
        &self.either_bound.left_plane,
        notable_points,
        &[&self.ulhc, &self.llhc],
        bounds,
        &[&self.top_plane, &self.bottom_plane],
      )? || p.intersects(
        &self.base.planet_model,
        &self.either_bound.right_plane,
        notable_points,
        &[&self.urhc, &self.lrhc],
        bounds,
        &[&self.top_plane, &self.bottom_plane],
      )?,
    )
  }
}

impl GeoAreaShape for GeoWideRectangle {
  /// Tests the boundary of `geo_shape` against each finite edge in turn.
  /// Complete containment need not produce a boundary intersection.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    // The accepted meridian hemispheres overlap. Leaving one requires entering
    // the other, so each meridian can be tested using only the latitude limits.
    // The parallels still need the union of the two longitude bounds.
    Ok(
      geo_shape.intersects(
        &self.top_plane,
        &[&self.ulhc, &self.urhc],
        &[
          &HorizontalBound::Latitude(&self.bottom_plane),
          &HorizontalBound::Longitude(&self.either_bound),
        ],
      )? || geo_shape.intersects(
        &self.bottom_plane,
        &[&self.llhc, &self.lrhc],
        &[
          &HorizontalBound::Latitude(&self.top_plane),
          &HorizontalBound::Longitude(&self.either_bound),
        ],
      )? || geo_shape.intersects(
        &self.either_bound.left_plane,
        &[&self.ulhc, &self.llhc],
        &[&self.top_plane, &self.bottom_plane],
      )? || geo_shape.intersects(
        &self.either_bound.right_plane,
        &[&self.urhc, &self.lrhc],
        &[&self.top_plane, &self.bottom_plane],
      )?,
    )
  }
}

impl Bounded for GeoWideRectangle {
  /// Adds the planet extrema inside this rectangle before recording its edges
  /// and corners. The wide span also requires the meridian intersection.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    geo_base_bounds::get_bounds(self, bounds)?;
    bounds
      .is_wide()
      .add_horizontal_plane(
        &self.base.planet_model,
        self.top_lat,
        &self.top_plane,
        &[
          &HorizontalBound::Latitude(&self.bottom_plane),
          &HorizontalBound::Longitude(&self.either_bound),
        ],
      )?
      .add_vertical_plane(
        &self.base.planet_model,
        self.right_lon,
        &self.either_bound.right_plane,
        &[&self.top_plane, &self.bottom_plane],
      )?
      .add_horizontal_plane(
        &self.base.planet_model,
        self.bottom_lat,
        &self.bottom_plane,
        &[
          &HorizontalBound::Latitude(&self.top_plane),
          &HorizontalBound::Longitude(&self.either_bound),
        ],
      )?
      .add_vertical_plane(
        &self.base.planet_model,
        self.left_lon,
        &self.either_bound.left_plane,
        &[&self.top_plane, &self.bottom_plane],
      )?
      .add_intersection(
        &self.base.planet_model,
        &self.either_bound.left_plane,
        &self.either_bound.right_plane,
        &[&self.top_plane, &self.bottom_plane],
      )?
      .add_point(&self.ulhc)
      .add_point(&self.urhc)
      .add_point(&self.lrhc)
      .add_point(&self.llhc);
    Ok(())
  }
}

impl GeoArea for GeoWideRectangle {
  /// Classifies the shape using edge membership and boundary intersections.
  fn get_relationship<S: GeoShape>(&self, geo_shape: &S) -> Result<i32> {
    geo_base_area_shape::get_relationship(self, geo_shape)
  }
}

impl GeoOutsideDistance for GeoWideRectangle {
  /// Measures from the supplied surface point using its Cartesian coordinates.
  fn compute_outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    geo_base_membership_shape::compute_outside_distance(self, distance_style, point)
  }

  /// Returns zero for points inside the rectangle or on its boundary.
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

impl GeoBaseMembershipShape for GeoWideRectangle {
  /// Takes the minimum over the bounded edges and the four corners.
  /// Corner distances cover projections that fall beyond an edge.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    // With this wide span, the nearer of the two meridians
    // can be found without clipping either one against the other.
    let top_distance = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.top_plane,
      x,
      y,
      z,
      &[
        &HorizontalBound::Latitude(&self.bottom_plane),
        &HorizontalBound::Longitude(&self.either_bound),
      ],
    )?;
    let bottom_distance = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.bottom_plane,
      x,
      y,
      z,
      &[
        &HorizontalBound::Latitude(&self.top_plane),
        &HorizontalBound::Longitude(&self.either_bound),
      ],
    )?;
    let left_distance = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.either_bound.left_plane,
      x,
      y,
      z,
      &[&self.top_plane, &self.bottom_plane],
    )?;
    let right_distance = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.either_bound.right_plane,
      x,
      y,
      z,
      &[&self.top_plane, &self.bottom_plane],
    )?;
    let ulhc_distance = distance_style.compute_distance_xyz(&self.ulhc, x, y, z);
    let urhc_distance = distance_style.compute_distance_xyz(&self.urhc, x, y, z);
    let lrhc_distance = distance_style.compute_distance_xyz(&self.lrhc, x, y, z);
    let llhc_distance = distance_style.compute_distance_xyz(&self.llhc, x, y, z);
    Ok(CoreHelper::min_f64(
      CoreHelper::min_f64(
        CoreHelper::min_f64(top_distance, bottom_distance),
        CoreHelper::min_f64(left_distance, right_distance),
      ),
      CoreHelper::min_f64(
        CoreHelper::min_f64(ulhc_distance, urhc_distance),
        CoreHelper::min_f64(lrhc_distance, llhc_distance),
      ),
    ))
  }
}

impl PartialEq for GeoWideRectangle {
  /// Compares the planet, then the upper left and lower right corners.
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base && other.ulhc == self.ulhc && other.lrhc == self.lrhc
  }
}

impl GeoWideRectangle {
  /// Combines the planet and the two defining corners using 32-bit wrapping arithmetic.
  pub fn hash_code(&self) -> i32 {
    let mut result = self.base.hash_code();
    result = result.wrapping_mul(31).wrapping_add(self.ulhc.hash_code());
    result = result.wrapping_mul(31).wrapping_add(self.lrhc.hash_code());
    result
  }
}

impl Hash for GeoWideRectangle {
  /// Hashes the same planet and corners as equality, treating signed zeros alike.
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.ulhc.hash(state);
    self.lrhc.hash(state);
  }
}

impl Display for GeoWideRectangle {
  /// Displays the planet and each defining angle in both radians and degrees.
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "GeoWideRectangle: {{planetmodel={}, toplat={}({}), bottomlat={}({}), leftlon={}({}), rightlon={}({})}}",
      self.base.planet_model,
      format_java_float(self.top_lat),
      format_java_float(self.top_lat * 180.0 / PI),
      format_java_float(self.bottom_lat),
      format_java_float(self.bottom_lat * 180.0 / PI),
      format_java_float(self.left_lon),
      format_java_float(self.left_lon * 180.0 / PI),
      format_java_float(self.right_lon),
      format_java_float(self.right_lon * 180.0 / PI)
    )
  }
}

/// A longitude belongs to the wide span if either meridian accepts the point.
#[derive(Clone, Copy, Debug)]
struct EitherBound {
  /// Meridian plane through the left edge.
  left_plane: SidedPlane,
  /// Meridian plane through the right edge.
  right_plane: SidedPlane,
}

impl EitherBound {
  /// Keeps the same oriented planes for individual meridians and for clipping the parallels.
  fn new(left_plane: SidedPlane, right_plane: SidedPlane) -> Self {
    Self {
      left_plane,
      right_plane,
    }
  }
}

impl Membership for EitherBound {
  /// Tests the left side before consulting the right side.
  fn is_within_vector(&self, v: &Vector) -> Result<bool> {
    Ok(self.left_plane.is_within_vector(v)? || self.right_plane.is_within_vector(v)?)
  }

  /// Tests the same union directly in Cartesian coordinates.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(self.left_plane.is_within(x, y, z)? || self.right_plane.is_within(x, y, z)?)
  }
}

/// Each horizontal edge is clipped first by the opposite parallel and then
/// by the union of the two meridian hemispheres.
enum HorizontalBound<'a> {
  Latitude(&'a SidedPlane),
  Longitude(&'a EitherBound),
}

impl Membership for HorizontalBound<'_> {
  fn is_within_vector(&self, point: &Vector) -> Result<bool> {
    match self {
      Self::Latitude(plane) => plane.is_within_vector(point),
      Self::Longitude(bound) => bound.is_within_vector(point),
    }
  }

  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    match self {
      Self::Latitude(plane) => plane.is_within(x, y, z),
      Self::Longitude(bound) => bound.is_within(x, y, z),
    }
  }
}
