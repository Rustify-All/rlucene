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
use crate::core::index::index_reader::Identity;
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
use crate::spatial3d::geom::geo_base_bounds::{self, GeoBaseBounds};
use crate::spatial3d::geom::geo_base_distance_shape::{self, GeoBaseDistanceShape};
use crate::spatial3d::geom::geo_base_membership_shape::{self, GeoBaseMembershipShape};
use crate::spatial3d::geom::geo_base_path::GeoBasePath;
use crate::spatial3d::geom::geo_base_shape::GeoBaseShape;
use crate::spatial3d::geom::geo_bounds::GeoBounds;
use crate::spatial3d::geom::geo_distance::GeoDistance;
use crate::spatial3d::geom::geo_distance_shape::GeoDistanceShape;
use crate::spatial3d::geom::geo_membership_shape::GeoMembershipShape;
use crate::spatial3d::geom::geo_outside_distance::GeoOutsideDistance;
use crate::spatial3d::geom::geo_path::{GeoPath, PathComponentRef};
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::planet_object::PlanetObject;
use crate::spatial3d::geom::serializable_object::{
  SerializableObject, read_point_array, write_point_array,
};
use crate::spatial3d::geom::sided_plane::SidedPlane;
use crate::spatial3d::geom::vector::Vector;
use parking_lot::RwLock;
use smallvec::SmallVec;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::sync::Arc;

/// A path of zero width across the surface of a planet. Successive points
/// define arcs in planes through the planet's center. Distances along the
/// path start at the first point and follow the arcs in order.
#[derive(Clone, Debug)]
pub struct GeoDegeneratePath {
  base: BasePlanetObject,
  /// Original points in traversal order. Segments and endpoints borrow
  /// these points by index and share their cached angles.
  points: Vec<GeoPoint>,
  /// Endpoints of the path and the junctions between successive segments.
  end_points: Vec<SegmentEndpoint>,
  /// Arcs between consecutive points.
  segments: Vec<PathSegment>,
}

/// Collects vertices until [`GeoDegeneratePathBuilder::done`] builds the path.
#[derive(Debug)]
pub struct GeoDegeneratePathBuilder {
  base: BasePlanetObject,
  points: Vec<GeoPoint>,
}

impl GeoDegeneratePath {
  /// Constructs and completes a path through `path_points`.
  ///
  /// # Errors
  ///
  /// Returns an error for an empty path or a pair of successive points
  /// that cannot define a segment. See [`GeoDegeneratePathBuilder::done`].
  pub fn new(planet_model: Arc<PlanetModel>, path_points: Vec<GeoPoint>) -> Result<Self> {
    let mut builder = Self::empty(planet_model);
    builder.points = path_points;
    builder.done()
  }

  /// Starts a path. Call [`GeoDegeneratePathBuilder::add_point`] for each position,
  /// then [`GeoDegeneratePathBuilder::done`].
  pub fn empty(planet_model: Arc<PlanetModel>) -> GeoDegeneratePathBuilder {
    GeoDegeneratePathBuilder {
      base: BasePlanetObject::new(planet_model),
      points: Vec::new(),
    }
  }
}

impl GeoDegeneratePathBuilder {
  /// Appends a point at latitude `lat` and longitude `lon`, both in radians.
  ///
  /// # Errors
  ///
  /// Returns an error if either angle is out of range.
  pub fn add_point(&mut self, lat: f64, lon: f64) -> Result<()> {
    let point = GeoPoint::new(self.base.get_planet_model(), lat, lon)?;
    self.points.push(point);
    Ok(())
  }

