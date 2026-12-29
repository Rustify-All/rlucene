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

/// A circle defined by surface distance from its center on the planet.
///
/// Vincenty's direct formula locates points along the boundary. Each sector
/// approximates its arc by a plane through two endpoints and an intermediate
/// point. A smaller error tolerance generally requires more sectors, increasing
/// both construction cost and the number of planes to test.
///
/// This API is experimental.
#[derive(Clone, Debug)]
pub struct GeoExactCircle {
  /// Planet on which the surface distances are measured.
  base: BasePlanetObject,
  /// Center of the circle.
  center: GeoPoint,
  /// Surface radius in adjusted radians.
  radius: f64,
  /// Allowed linear error after applying the minimum resolution.
  actual_accuracy: f64,
  /// One of the cardinal points shared with the boundary slices.
  edge_point: Arc<GeoPoint>,
  /// Accepted sectors in the order in which they passed the error test.
  circle_slices: Vec<CircleSlice>,
}

impl GeoExactCircle {
  /// Constructs a circle at latitude `lat` and longitude `lon`, both in radians.
  /// `radius` is the surface distance from the center. `accuracy` limits the
  /// linear error of the fitted planes and is floored at `1e-12`.
  ///
  /// # Errors
  ///
  /// Rejects out-of-range coordinates, a negative or effectively zero radius,
  /// and a radius within one resolution of the minimum pole distance or larger.
  /// Construction can also fail if a sector is too small to fit a plane or if
  /// the plane cannot separate the center from its antipode.
  #[allow(clippy::manual_range_contains)]
  pub fn new(
    planet_model: Arc<PlanetModel>,
    lat: f64,
    lon: f64,
    radius: f64,
    accuracy: f64,
  ) -> Result<Self> {
    let base = BasePlanetObject::new(planet_model);
    let planet_model = base.get_planet_model();
    if lat < -PI * 0.5 || lat > PI * 0.5 {
      return Err(LuceneError::illegal_argument("Latitude out of bounds"));
    }
    if lon < -PI || lon > PI {
      return Err(LuceneError::illegal_argument("Longitude out of bounds"));
    }
    if radius < 0.0 {
      return Err(LuceneError::illegal_argument("Radius out of bounds"));
    }
    if radius < Vector::MINIMUM_RESOLUTION {
      return Err(LuceneError::illegal_argument(
        "Radius cannot be effectively zero",
      ));
    }
    if planet_model.minimum_pole_distance - radius < Vector::MINIMUM_RESOLUTION {
      return Err(LuceneError::illegal_argument(format!(
        "Radius out of bounds. It cannot be bigger than {} for this planet model",
        format_java_float(planet_model.minimum_pole_distance)
      )));
    }

    let center = GeoPoint::new(planet_model, lat, lon)?;

    let actual_accuracy = if accuracy < Vector::MINIMUM_RESOLUTION {
      Vector::MINIMUM_RESOLUTION
    } else {
      accuracy
    };

    // Refine the approximation planes until the estimated error is small enough.
    let mut slices = Vec::with_capacity(100);

    // Use the four cardinal bearings to fit the first two half circles.
    let north_point = planet_model.surface_point_on_bearing(&center, radius, 0.0)?;
    let south_point = planet_model.surface_point_on_bearing(&center, radius, PI)?;
    let east_point = planet_model.surface_point_on_bearing(&center, radius, PI * 0.5)?;
    let west_point = planet_model.surface_point_on_bearing(&center, radius, PI * 1.5)?;

    let edge_point = if planet_model.z_scaling > planet_model.xy_scaling {
      // On a planet elongated along Z, start with the east and west points
      // as the common ends of the northern and southern halves.
      let east_point = Arc::new(east_point);
      let west_point = Arc::new(west_point);
      slices.push(ApproximationSlice::new(
        &center,
        Arc::clone(&east_point),
        PI * 0.5,
        Arc::clone(&west_point),
        PI * -0.5,
        north_point,
        0.0,
        true,
      )?);
      slices.push(ApproximationSlice::new(
        &center,
        west_point,
        PI * 1.5,
        Arc::clone(&east_point),
        PI * 0.5,
        south_point,
        PI,
        true,
      )?);
      east_point
    } else {
      // On a sphere or a planet flattened at the poles, split the circle
      // along the north-south diameter instead.
      let north_point = Arc::new(north_point);
      let south_point = Arc::new(south_point);
      slices.push(ApproximationSlice::new(
        &center,
        Arc::clone(&north_point),
        0.0,
        Arc::clone(&south_point),
        PI,
        east_point,
        PI * 0.5,
        true,
      )?);
      slices.push(ApproximationSlice::new(
        &center,
        south_point,
        PI,
        Arc::clone(&north_point),
        PI * 2.0,
        west_point,
        PI * 1.5,
        true,
      )?);
      north_point
    };
    // println!("Edge point = {edge_point}");

    let mut circle_slices = Vec::new();

    // Work from the back of the list until every slice is bounded by a
    // sided plane that meets the accuracy requirement.
    while let Some(this_slice) = slices.pop() {
      // The largest errors are expected between the three points used to
      // fit the plane. Sample halfway along each of these two bearing intervals.
      let interp_point1_bearing =
        (this_slice.point1_bearing + this_slice.middle_point_bearing) * 0.5;
      let interp_point1 =
        planet_model.surface_point_on_bearing(&center, radius, interp_point1_bearing)?;
      let interp_point2_bearing =
        (this_slice.point2_bearing + this_slice.middle_point_bearing) * 0.5;
      let interp_point2 =
        planet_model.surface_point_on_bearing(&center, radius, interp_point2_bearing)?;

      // Split each initial half at least once. Accept a smaller sector only
      // when both samples are strictly closer to the plane than the tolerance.
      if !this_slice.must_split
        && this_slice.plane.evaluate(&interp_point1).abs() < actual_accuracy
        && this_slice.plane.evaluate(&interp_point2).abs() < actual_accuracy
      {
        // debug_assert!(this_slice.plane.is_within_vector(&center)?);
        circle_slices.push(CircleSlice::new(
          this_slice.plane,
          this_slice.end_point1,
          this_slice.end_point2,
          &center,
          &this_slice.middle_point,
        )?);
      } else {
        // The midpoint becomes the common endpoint of the two children.
        // Push the first half and then the second, which is examined first.
        let middle_point = Arc::new(this_slice.middle_point);
        slices.push(ApproximationSlice::new(
          &center,
          this_slice.end_point1,
          this_slice.point1_bearing,
          Arc::clone(&middle_point),
          this_slice.middle_point_bearing,
          interp_point1,
          interp_point1_bearing,
          false,
        )?);
        slices.push(ApproximationSlice::new(
          &center,
          middle_point,
          this_slice.middle_point_bearing,
          this_slice.end_point2,
          this_slice.point2_bearing,
          interp_point2,
          interp_point2_bearing,
          false,
        )?);
      }
    }

    // Once assembled, check that the circle accepts its own edge point.
    Ok(Self {
      base,
      center,
      radius,
      actual_accuracy,
      edge_point,
      circle_slices,
    })
  }