  /// Completes the path by connecting its points and bounding each endpoint.
  ///
  /// Consumes the builder even if construction fails.
  ///
  /// # Errors
  ///
  /// Rejects an empty path or a segment whose connecting plane or cutoff
  /// planes cannot be constructed.
  pub fn done(self) -> Result<GeoDegeneratePath> {
    if self.points.is_empty() {
      return Err(LuceneError::illegal_argument(
        "Path must have at least one point",
      ));
    }
    let point_count = self.points.len();
    let mut path = GeoDegeneratePath {
      base: self.base,
      points: self.points,
      end_points: Vec::with_capacity(point_count),
      segments: Vec::with_capacity(point_count),
    };

    // Build all segments before constructing the corresponding endpoints.
    let planet_model = path.base.get_planet_model();
    for (i, pair) in path.points.windows(2).enumerate() {
      let last_point = &pair[0];
      let end = &pair[1];
      let normalized_connecting_plane = Plane::from_points(last_point, end)?;
      path.segments.push(PathSegment::new(
        Arc::clone(planet_model),
        &path.points,
        i,
        normalized_connecting_plane,
      )?);
    }

    if path.segments.is_empty() {
      // A one-point path is a circle of zero radius.
      let only_endpoint = SegmentEndpoint::new(Arc::clone(planet_model), 0);
      path.end_points.push(only_endpoint);
      return Ok(path);
    }

    // The two ends each have one cutoff plane. A junction uses one from each
    // adjoining segment.
    for (i, current_segment) in path.segments.iter().enumerate() {
      if i == 0 {
        // Starting endpoint.
        let start_endpoint = SegmentEndpoint::with_cutoff(
          Arc::clone(planet_model),
          current_segment.start_index,
          &current_segment.start_cutoff_plane,
        );
        path.end_points.push(start_endpoint);
        continue;
      }

      path.end_points.push(SegmentEndpoint::with_cutoffs(
        Arc::clone(planet_model),
        current_segment.start_index,
        &path.segments[i - 1].end_cutoff_plane,
        &current_segment.start_cutoff_plane,
      ));
    }
    // Final endpoint.
    let last_segment = &path.segments[path.segments.len() - 1];
    path.end_points.push(SegmentEndpoint::with_cutoff(
      Arc::clone(planet_model),
      last_segment.start_index + 1,
      &last_segment.end_cutoff_plane,
    ));
    Ok(path)
  }
}

impl GeoDegeneratePath {
  /// Reads the original point array and builds a completed path.
  ///
  /// # Errors
  ///
  /// Propagates errors from reading the points and [`Self::new`].
  pub fn read<R: Read + ?Sized>(
    planet_model: Arc<PlanetModel>,
    input_stream: &mut R,
  ) -> Result<Self> {
    let points = read_point_array(&planet_model, input_stream)?;
    Self::new(planet_model, points)
  }

  fn segments(&self) -> impl Iterator<Item = PathComponentRef<'_, PathSegment>> {
    self
      .segments
      .iter()
      .map(|segment| PathComponentRef::new(segment, &self.points))
  }

  fn end_points(&self) -> impl Iterator<Item = PathComponentRef<'_, SegmentEndpoint>> {
    self
      .end_points
      .iter()
      .map(|endpoint| PathComponentRef::new(endpoint, &self.points))
  }
}

impl PlanetObject for GeoDegeneratePath {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoBounds for GeoDegeneratePath {}
impl GeoBaseBounds for GeoDegeneratePath {}
impl GeoBaseShape for GeoDegeneratePath {}
impl GeoMembershipShape for GeoDegeneratePath {}
impl GeoBaseAreaShape for GeoDegeneratePath {}
impl GeoBasePath for GeoDegeneratePath {}

impl SerializableObject for GeoDegeneratePath {
  /// Writes the original points in order. Reading reconstructs the segment data.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    write_point_array(output_stream, &self.points)
  }
}

impl GeoPath for GeoDegeneratePath {
  /// Finds the shortest distance to the center line, considering every
  /// segment before the endpoints.
  fn compute_path_center_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let mut closest_distance = f64::INFINITY;
    // Segments first.
    for segment in self.segments() {
      let segment_distance = segment.path_center_distance(distance_style, x, y, z)?;
      if segment_distance < closest_distance {
        closest_distance = segment_distance;
      }
    }
    // Now the endpoints.
    for endpoint in self.end_points() {
      let endpoint_distance = endpoint.path_center_distance(distance_style, x, y, z)?;
      if endpoint_distance < closest_distance {
        closest_distance = endpoint_distance;
      }
    }
    Ok(closest_distance)
  }

  /// Measures the distance along the path to the closest projected point.
  fn compute_nearest_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let mut current_distance = 0.0;
    let mut min_path_center_distance = f64::INFINITY;
    let mut best_distance = f64::INFINITY;
    let mut segments = self.segments();

    // The legacy algorithm minimizes the distance to the center line. For
    // the winning endpoint, return the distance already traveled. For a
    // segment, also include the distance to the projection on that segment.
    // A tie keeps the first candidate encountered along the path.
    for endpoint in self.end_points() {
      let endpoint_path_center_distance = endpoint.path_center_distance(distance_style, x, y, z)?;
      if endpoint_path_center_distance < min_path_center_distance {
        // Use this endpoint.
        min_path_center_distance = endpoint_path_center_distance;
        best_distance = current_distance;
      }
      // Consider the following segment, if any.
      if let Some(segment) = segments.next() {
        let segment_path_center_distance = segment.path_center_distance(distance_style, x, y, z)?;
        if segment_path_center_distance < min_path_center_distance {
          min_path_center_distance = segment_path_center_distance;
          best_distance = distance_style.aggregate_distances(&[
            current_distance,
            segment.nearest_path_distance(distance_style, x, y, z)?,
          ]);
        }
        current_distance = distance_style
          .aggregate_distances(&[current_distance, segment.full_path_distance(distance_style)]);
      }
    }
    Ok(distance_style.from_aggregation_form(best_distance))
  }
}

impl GeoDistance for GeoDegeneratePath {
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

impl GeoDistanceShape for GeoDegeneratePath {
  fn get_distance_bounds<B: Bounds, D: DistanceStyle>(
    &self,
    bounds: &mut B,
    distance_style: &D,
    distance_value: f64,
  ) -> Result<()> {
    geo_base_distance_shape::get_distance_bounds(self, bounds, distance_style, distance_value)
  }
}

impl GeoBaseDistanceShape for GeoDegeneratePath {
  /// Returns the distance from the path's start to the first occurrence
  /// of this interior point.
  fn distance<D: DistanceStyle>(&self, distance_style: &D, x: f64, y: f64, z: f64) -> Result<f64> {
    // First look for a segment containing the point.
    let mut current_distance = 0.0;
    for segment in self.segments() {
      let distance = segment.path_distance(distance_style, x, y, z)?;
      if distance != f64::INFINITY {
        return Ok(distance_style.from_aggregation_form(
          distance_style.aggregate_distances(&[current_distance, distance]),
        ));
      }
      current_distance = distance_style
        .aggregate_distances(&[current_distance, segment.full_path_distance(distance_style)]);
    }

    // Then start over and check the circles at the endpoints.
    let mut segments = self.segments();
    current_distance = 0.0;
    for endpoint in self.end_points() {
      let distance = endpoint.path_distance(distance_style, x, y, z)?;
      if distance != f64::INFINITY {
        return Ok(distance_style.from_aggregation_form(
          distance_style.aggregate_distances(&[current_distance, distance]),
        ));
      }
      if let Some(segment) = segments.next() {
        current_distance = distance_style
          .aggregate_distances(&[current_distance, segment.full_path_distance(distance_style)]);
      }
    }
    Ok(f64::INFINITY)
  }

  /// An interior point is already on the path, so the detour is always zero.
  fn delta_distance<D: DistanceStyle>(
    &self,
    _distance_style: &D,
    _x: f64,
    _y: f64,
    _z: f64,
  ) -> Result<f64> {
    Ok(0.0)
  }

  /// Uses the entire path as a conservative bound for any distance limit.
  fn distance_bounds<B: Bounds, D: DistanceStyle>(
    &self,
    bounds: &mut B,
    _distance_style: &D,
    _distance_value: f64,
  ) -> Result<()> {
    self.get_bounds(bounds)
  }
}

impl GeoOutsideDistance for GeoDegeneratePath {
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

impl GeoBaseMembershipShape for GeoDegeneratePath {
  /// Checks endpoint distances before segment distances, then converts
  /// the minimum back from aggregation form.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let mut min_distance = f64::INFINITY;
    for endpoint in self.end_points() {
      let new_distance = endpoint.outside_distance(distance_style, x, y, z);
      if new_distance < min_distance {
        min_distance = new_distance;
      }
    }
    for segment in self.segments() {
      let new_distance = segment.outside_distance(distance_style, x, y, z)?;
      if new_distance < min_distance {
        min_distance = new_distance;
      }
    }
    Ok(distance_style.from_aggregation_form(min_distance))
  }
}

impl Membership for GeoDegeneratePath {
  /// Checks points first, then the bounded arcs between them.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    for path_point in self.end_points() {
      if path_point.is_within(x, y, z)? {
        return Ok(true);
      }
    }
    for path_segment in self.segments() {
      if path_segment.is_within(x, y, z)? {
        return Ok(true);
      }
    }
    Ok(false)
  }
}