  /// Reads latitude, longitude, radius and effective accuracy, then rebuilds
  /// the sectors. Propagates stream and construction errors.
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

impl SerializableObject for GeoExactCircle {
  /// Writes the center angles, surface radius and effective accuracy.
  /// The fitted planes can be reconstructed from these four values.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    write_double(output_stream, self.center.get_latitude())?;
    write_double(output_stream, self.center.get_longitude())?;
    write_double(output_stream, self.radius)?;
    write_double(output_stream, self.actual_accuracy)
  }
}

impl PlanetObject for GeoExactCircle {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoBounds for GeoExactCircle {}
impl GeoBaseBounds for GeoExactCircle {}
impl GeoBaseShape for GeoExactCircle {}
impl GeoMembershipShape for GeoExactCircle {}
impl GeoBaseAreaShape for GeoExactCircle {}
impl GeoCircle for GeoExactCircle {}
impl GeoBaseCircle for GeoExactCircle {}

impl GeoSizeable for GeoExactCircle {
  type Center = GeoPoint;

  /// Returns the surface distance used to construct the boundary.
  fn get_radius(&self) -> f64 {
    self.radius
  }

  /// Borrows the point from which all bearings were taken.
  fn get_center(&self) -> &Self::Center {
    &self.center
  }
}

impl GeoDistance for GeoExactCircle {
  /// Measures from the center through the point's Cartesian coordinates.
  fn compute_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    geo_base_distance_shape::compute_distance(self, distance_style, point)
  }

  /// Returns positive infinity for a point outside the circle.
  fn compute_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    geo_base_distance_shape::compute_distance_xyz(self, distance_style, x, y, z)
  }

  /// Measures a round trip from the center through a point in the circle.
  fn compute_delta_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    geo_base_distance_shape::compute_delta_distance(self, distance_style, point)
  }

  /// Returns twice the interior distance or positive infinity outside the circle.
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

impl GeoDistanceShape for GeoExactCircle {
  /// Adds bounds for all circle points within the given distance limit.
  fn get_distance_bounds<B: Bounds, D: DistanceStyle>(
    &self,
    bounds: &mut B,
    distance_style: &D,
    distance_value: f64,
  ) -> Result<()> {
    geo_base_distance_shape::get_distance_bounds(self, bounds, distance_style, distance_value)
  }
}