impl GeoShape for GeoDegeneratePath {
  /// The first point is the edge sample for both a single point and a connected path.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Cow::Borrowed(&self.points[..1])
  }

  /// Tests for contact between the bounded plane and any part of the path.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    plane: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    // A segment intersects where the line common to both planes meets the
    // planet inside both sets of bounds. Coincident planes can overlap too.
    // Segments include their endpoints, so only a single point needs a
    // separate test.
    if self.end_points.len() == 1 {
      return PathComponentRef::new(&self.end_points[0], &self.points).intersects(
        plane,
        notable_points,
        bounds,
      );
    }
    for path_segment in self.segments() {
      if path_segment.intersects(plane, notable_points, bounds)? {
        return Ok(true);
      }
    }
    Ok(false)
  }
}

impl GeoAreaShape for GeoDegeneratePath {
  /// Tests a lone endpoint directly. Otherwise each segment already includes both ends.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    if self.end_points.len() == 1 {
      return PathComponentRef::new(&self.end_points[0], &self.points).intersects_shape(geo_shape);
    }
    for path_segment in self.segments() {
      if path_segment.intersects_shape(geo_shape)? {
        return Ok(true);
      }
    }
    Ok(false)
  }
}

impl GeoArea for GeoDegeneratePath {
  fn get_relationship<S: GeoShape>(&self, shape: &S) -> Result<i32> {
    geo_base_area_shape::get_relationship(self, shape)
  }
}

impl Bounded for GeoDegeneratePath {
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    geo_base_bounds::get_bounds(self, bounds)?;
    // Add the edges in traversal order. A longitude step greater than 180
    // degrees could invert the bounds.
    for path_segment in self.segments() {
      path_segment.get_bounds(bounds)?;
    }
    if self.end_points.len() == 1 {
      PathComponentRef::new(&self.end_points[0], &self.points).get_bounds(bounds)?;
    }
    Ok(())
  }
}

impl PartialEq for GeoDegeneratePath {
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base && self.points == other.points
  }
}

impl GeoDegeneratePath {
  /// Combines the planet hash with the list hash of the original points.
  pub fn hash_code(&self) -> i32 {
    let result = self.base.hash_code();
    let points_hash = self
      .points
      .iter()
      .fold(1_i32, |h, p| h.wrapping_mul(31).wrapping_add(p.hash_code()));
    result.wrapping_mul(31).wrapping_add(points_hash)
  }
}

impl Hash for GeoDegeneratePath {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.points.hash(state);
  }
}

impl Display for GeoDegeneratePath {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "GeoDegeneratePath: {{planetmodel={}, points={{[",
      self.base.planet_model
    )?;
    for (i, point) in self.points.iter().enumerate() {
      if i != 0 {
        f.write_str(", ")?;
      }
      write!(f, "{point}")?;
    }
    f.write_str("]}}")
  }
}

/// A single point forms the entire path, an end of the path, or the junction
/// of two segments. Each adjoining segment contributes one plane delimiting
/// the region for which this endpoint is a candidate for the closest point.
#[derive(Clone, Debug)]
struct SegmentEndpoint {
  base: BasePlanetObject,
  /// Position of the endpoint's center in the path.
  point_index: usize,
  /// Reversed cutoff planes from the adjoining segments, in traversal order.
  cutoff_planes: SmallVec<SidedPlane, 2>,
}

impl SegmentEndpoint {
  /// A single point has no adjoining segments.
  const NO_MEMBERSHIP: SmallVec<SidedPlane, 2> = SmallVec::new();

  /// Constructs the only point of a one-point path.
  fn new(planet_model: Arc<PlanetModel>, point_index: usize) -> Self {
    Self {
      base: BasePlanetObject::new(planet_model),
      point_index,
      cutoff_planes: Self::NO_MEMBERSHIP,
    }
  }

  /// Constructs the start or end of a path. Reversing the segment's cutoff
  /// selects the region beyond that end.
  fn with_cutoff(
    planet_model: Arc<PlanetModel>,
    point_index: usize,
    cutoff_plane: &SidedPlane,
  ) -> Self {
    Self {
      base: BasePlanetObject::new(planet_model),
      point_index,
      cutoff_planes: SmallVec::from([SidedPlane::reversed(cutoff_plane)]),
    }
  }

  /// Constructs a junction in the region beyond both neighboring segments.
  fn with_cutoffs(
    planet_model: Arc<PlanetModel>,
    point_index: usize,
    cutoff_plane1: &SidedPlane,
    cutoff_plane2: &SidedPlane,
  ) -> Self {
    Self {
      base: BasePlanetObject::new(planet_model),
      point_index,
      cutoff_planes: SmallVec::from([
        SidedPlane::reversed(cutoff_plane1),
        SidedPlane::reversed(cutoff_plane2),
      ]),
    }
  }
}

impl PathComponentRef<'_, SegmentEndpoint> {
  /// Borrows the same point used by the adjoining segments.
  fn point(&self) -> &GeoPoint {
    &self.points[self.point_index]
  }
}

impl PlanetObject for PathComponentRef<'_, SegmentEndpoint> {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl SerializableObject for PathComponentRef<'_, SegmentEndpoint> {
  /// Only the original path points have a serialized form.
  fn write<W: Write + ?Sized>(&self, _output_stream: &mut W) -> Result<()> {
    Err(LuceneError::unsupported_operation(""))
  }
}

impl GeoBounds for PathComponentRef<'_, SegmentEndpoint> {}
impl GeoBaseBounds for PathComponentRef<'_, SegmentEndpoint> {}

impl Membership for PathComponentRef<'_, SegmentEndpoint> {
  /// A zero-width endpoint contains only its center.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(self.point().is_identical_xyz(x, y, z))
  }
}

impl PathComponentRef<'_, SegmentEndpoint> {
  /// Checks whether the point belongs to the section handled by this endpoint.
  fn is_within_section(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    for m in &self.cutoff_planes {
      if !m.is_within(x, y, z)? {
        return Ok(false);
      }
    }
    Ok(true)
  }

  /// Returns the interior distance in aggregation form, or infinity for
  /// a point outside this endpoint.
  fn path_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    if !self.is_within(x, y, z)? {
      return Ok(f64::INFINITY);
    }
    Ok(
      distance_style.to_aggregation_form(distance_style.compute_distance_xyz(
        self.point(),
        x,
        y,
        z,
      )),
    )
  }

  /// Returns the distance to the endpoint in aggregation form, or infinity
  /// outside the section bounded by its cutoff planes.
  fn path_center_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    if !self.is_within_section(x, y, z)? {
      return Ok(f64::INFINITY);
    }
    Ok(
      distance_style.to_aggregation_form(distance_style.compute_distance_xyz(
        self.point(),
        x,
        y,
        z,
      )),
    )
  }

  /// Measures the distance to the endpoint without applying cutoff planes.
  fn outside_distance<D: DistanceStyle>(&self, distance_style: &D, x: f64, y: f64, z: f64) -> f64 {
    distance_style.to_aggregation_form(distance_style.compute_distance_xyz(self.point(), x, y, z))
  }

  /// An intersection requires the point to lie on the plane and within all
  /// supplied bounds. The plane's notable points are immaterial here.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    _notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    if !p.evaluate_is_zero(self.point()) {
      return Ok(false);
    }
    for m in bounds {
      if !m.is_within_vector(self.point())? {
        return Ok(false);
      }
    }
    Ok(true)
  }

  /// Tests whether the shape contains the lone endpoint.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    geo_shape.is_within_vector(self.point())
  }
}

impl Bounded for PathComponentRef<'_, SegmentEndpoint> {
  /// Adds only the endpoint itself to the bounds.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    bounds.add_point(self.point());
    Ok(())
  }
}

impl PartialEq for PathComponentRef<'_, SegmentEndpoint> {
  fn eq(&self, other: &Self) -> bool {
    self.point() == other.point()
  }
}

impl PathComponentRef<'_, SegmentEndpoint> {
  /// Returns the center's 32-bit hash. The path itself hashes its original
  /// list of points, so it never requests an endpoint hash.
  #[allow(dead_code)]
  fn hash_code(&self) -> i32 {
    self.point().hash_code()
  }
}

impl Hash for PathComponentRef<'_, SegmentEndpoint> {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.point().hash(state);
  }
}

impl Display for PathComponentRef<'_, SegmentEndpoint> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "SegmentEndpoint: {}", self.point())
  }
}

/// Precomputed data for a bounded arc through two consecutive path points.
#[derive(Debug)]
struct PathSegment {
  base: BasePlanetObject,
  /// The segment starts at `start_index` and ends at the next path point.
  start_index: usize,
  /// Complete segment lengths already computed, keyed by distance style.
  full_distance_cache: RwLock<HashMap<Identity, f64>>,
  /// Plane through the two endpoints and the planet's center, with a unit normal.
  normalized_connecting_plane: Plane,
  /// Plane through the center and the start, facing the end.
  start_cutoff_plane: SidedPlane,
  /// Plane through the center and the end, facing the start.
  end_cutoff_plane: SidedPlane,
}