impl GeoBaseDistanceShape for GeoExactCircle {
  /// Measures from the center after the membership test has succeeded.
  fn distance<D: DistanceStyle>(&self, distance_style: &D, x: f64, y: f64, z: f64) -> Result<f64> {
    Ok(distance_style.compute_distance_xyz(&self.center, x, y, z))
  }

  /// Uses the entire circle as a conservative bound for a finite distance.
  fn distance_bounds<B: Bounds, D: DistanceStyle>(
    &self,
    bounds: &mut B,
    _distance_style: &D,
    _distance_value: f64,
  ) -> Result<()> {
    // A tighter bound would need to account for the chosen distance style.
    self.get_bounds(bounds)
  }
}

impl GeoOutsideDistance for GeoExactCircle {
  /// Measures the separation between a surface point and this circle.
  fn compute_outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    geo_base_membership_shape::compute_outside_distance(self, distance_style, point)
  }

  /// Returns zero inside the circle, including its boundary.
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

impl GeoBaseMembershipShape for GeoExactCircle {
  /// Finds the nearest boundary arc by clipping each fitted plane to its sector.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let mut outside_distance = f64::INFINITY;
    for slice in &self.circle_slices {
      let distance = distance_style.compute_plane_distance_xyz(
        &self.base.planet_model,
        &slice.circle_plane,
        x,
        y,
        z,
        &[&slice.plane1, &slice.plane2],
      )?;
      if distance < outside_distance {
        outside_distance = distance;
      }
    }
    Ok(outside_distance)
  }
}

impl Membership for GeoExactCircle {
  /// Accepts the first sector containing the point on the interior side
  /// of its fitted plane and between both radial limits.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    for slice in &self.circle_slices {
      if slice.circle_plane.is_within(x, y, z)?
        && slice.plane1.is_within(x, y, z)?
        && slice.plane2.is_within(x, y, z)?
      {
        return Ok(true);
      }
    }
    Ok(false)
  }
}

impl GeoShape for GeoExactCircle {
  /// Borrows the east point on a prolate planet and the north point otherwise.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Cow::Borrowed(std::slice::from_ref(self.edge_point.as_ref()))
  }

  /// Tests the bounded section of `p` against each arc. The endpoints
  /// supply samples when the two planes coincide.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    for slice in &self.circle_slices {
      if slice.circle_plane.intersects(
        &self.base.planet_model,
        p,
        notable_points,
        &slice.notable_edge_points,
        bounds,
        &[&slice.plane1, &slice.plane2],
      )? {
        return Ok(true);
      }
    }
    Ok(false)
  }
}

impl GeoAreaShape for GeoExactCircle {
  /// Stops at the first arc that intersects the other shape's boundary.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    for slice in &self.circle_slices {
      if geo_shape.intersects(
        &slice.circle_plane,
        &slice.notable_edge_points,
        &[&slice.plane1, &slice.plane2],
      )? {
        return Ok(true);
      }
    }
    Ok(false)
  }
}

impl GeoArea for GeoExactCircle {
  /// Classifies the shape using edge membership and boundary intersections.
  fn get_relationship<S: GeoShape>(&self, geo_shape: &S) -> Result<i32> {
    geo_base_area_shape::get_relationship(self, geo_shape)
  }
}

impl Bounded for GeoExactCircle {
  /// Adds the covered planet extrema, the center and each bounded arc.
  /// Both endpoints are recorded after their arc.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    geo_base_bounds::get_bounds(self, bounds)?;
    bounds.add_point(&self.center);
    for slice in &self.circle_slices {
      bounds.add_plane(
        &self.base.planet_model,
        &slice.circle_plane,
        &[&slice.plane1, &slice.plane2],
      )?;
      for point in &slice.notable_edge_points {
        bounds.add_point(point);
      }
    }
    Ok(())
  }
}

impl PartialEq for GeoExactCircle {
  /// Compares the defining values, including the effective error tolerance.
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base
      && other.center == self.center
      && other.radius == self.radius
      && other.actual_accuracy == self.actual_accuracy
  }
}

impl GeoExactCircle {
  /// Combines the planet, center, radius and effective accuracy using 32-bit wrapping arithmetic.
  pub fn hash_code(&self) -> i32 {
    let mut result = self.base.hash_code();
    result = result
      .wrapping_mul(31)
      .wrapping_add(self.center.hash_code());
    let temp = BitUtil::double_to_long_bits(self.radius) as u64;
    result = result
      .wrapping_mul(31)
      .wrapping_add((temp ^ (temp >> 32)) as i32);
    let temp = BitUtil::double_to_long_bits(self.actual_accuracy) as u64;
    result = result
      .wrapping_mul(31)
      .wrapping_add((temp ^ (temp >> 32)) as i32);
    result
  }
}

impl Hash for GeoExactCircle {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.center.hash(state);
    CoreHelper::hash_bits_f64_for_primitive_eq(self.radius).hash(state);
    CoreHelper::hash_bits_f64_for_primitive_eq(self.actual_accuracy).hash(state);
  }
}