impl Clone for PathSegment {
  fn clone(&self) -> Self {
    Self {
      base: self.base.clone(),
      start_index: self.start_index,
      full_distance_cache: RwLock::new(self.full_distance_cache.read().clone()),
      normalized_connecting_plane: self.normalized_connecting_plane,
      start_cutoff_plane: self.start_cutoff_plane,
      end_cutoff_plane: self.end_cutoff_plane,
    }
  }
}

impl PathSegment {
  /// Bounds the supplied connecting plane at `start` and `end`.
  fn new(
    planet_model: Arc<PlanetModel>,
    points: &[GeoPoint],
    start_index: usize,
    normalized_connecting_plane: Plane,
  ) -> Result<Self> {
    let base = BasePlanetObject::new(planet_model);
    let start = &points[start_index];
    let end = &points[start_index + 1];

    // Use the opposite endpoint as the example of the interior side of
    // each cutoff plane.
    let start_cutoff_plane = SidedPlane::new(end, &normalized_connecting_plane, start)?;
    debug_assert!(start_cutoff_plane.is_within_vector(end)?);
    debug_assert!(start_cutoff_plane.is_within_vector(start)?);
    let end_cutoff_plane = SidedPlane::new(start, &normalized_connecting_plane, end)?;
    debug_assert!(end_cutoff_plane.is_within_vector(start)?);
    debug_assert!(end_cutoff_plane.is_within_vector(end)?);
    Ok(Self {
      base,
      start_index,
      full_distance_cache: Default::default(),
      normalized_connecting_plane,
      start_cutoff_plane,
      end_cutoff_plane,
    })
  }
}

impl PathComponentRef<'_, PathSegment> {
  /// First notable point of the connecting plane.
  fn start(&self) -> &GeoPoint {
    &self.points[self.start_index]
  }

  /// Second notable point of the connecting plane.
  fn end(&self) -> &GeoPoint {
    &self.points[self.start_index + 1]
  }

  /// Returns the full segment length in aggregation form. Subsequent
  /// traversals can reuse the value for this distance style.
  fn full_path_distance<D: DistanceStyle>(&self, distance_style: &D) -> f64 {
    let key = distance_style.identity();
    if let Some(&dist) = self.full_distance_cache.read().get(key) {
      return dist;
    }
    let end = self.end();
    let dist = distance_style.to_aggregation_form(distance_style.compute_distance_xyz(
      self.start(),
      end.x,
      end.y,
      end.z,
    ));
    self.full_distance_cache.write().insert(key.clone(), dist);
    dist
  }
}

impl PlanetObject for PathComponentRef<'_, PathSegment> {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl SerializableObject for PathComponentRef<'_, PathSegment> {
  /// Only the original path points have a serialized form.
  fn write<W: Write + ?Sized>(&self, _output_stream: &mut W) -> Result<()> {
    Err(LuceneError::unsupported_operation(""))
  }
}

impl GeoBounds for PathComponentRef<'_, PathSegment> {}
impl GeoBaseBounds for PathComponentRef<'_, PathSegment> {}

impl Membership for PathComponentRef<'_, PathSegment> {
  /// Tests the two cutoff planes first, then the connecting plane itself.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(
      self.start_cutoff_plane.is_within(x, y, z)?
        && self.end_cutoff_plane.is_within(x, y, z)?
        && self
          .normalized_connecting_plane
          .evaluate_is_zero_xyz(x, y, z),
    )
  }
}

impl PathComponentRef<'_, PathSegment> {
  /// Tests the section between the cutoff planes, including off-path points.
  fn is_within_section(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(self.start_cutoff_plane.is_within(x, y, z)? && self.end_cutoff_plane.is_within(x, y, z)?)
  }

  /// Measures the distance from the query point to the center line, or
  /// returns infinity for a point beyond either end of the segment.
  fn path_center_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    if !self.is_within_section(x, y, z)? {
      return Ok(f64::INFINITY);
    }
    // Compute the perpendicular plane directly, without allocating a vector.
    // If the connecting plane is the equator, a pole lies on every meridian.
    // In that case measure from the start directly, in the style's own units.
    let perp_x = self.normalized_connecting_plane.y * z - self.normalized_connecting_plane.z * y;
    let perp_y = self.normalized_connecting_plane.z * x - self.normalized_connecting_plane.x * z;
    let perp_z = self.normalized_connecting_plane.x * y - self.normalized_connecting_plane.y * x;
    let magnitude = (perp_x * perp_x + perp_y * perp_y + perp_z * perp_z).sqrt();
    if magnitude.abs() < Vector::MINIMUM_RESOLUTION {
      return Ok(distance_style.compute_distance_xyz(self.start(), x, y, z));
    }
    let norm_factor = 1.0 / magnitude;
    let normalized_perp_plane = Plane::new(
      perp_x * norm_factor,
      perp_y * norm_factor,
      perp_z * norm_factor,
      0.0,
    );

    let intersection_points = self
      .normalized_connecting_plane
      .find_intersections(
        &self.base.planet_model,
        &normalized_perp_plane,
        Plane::NO_BOUNDS,
      )?
      .ok_or_else(|| {
        LuceneError::illegal_state("No unique intersection with the perpendicular plane")
      })?;
    let missing = || {
      LuceneError::illegal_state(format!(
        "Can't find world intersection for point x={} y={} z={}",
        format_java_float(x),
        format_java_float(y),
        format_java_float(z)
      ))
    };
    let the_point = match intersection_points.as_slice() {
      [] => return Err(missing()),
      [point] => point,
      [first, second, ..] => {
        if self.start_cutoff_plane.is_within_vector(first)?
          && self.end_cutoff_plane.is_within_vector(first)?
        {
          first
        } else if self.start_cutoff_plane.is_within_vector(second)?
          && self.end_cutoff_plane.is_within_vector(second)?
        {
          second
        } else {
          return Err(missing());
        }
      },
    };
    Ok(distance_style.to_aggregation_form(distance_style.compute_distance_xyz(the_point, x, y, z)))
  }

  /// Measures the distance from the start to the nearest point on the
  /// center line, in aggregation form. Points beyond the ends give infinity.
  fn nearest_path_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    if !self.is_within_section(x, y, z)? {
      return Ok(f64::INFINITY);
    }
    // Form the perpendicular plane without a temporary vector. At a pole
    // of the connecting plane there is no unique projection. Choose the
    // start of the segment, so the distance traveled along it is zero.
    let perp_x = self.normalized_connecting_plane.y * z - self.normalized_connecting_plane.z * y;
    let perp_y = self.normalized_connecting_plane.z * x - self.normalized_connecting_plane.x * z;
    let perp_z = self.normalized_connecting_plane.x * y - self.normalized_connecting_plane.y * x;
    let magnitude = (perp_x * perp_x + perp_y * perp_y + perp_z * perp_z).sqrt();
    if magnitude.abs() < Vector::MINIMUM_RESOLUTION {
      return Ok(distance_style.to_aggregation_form(0.0));
    }
    let norm_factor = 1.0 / magnitude;
    let normalized_perp_plane = Plane::new(
      perp_x * norm_factor,
      perp_y * norm_factor,
      perp_z * norm_factor,
      0.0,
    );

    let intersection_points = self
      .normalized_connecting_plane
      .find_intersections(
        &self.base.planet_model,
        &normalized_perp_plane,
        Plane::NO_BOUNDS,
      )?
      .ok_or_else(|| {
        LuceneError::illegal_state("No unique intersection with the perpendicular plane")
      })?;
    let missing = || {
      LuceneError::illegal_state(format!(
        "Can't find world intersection for point x={} y={} z={}",
        format_java_float(x),
        format_java_float(y),
        format_java_float(z)
      ))
    };
    let the_point = match intersection_points.as_slice() {
      [] => return Err(missing()),
      [point] => point,
      [first, second, ..] => {
        if self.start_cutoff_plane.is_within_vector(first)?
          && self.end_cutoff_plane.is_within_vector(first)?
        {
          first
        } else if self.start_cutoff_plane.is_within_vector(second)?
          && self.end_cutoff_plane.is_within_vector(second)?
        {
          second
        } else {
          return Err(missing());
        }
      },
    };
    Ok(
      distance_style.to_aggregation_form(distance_style.compute_distance_xyz(
        self.start(),
        the_point.x,
        the_point.y,
        the_point.z,
      )),
    )
  }

  /// Returns the interior distance in aggregation form. It includes the
  /// distance to the center line and the distance along the segment.
  fn path_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    if !self.is_within(x, y, z)? {
      return Ok(f64::INFINITY);
    }
    // Form the perpendicular plane without a temporary vector. If it
    // degenerates, use the distance from the start to the point directly.
    let perp_x = self.normalized_connecting_plane.y * z - self.normalized_connecting_plane.z * y;
    let perp_y = self.normalized_connecting_plane.z * x - self.normalized_connecting_plane.x * z;
    let perp_z = self.normalized_connecting_plane.x * y - self.normalized_connecting_plane.y * x;
    let magnitude = (perp_x * perp_x + perp_y * perp_y + perp_z * perp_z).sqrt();
    if magnitude.abs() < Vector::MINIMUM_RESOLUTION {
      return Ok(
        distance_style.to_aggregation_form(distance_style.compute_distance_xyz(
          self.start(),
          x,
          y,
          z,
        )),
      );
    }
    let norm_factor = 1.0 / magnitude;
    let normalized_perp_plane = Plane::new(
      perp_x * norm_factor,
      perp_y * norm_factor,
      perp_z * norm_factor,
      0.0,
    );

    // Computing two independent plane distances would find the same
    // intersection twice. Reuse it for both terms of the distance.
    let intersection_points = self
      .normalized_connecting_plane
      .find_intersections(
        &self.base.planet_model,
        &normalized_perp_plane,
        Plane::NO_BOUNDS,
      )?
      .ok_or_else(|| {
        LuceneError::illegal_state("No unique intersection with the perpendicular plane")
      })?;
    let missing = || {
      LuceneError::illegal_state(format!(
        "Can't find world intersection for point x={} y={} z={}",
        format_java_float(x),
        format_java_float(y),
        format_java_float(z)
      ))
    };
    let the_point = match intersection_points.as_slice() {
      [] => return Err(missing()),
      [point] => point,
      [first, second, ..] => {
        if self.start_cutoff_plane.is_within_vector(first)?
          && self.end_cutoff_plane.is_within_vector(first)?
        {
          first
        } else if self.start_cutoff_plane.is_within_vector(second)?
          && self.end_cutoff_plane.is_within_vector(second)?
        {
          second
        } else {
          return Err(missing());
        }
      },
    };
    Ok(distance_style.aggregate_distances(&[
      distance_style.to_aggregation_form(distance_style.compute_distance_xyz(the_point, x, y, z)),
      distance_style.to_aggregation_form(distance_style.compute_distance_xyz(
        self.start(),
        the_point.x,
        the_point.y,
        the_point.z,
      )),
    ]))
  }

  /// Compares the distance to the bounded plane with both endpoint distances.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let distance = distance_style.compute_plane_distance_xyz(
      &self.base.planet_model,
      &self.normalized_connecting_plane,
      x,
      y,
      z,
      &[&self.start_cutoff_plane, &self.end_cutoff_plane],
    )?;
    let start_distance = distance_style.compute_distance_xyz(self.start(), x, y, z);
    let end_distance = distance_style.compute_distance_xyz(self.end(), x, y, z);
    Ok(CoreHelper::min_f64(
      CoreHelper::min_f64(start_distance, end_distance),
      distance,
    ))
  }

  /// Tests the bounded arc against a plane. The two ends supply the notable
  /// points for the connecting plane when the planes coincide.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    self.normalized_connecting_plane.intersects(
      &self.base.planet_model,
      p,
      &[self.start(), self.end()],
      notable_points,
      bounds,
      &[&self.start_cutoff_plane, &self.end_cutoff_plane],
    )
  }

  /// Tests the shape against the connecting plane between both cutoffs.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    geo_shape.intersects(
      &self.normalized_connecting_plane,
      &[self.start(), self.end()],
      &[&self.start_cutoff_plane, &self.end_cutoff_plane],
    )
  }
}

impl Bounded for PathComponentRef<'_, PathSegment> {
  /// Includes the segment's extrema, corner points and bounded arc.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    geo_base_bounds::get_bounds(self, bounds)?;
    bounds
      .add_point(self.start())
      .add_point(self.end())
      .add_plane(
        &self.base.planet_model,
        &self.normalized_connecting_plane,
        &[&self.start_cutoff_plane, &self.end_cutoff_plane],
      )?;
    Ok(())
  }
}

impl Display for PathComponentRef<'_, PathSegment> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "PathSegment: {} to {}", self.start(), self.end())
  }
}