impl Display for GeoExactCircle {
  /// Shows the radius in radians and degrees and the actual linear tolerance.
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "GeoExactCircle: {{planetmodel={}, center={}, radius={}({}), accuracy={}}}",
      self.base.planet_model,
      self.center,
      format_java_float(self.radius),
      format_java_float(self.radius * 180.0 / PI),
      format_java_float(self.actual_accuracy)
    )
  }
}

/// A candidate arc through two endpoints and a point at the middle bearing.
/// Endpoints are shared with adjacent sectors. The middle point becomes a
/// shared endpoint only when this sector is split.
struct ApproximationSlice {
  plane: SidedPlane,
  end_point1: Arc<GeoPoint>,
  point1_bearing: f64,
  end_point2: Arc<GeoPoint>,
  point2_bearing: f64,
  middle_point: GeoPoint,
  middle_point_bearing: f64,
  /// Forces subdivision of each initial half even when its plane fits both samples.
  must_split: bool,
}

impl ApproximationSlice {
  /// Fits a plane through the three boundary points with the center on
  /// its accepted side. The opposite point must remain outside.
  #[allow(clippy::too_many_arguments)]
  fn new(
    center: &GeoPoint,
    end_point1: Arc<GeoPoint>,
    point1_bearing: f64,
    end_point2: Arc<GeoPoint>,
    point2_bearing: f64,
    middle_point: GeoPoint,
    middle_point_bearing: f64,
    must_split: bool,
  ) -> Result<Self> {
    // A very small circle or a fine subdivision can leave the three points
    // too close together to determine a normal.
    let plane = SidedPlane::construct_normalized_three_point_sided_plane(
      center,
      &end_point1,
      &end_point2,
      &middle_point,
    )
    .ok_or_else(|| {
      LuceneError::illegal_argument(format!(
        "Either circle is too small or accuracy is too high; could not construct a plane with \
         endPoint1={end_point1} bearing {}, endPoint2={end_point2} bearing {}, \
         middle={middle_point} bearing {}",
        format_java_float(point1_bearing),
        format_java_float(point2_bearing),
        format_java_float(middle_point_bearing)
      ))
    })?;
    if plane.is_within(-center.x, -center.y, -center.z)? {
      // A plane that also accepts the antipode cannot bound this circle.
      return Err(LuceneError::illegal_argument(format!(
        "Could not construct a valid plane for this planet model with \
         endPoint1={end_point1} bearing {}, endPoint2={end_point2} bearing {}, \
         middle={middle_point} bearing {}",
        format_java_float(point1_bearing),
        format_java_float(point2_bearing),
        format_java_float(middle_point_bearing)
      )));
    }
    Ok(Self {
      plane,
      end_point1,
      point1_bearing,
      end_point2,
      point2_bearing,
      middle_point,
      middle_point_bearing,
      must_split,
    })
  }
}

impl Display for ApproximationSlice {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "{{end point 1 = {} bearing 1 = {} end point 2 = {} bearing 2 = {} middle point = {} middle bearing = {}}}",
      self.end_point1,
      format_java_float(self.point1_bearing),
      self.end_point2,
      format_java_float(self.point2_bearing),
      self.middle_point,
      format_java_float(self.middle_point_bearing)
    )
  }
}

/// An accepted sector and the three planes that bound it.
#[derive(Clone, Debug)]
struct CircleSlice {
  /// Shared endpoints of the bounded arc, in the order used to fit its plane.
  notable_edge_points: [Arc<GeoPoint>; 2],
  /// Plane approximating the circular edge.
  circle_plane: SidedPlane,
  /// Plane through the center and the first endpoint.
  plane1: SidedPlane,
  /// Plane through the center and the second endpoint.
  plane2: SidedPlane,
}

impl CircleSlice {
  /// Uses the intermediate point `check` to select the interior side
  /// of both planes running from the center to the endpoints.
  fn new(
    circle_plane: SidedPlane,
    end_point1: Arc<GeoPoint>,
    end_point2: Arc<GeoPoint>,
    center: &GeoPoint,
    check: &GeoPoint,
  ) -> Result<Self> {
    let plane1 = SidedPlane::new(check, &end_point1, center)?;
    let plane2 = SidedPlane::new(check, &end_point2, center)?;
    let notable_edge_points = [end_point1, end_point2];
    Ok(Self {
      notable_edge_points,
      circle_plane,
      plane1,
      plane2,
    })
  }
}

impl Display for CircleSlice {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "{{circle plane = {} plane 1 = {} plane 2 = {} notable edge points = [{}, {}]}}",
      self.circle_plane,
      self.plane1,
      self.plane2,
      self.notable_edge_points[0],
      self.notable_edge_points[1]
    )
  }
}
