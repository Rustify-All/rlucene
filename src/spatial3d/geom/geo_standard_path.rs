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
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::{format_java_float, java_sin_cos};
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
  SerializableObject, read_double, read_point_array, write_double, write_point_array,
};
use crate::spatial3d::geom::sided_plane::SidedPlane;
use crate::spatial3d::geom::vector::Vector;
use crate::spatial3d::geom::xyz_bounds::XYZBounds;
use parking_lot::RwLock;
use smallvec::SmallVec;
use std::borrow::Cow;
use std::collections::HashMap;
use std::f64::consts::PI;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::sync::Arc;

/// A path across a planet's surface with a fixed angular half-width.
///
/// Follow the center line from the first point, then turn at a right angle
/// to reach the target. A single point defines a circular path.
#[derive(Clone, Debug)]
pub struct GeoStandardPath {
  base: BasePlanetObject,
  /// Angular half-width of the corridor, in radians.
  cutoff_angle: f64,
  /// Original points in traversal order. The tree stores indices into this list.
  points: Vec<GeoPoint>,
  /// Balanced tree containing alternating endpoints and segments.
  root_component: PathComponentEnum,
  /// Only a one-point path needs a separate sample. Otherwise the first
  /// endpoint already holds the upper left corner of the first segment.
  circle_edge_point: Option<GeoPoint>,
}

/// Collects vertices until [`GeoStandardPathBuilder::done`] builds the path.
#[derive(Debug)]
pub struct GeoStandardPathBuilder {
  base: BasePlanetObject,
  cutoff_angle: f64,
  /// Scales the planet's minimum magnitude to a common segment offset.
  sin_angle: f64,
  points: Vec<GeoPoint>,
}

impl GeoStandardPath {
  /// Constructs a complete path through `path_points`.
  ///
  /// # Errors
  ///
  /// Rejects an invalid half-width, an empty path or a segment whose
  /// boundaries cannot be located unambiguously on the planet.
  pub fn new(
    planet_model: Arc<PlanetModel>,
    max_cutoff_angle: f64,
    path_points: Vec<GeoPoint>,
  ) -> Result<Self> {
    let mut builder = Self::empty(planet_model, max_cutoff_angle)?;
    builder.points = path_points;
    builder.done()
  }

  /// Begins a path. Call [`GeoStandardPathBuilder::add_point`] for each vertex
  /// and then [`GeoStandardPathBuilder::done`].
  ///
  /// # Errors
  ///
  /// The half-width must be greater than zero and at most π/2 radians.
  pub fn empty(
    planet_model: Arc<PlanetModel>,
    max_cutoff_angle: f64,
  ) -> Result<GeoStandardPathBuilder> {
    let base = BasePlanetObject::new(planet_model);
    if max_cutoff_angle <= 0.0 || max_cutoff_angle > PI * 0.5 {
      return Err(LuceneError::illegal_argument("Cutoff angle out of bounds"));
    }
    let cutoff_angle = max_cutoff_angle;
    // Only the sine is needed for the segment offset.
    let (sin_angle, _) = java_sin_cos(max_cutoff_angle);
    Ok(GeoStandardPathBuilder {
      base,
      cutoff_angle,
      sin_angle,
      points: Vec::new(),
    })
  }
}

impl GeoStandardPathBuilder {
  /// Appends the next point using latitude and longitude in radians.
  ///
  /// # Errors
  ///
  /// Returns an error if either angle is out of range.
  pub fn add_point(&mut self, lat: f64, lon: f64) -> Result<()> {
    let point = GeoPoint::new(self.base.get_planet_model(), lat, lon)?;
    self.points.push(point);
    Ok(())
  }

  /// Builds all segments, their endpoints and the balanced tree used by queries.
  ///
  /// Consumes the builder even if construction fails.
  ///
  /// # Errors
  ///
  /// Rejects an empty path and propagates errors from plane construction,
  /// intersections and component bounds.
  pub fn done(self) -> Result<GeoStandardPath> {
    if self.points.is_empty() {
      return Err(LuceneError::illegal_argument(
        "Path must have at least one point",
      ));
    }
    let points = self.points;
    let planet_model = self.base.get_planet_model();
    let mut end_points = Vec::with_capacity(points.len());
    let mut segments = Vec::with_capacity(points.len());
    // Use a common offset based on the minimum magnitude of the entire ellipsoid.
    let cutoff_offset = self.sin_angle * planet_model.get_minimum_magnitude();

    // Build a balanced binary tree. Push components in order, merge entries of
    // equal depth into a PathNode, then merge the remaining stack to one root.
    // A predecessor is always a segment. Endpoints are added only in the next pass.
    let mut last_component = None;
    for (start_index, pair) in points.windows(2).enumerate() {
      let last_point = &pair[0];
      let end = &pair[1];
      let normalized_connecting_plane = Plane::from_points(last_point, end)?;
      let new_component = Arc::new(PathSegment::new(
        planet_model.clone(),
        last_component,
        &points,
        start_index,
        normalized_connecting_plane,
        cutoff_offset,
      )?);
      segments.push(new_component.clone());
      last_component = Some(new_component);
    }
    let circle_edge_point;
    if segments.is_empty() {
      // Simple circle. Compute two points at the cutoff angle and use them
      // to obtain the plane perpendicular to the circle.
      let lat = points[0].get_latitude();
      let lon = points[0].get_longitude();
      let mut upper_lat = lat + self.cutoff_angle;
      let mut upper_lon = lon;
      if upper_lat > PI * 0.5 {
        upper_lon += PI;
        if upper_lon > PI {
          upper_lon -= 2.0 * PI;
        }
        upper_lat = PI - upper_lat;
      }
      let mut lower_lat = lat - self.cutoff_angle;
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
      let point = &points[0];
      // The normal plane contains the Z axis and a point on this meridian.
      let normal_plane =
        Plane::construct_normalized_z_plane_from_points(&[&upper_point, &lower_point, point])?
          .ok_or_else(|| {
            LuceneError::illegal_state("Cannot construct a normal plane for the path endpoint")
          })?;
      let only_endpoint = Arc::new(CircleSegmentEndpoint::with_normal(
        planet_model.clone(),
        None,
        &points,
        0,
        &normal_plane,
        &upper_point,
        &lower_point,
      )?);
      end_points.push(PathComponentEnum::Circle(only_endpoint.clone()));
      circle_edge_point = Some(
        only_endpoint
          .circle_plane
          .get_sample_intersection_point(planet_model, &normal_plane)?
          .ok_or_else(|| LuceneError::illegal_state("Cannot find the edge of the path endpoint"))?,
      );
    } else {
      let first_segment = &segments[0];
      // The start endpoint uses the first segment's start cutoff plane.
      let start_endpoint = CutoffSingleCircleSegmentEndpoint::new(
        planet_model.clone(),
        None,
        &points,
        first_segment.start_index,
        &first_segment.start_cutoff_plane,
        &first_segment.ulhc,
        &first_segment.llhc,
      )?;
      end_points.push(PathComponentEnum::Single(Arc::new(start_endpoint)));
      circle_edge_point = None;
      for (i, current_segment) in segments.iter().enumerate().skip(1) {
        // Dual circles also cover segments which join in a straight line.
        let prev_segment = &segments[i - 1];
        end_points.push(PathComponentEnum::Dual(Arc::new(
          CutoffDualCircleSegmentEndpoint::new(
            planet_model.clone(),
            Some(prev_segment.clone()),
            &points,
            current_segment.start_index,
            &prev_segment.end_cutoff_plane,
            &current_segment.start_cutoff_plane,
            &prev_segment.urhc,
            &prev_segment.lrhc,
            &current_segment.ulhc,
            &current_segment.llhc,
          )?,
        )));
      }
      // Final endpoint and end cutoff plane of the last segment.
      let last_segment = &segments[segments.len() - 1];
      end_points.push(PathComponentEnum::Single(Arc::new(
        CutoffSingleCircleSegmentEndpoint::new(
          planet_model.clone(),
          Some(last_segment.clone()),
          &points,
          last_segment.start_index + 1,
          &last_segment.end_cutoff_plane,
          &last_segment.urhc,
          &last_segment.lrhc,
        )?,
      )));
    }
    let mut tree_builder = TreeBuilder::new(segments.len() + end_points.len(), &points);
    // There is one more endpoint than segment. Add the first endpoint and then pairs.
    let mut end_points = end_points.into_iter();
    let first = end_points
      .next()
      .ok_or_else(|| LuceneError::illegal_state("Missing initial path endpoint"))?;
    tree_builder.add_component(first)?;
    for (segment, endpoint) in segments.into_iter().zip(end_points) {
      tree_builder.add_component(PathComponentEnum::Segment(segment))?;
      tree_builder.add_component(endpoint)?;
    }
    let root_component = tree_builder
      .get_root()?
      .ok_or_else(|| LuceneError::illegal_state("Missing path root"))?;
    Ok(GeoStandardPath {
      base: self.base,
      cutoff_angle: self.cutoff_angle,
      points,
      root_component,
      circle_edge_point,
    })
  }
}

impl GeoStandardPath {
  /// Reads the half-width followed by the original path points.
  ///
  /// # Errors
  ///
  /// Propagates stream errors and the construction errors of [`Self::new`].
  pub fn read<R: Read + ?Sized>(
    planet_model: Arc<PlanetModel>,
    input_stream: &mut R,
  ) -> Result<Self> {
    let angle = read_double(input_stream)?;
    let points = read_point_array(&planet_model, input_stream)?;
    Self::new(planet_model, angle, points)
  }

  fn root_component(&self) -> PathComponentRef<'_, PathComponentEnum> {
    PathComponentRef::new(&self.root_component, &self.points)
  }
}

impl SerializableObject for GeoStandardPath {
  /// Writes only the data needed to rebuild the component tree.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    write_double(output_stream, self.cutoff_angle)?;
    write_point_array(output_stream, &self.points)
  }
}

impl PlanetObject for GeoStandardPath {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoArea for GeoStandardPath {
  fn get_relationship<S: GeoShape>(&self, shape: &S) -> Result<i32> {
    geo_base_area_shape::get_relationship(self, shape)
  }
}

impl GeoBounds for GeoStandardPath {}
impl GeoBaseBounds for GeoStandardPath {}
impl GeoBaseShape for GeoStandardPath {}
impl GeoMembershipShape for GeoStandardPath {}
impl GeoBaseAreaShape for GeoStandardPath {}
impl GeoBasePath for GeoStandardPath {}

impl GeoPath for GeoStandardPath {
  /// Finds the shortest distance to the center line across all sections.
  fn compute_path_center_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    Ok(
      distance_style.from_aggregation_form(self.root_component().path_center_distance(
        distance_style,
        x,
        y,
        z,
      )?),
    )
  }

  /// Reports the distance along the path to the nearest projection.
  fn compute_nearest_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let Some(distance_pair) = self
      .root_component()
      .nearest_distance(distance_style, x, y, z)?
    else {
      return Ok(f64::INFINITY);
    };
    Ok(distance_style.from_aggregation_form(distance_pair.distance_along_path))
  }
}

impl GeoDistance for GeoStandardPath {
  /// Measures from the first vertex along the path and then to the point.
  fn compute_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    geo_base_distance_shape::compute_distance(self, distance_style, point)
  }

  /// Returns positive infinity for a point outside the path.
  fn compute_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    geo_base_distance_shape::compute_distance_xyz(self, distance_style, x, y, z)
  }

  /// Measures a round trip from the path to a point in the corridor.
  fn compute_delta_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    geo_base_distance_shape::compute_delta_distance(self, distance_style, point)
  }

  /// Measures the extra distance of leaving the center line and returning.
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

impl GeoDistanceShape for GeoStandardPath {
  /// Adds bounds for all path points within the given distance limit.
  fn get_distance_bounds<B: Bounds, D: DistanceStyle>(
    &self,
    bounds: &mut B,
    distance_style: &D,
    distance_value: f64,
  ) -> Result<()> {
    geo_base_distance_shape::get_distance_bounds(self, bounds, distance_style, distance_value)
  }
}

impl GeoOutsideDistance for GeoStandardPath {
  /// Measures the separation between a surface point and this path.
  fn compute_outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    geo_base_membership_shape::compute_outside_distance(self, distance_style, point)
  }

  /// Returns zero inside the path, including its boundary.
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

impl GeoBaseDistanceShape for GeoStandardPath {
  /// Measures the shortest route from the start, including the perpendicular leg.
  fn distance<D: DistanceStyle>(&self, distance_style: &D, x: f64, y: f64, z: f64) -> Result<f64> {
    Ok(
      distance_style.from_aggregation_form(self.root_component().distance(
        distance_style,
        x,
        y,
        z,
      )?),
    )
  }

  /// Returns the cost of a round trip from the center line to the point.
  fn delta_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    Ok(
      distance_style.from_aggregation_form(self.root_component().path_delta_distance(
        distance_style,
        x,
        y,
        z,
      )?),
    )
  }

  /// Uses the entire path as a conservative bound for a finite distance.
  fn distance_bounds<B: Bounds, D: DistanceStyle>(
    &self,
    bounds: &mut B,
    _distance_style: &D,
    _distance_value: f64,
  ) -> Result<()> {
    self.get_bounds(bounds)
  }
}

impl GeoBaseMembershipShape for GeoStandardPath {
  /// Checks the exterior of each segment and endpoint.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    Ok(
      distance_style.from_aggregation_form(self.root_component().outside_distance(
        distance_style,
        x,
        y,
        z,
      )?),
    )
  }
}

impl Membership for GeoStandardPath {
  /// Checks the components whose bounds contain the point.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    self.root_component().is_within(x, y, z)
  }
}

impl GeoShape for GeoStandardPath {
  /// Borrows the boundary sample from the first segment or the only circle.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    if let Some(point) = &self.circle_edge_point {
      return Cow::Borrowed(std::slice::from_ref(point));
    }
    // The tree preserves traversal order. Its leftmost leaf is the starting
    // endpoint, whose first notable point is the segment's ULHC.
    let mut first = &self.root_component;
    while let PathComponentEnum::Node(node) = first {
      first = &node.child1;
    }
    let PathComponentEnum::Single(start) = first else {
      panic_invariant!(
        "The path builder inserts the starting endpoint before the first segment",
        "A path with segments starts with a single-circle endpoint"
      );
    };
    Cow::Borrowed(std::slice::from_ref(start.notable_points[0].as_ref()))
  }

  /// Tests exterior edges and endpoint cones against a bounded plane.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    plane: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    // Intersect each exterior plane with the query plane, then test where
    // that line meets the planet. Overlapping segments can also produce hits.
    // Computing plane bounds for early rejection in the tree remains disabled
    // because randomized tests found failures.
    let plane_bounds = None;
    self
      .root_component()
      .intersects(plane, plane_bounds, notable_points, bounds)
  }
}
impl GeoAreaShape for GeoStandardPath {
  /// Tests the shape against the components in traversal order.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    self.root_component().intersects_shape(geo_shape)
  }
}

impl Bounded for GeoStandardPath {
  /// Includes the planet's extreme points before adding the component bounds.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    geo_base_bounds::get_bounds(self, bounds)?;
    self.root_component().get_bounds(bounds)
  }
}

impl PartialEq for GeoStandardPath {
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base
      && self.cutoff_angle == other.cutoff_angle
      && self.points == other.points
  }
}

impl GeoStandardPath {
  /// Combines the planet, half-width and ordered point list using Java's hash.
  pub fn hash_code(&self) -> i32 {
    let result = self.base.hash_code();
    let temp = BitUtil::double_to_long_bits(self.cutoff_angle) as u64;
    let result = result
      .wrapping_mul(31)
      .wrapping_add((temp ^ (temp >> 32)) as i32);
    let points_hash = self
      .points
      .iter()
      .fold(1_i32, |h, p| h.wrapping_mul(31).wrapping_add(p.hash_code()));
    result.wrapping_mul(31).wrapping_add(points_hash)
  }
}

impl Hash for GeoStandardPath {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    BitUtil::double_to_long_bits(self.cutoff_angle).hash(state);
    self.points.hash(state);
  }
}

impl fmt::Display for GeoStandardPath {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "GeoStandardPath: {{planetmodel={}",
      self.get_planet_model()
    )?;
    write!(
      f,
      ", width={}({})",
      format_java_float(self.cutoff_angle),
      format_java_float(self.cutoff_angle * 180.0 / PI)
    )?;
    f.write_str(", points={[")?;
    for (i, point) in self.points.iter().enumerate() {
      if i != 0 {
        f.write_str(", ")?;
      }
      write!(f, "{point}")?;
    }
    f.write_str("]}}")
  }
}

/// A projection is selected by distance to the center line. The result
/// reported to the caller is the distance along the path to that projection.
struct DistancePair {
  path_center_distance: f64,
  distance_along_path: f64,
}

impl fmt::Display for DistancePair {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "DistancePair: pathCenterDistance={},distanceAlongPath={}",
      format_java_float(self.path_center_distance),
      format_java_float(self.distance_along_path)
    )
  }
}

/// Common behavior of segments, endpoints and interior tree nodes.
/// Membership tests and bounds are supplied by the corresponding traits.
trait PathComponent: Membership + Bounded + fmt::Display {
  /// Tests only the cutoff planes, ignoring the width of the path.
  #[allow(dead_code)]
  fn is_within_section_vector(&self, point: &Vector) -> Result<bool>;

  /// Tests the same section using Cartesian coordinates.
  fn is_within_section(&self, x: f64, y: f64, z: f64) -> Result<bool>;

  /// Distance from the beginning of the path to this component, in aggregation form.
  fn get_starting_distance<D: DistanceStyle>(&self, distance_style: &D) -> f64;

  /// Total distance this component adds to the path.
  fn full_path_distance<D: DistanceStyle>(&self, distance_style: &D) -> f64;

  /// Distance from the beginning of the path including the perpendicular
  /// leg to a point inside the corridor.
  fn distance<D: DistanceStyle>(&self, distance_style: &D, x: f64, y: f64, z: f64) -> Result<f64>;

  /// Finds the closest projection on a segment or endpoint. The legacy
  /// nearest-distance calculation minimizes distance to the center line
  /// and returns the corresponding distance along the path, so both values
  /// must travel up the tree together.
  fn nearest_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<Option<DistancePair>>;

  /// Distance from this component's start to the supplied point.
  fn path_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64>;

  /// Cost of the excursion from the path and back, in aggregation form.
  fn path_delta_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64>;

  /// Distance from the segment start to the projection, when reachable.
  fn nearest_path_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64>;

  /// Distance to the center line, or infinity outside this section.
  fn path_center_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64>;

  /// Exterior distance to the component.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64>;

  /// Tests intersections with the part of `p` lying within `bounds`.
  /// Optional plane bounds let a node reject disjoint boxes before descent.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    plane_bounds: Option<&XYZBounds>,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool>;

  /// Tests intersections with another shape's boundary.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool>;
}

/// A node owns its children. Segments also serve as predecessors for
/// later components, and clones of a path can share the finished tree.
#[derive(Clone, Debug)]
enum PathComponentEnum {
  Node(Arc<PathNode>),
  Segment(Arc<PathSegment>),
  Circle(Arc<CircleSegmentEndpoint>),
  Single(Arc<CutoffSingleCircleSegmentEndpoint>),
  Dual(Arc<CutoffDualCircleSegmentEndpoint>),
}

macro_rules! dispatch_component {
  ($component:expr, $method:ident($($arg:expr),*)) => {
    match $component.component {
      PathComponentEnum::Node(node) => $component.with_component(node.as_ref()).$method($($arg),*),
      PathComponentEnum::Segment(segment) => $component.with_component(segment.as_ref()).$method($($arg),*),
      PathComponentEnum::Circle(circle) => $component.with_component(circle.as_ref()).$method($($arg),*),
      PathComponentEnum::Single(single) => $component.with_component(single.as_ref()).$method($($arg),*),
      PathComponentEnum::Dual(dual) => $component.with_component(dual.as_ref()).$method($($arg),*),
    }
  };
}

impl Membership for PathComponentRef<'_, PathComponentEnum> {
  fn is_within_vector(&self, point: &Vector) -> Result<bool> {
    dispatch_component!(self, is_within_vector(point))
  }

  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    dispatch_component!(self, is_within(x, y, z))
  }
}

impl PathComponent for PathComponentRef<'_, PathComponentEnum> {
  fn is_within_section_vector(&self, point: &Vector) -> Result<bool> {
    dispatch_component!(self, is_within_section_vector(point))
  }

  fn is_within_section(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    dispatch_component!(self, is_within_section(x, y, z))
  }

  fn get_starting_distance<D: DistanceStyle>(&self, distance_style: &D) -> f64 {
    dispatch_component!(self, get_starting_distance(distance_style))
  }

  fn full_path_distance<D: DistanceStyle>(&self, distance_style: &D) -> f64 {
    dispatch_component!(self, full_path_distance(distance_style))
  }

  fn distance<D: DistanceStyle>(&self, distance_style: &D, x: f64, y: f64, z: f64) -> Result<f64> {
    dispatch_component!(self, distance(distance_style, x, y, z))
  }

  fn nearest_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<Option<DistancePair>> {
    dispatch_component!(self, nearest_distance(distance_style, x, y, z))
  }

  fn path_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    dispatch_component!(self, path_distance(distance_style, x, y, z))
  }

  fn path_delta_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    dispatch_component!(self, path_delta_distance(distance_style, x, y, z))
  }

  fn nearest_path_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    dispatch_component!(self, nearest_path_distance(distance_style, x, y, z))
  }

  fn path_center_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    dispatch_component!(self, path_center_distance(distance_style, x, y, z))
  }

  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    dispatch_component!(self, outside_distance(distance_style, x, y, z))
  }

  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    plane_bounds: Option<&XYZBounds>,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    dispatch_component!(self, intersects(p, plane_bounds, notable_points, bounds))
  }

  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    dispatch_component!(self, intersects_shape(geo_shape))
  }
}
impl Bounded for PathComponentRef<'_, PathComponentEnum> {
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    dispatch_component!(self, get_bounds(bounds))
  }
}

impl fmt::Display for PathComponentRef<'_, PathComponentEnum> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    dispatch_component!(self, fmt(f))
  }
}

/// A binary node caches Cartesian bounds for its two ordered children.
#[derive(Debug)]
struct PathNode {
  child1: PathComponentEnum,
  child2: PathComponentEnum,
  bounds: XYZBounds,
}
impl PathNode {
  fn new(
    child1: PathComponentEnum,
    child2: PathComponentEnum,
    points: &[GeoPoint],
  ) -> Result<Self> {
    let mut bounds = XYZBounds::new();
    PathComponentRef::new(&child1, points).get_bounds(&mut bounds)?;
    PathComponentRef::new(&child2, points).get_bounds(&mut bounds)?;
    Ok(Self {
      child1,
      child2,
      bounds,
    })
  }
}

impl PathComponentRef<'_, PathNode> {
  fn child1(&self) -> PathComponentRef<'_, PathComponentEnum> {
    self.with_component(&self.child1)
  }

  fn child2(&self) -> PathComponentRef<'_, PathComponentEnum> {
    self.with_component(&self.child2)
  }
}

impl Membership for PathComponentRef<'_, PathNode> {
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    // Reject points outside the cached bounds before testing either child.
    let missing = || LuceneError::illegal_state("Path node has incomplete XYZ bounds");
    if x < self.bounds.get_minimum_x().ok_or_else(missing)?
      || x > self.bounds.get_maximum_x().ok_or_else(missing)?
      || y < self.bounds.get_minimum_y().ok_or_else(missing)?
      || y > self.bounds.get_maximum_y().ok_or_else(missing)?
      || z < self.bounds.get_minimum_z().ok_or_else(missing)?
      || z > self.bounds.get_maximum_z().ok_or_else(missing)?
    {
      return Ok(false);
    }
    Ok(self.child1().is_within(x, y, z)? || self.child2().is_within(x, y, z)?)
  }
}

impl PathComponent for PathComponentRef<'_, PathNode> {
  fn is_within_section_vector(&self, point: &Vector) -> Result<bool> {
    Ok(
      self.child1().is_within_section_vector(point)?
        || self.child2().is_within_section_vector(point)?,
    )
  }

  fn is_within_section(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(self.child1().is_within_section(x, y, z)? || self.child2().is_within_section(x, y, z)?)
  }

  fn get_starting_distance<D: DistanceStyle>(&self, distance_style: &D) -> f64 {
    self.child1().get_starting_distance(distance_style)
  }

  fn distance<D: DistanceStyle>(&self, distance_style: &D, x: f64, y: f64, z: f64) -> Result<f64> {
    if !self.is_within(x, y, z)? {
      return Ok(f64::INFINITY);
    }
    let child1_distance = self.child1().distance(distance_style, x, y, z)?;
    let child2_distance = self.child2().distance(distance_style, x, y, z)?;
    Ok(CoreHelper::min_f64(child1_distance, child2_distance))
  }

  fn nearest_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<Option<DistancePair>> {
    // Testing the whole section first would repeat work without an early exit.
    let first_child_distance = self.child1().nearest_distance(distance_style, x, y, z)?;
    let second_child_distance = self.child2().nearest_distance(distance_style, x, y, z)?;
    let Some(first) = first_child_distance else {
      return Ok(second_child_distance);
    };
    let Some(second) = second_child_distance else {
      return Ok(Some(first));
    };
    // Minimize path center distance, then distance along the path.
    if first.path_center_distance < second.path_center_distance {
      Ok(Some(first))
    } else if second.path_center_distance < first.path_center_distance {
      Ok(Some(second))
    } else if first.distance_along_path < second.distance_along_path {
      Ok(Some(first))
    } else {
      Ok(Some(second))
    }
  }

  fn full_path_distance<D: DistanceStyle>(&self, distance_style: &D) -> f64 {
    distance_style.aggregate_distances(&[
      self.child1().full_path_distance(distance_style),
      self.child2().full_path_distance(distance_style),
    ])
  }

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
    Ok(CoreHelper::min_f64(
      self.child1().path_distance(distance_style, x, y, z)?,
      distance_style.aggregate_distances(&[
        self.child1().full_path_distance(distance_style),
        self.child2().path_distance(distance_style, x, y, z)?,
      ]),
    ))
  }

  fn path_delta_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    if !self.is_within(x, y, z)? {
      return Ok(f64::INFINITY);
    }
    Ok(CoreHelper::min_f64(
      self.child1().path_delta_distance(distance_style, x, y, z)?,
      self.child2().path_delta_distance(distance_style, x, y, z)?,
    ))
  }

  fn nearest_path_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    // A section test would repeat the traversal without an early exit.
    Ok(CoreHelper::min_f64(
      self
        .child1()
        .nearest_path_distance(distance_style, x, y, z)?,
      self
        .child2()
        .nearest_path_distance(distance_style, x, y, z)?,
    ))
  }

  fn path_center_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    // A section test would repeat the traversal without an early exit.
    Ok(CoreHelper::min_f64(
      self
        .child1()
        .path_center_distance(distance_style, x, y, z)?,
      self
        .child2()
        .path_center_distance(distance_style, x, y, z)?,
    ))
  }

  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    // Exterior distance must account for all sections.
    Ok(CoreHelper::min_f64(
      self.child1().outside_distance(distance_style, x, y, z)?,
      self.child2().outside_distance(distance_style, x, y, z)?,
    ))
  }

  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    plane_bounds: Option<&XYZBounds>,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    // Disjoint Cartesian boxes rule out an intersection.
    if plane_bounds.is_some_and(|v| !v.overlaps(&self.bounds)) {
      return Ok(false);
    }
    Ok(
      self
        .child1()
        .intersects(p, plane_bounds, notable_points, bounds)?
        || self
          .child2()
          .intersects(p, plane_bounds, notable_points, bounds)?,
    )
  }

  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    Ok(self.child1().intersects_shape(geo_shape)? || self.child2().intersects_shape(geo_shape)?)
  }
}

impl Bounded for PathComponentRef<'_, PathNode> {
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    // Only XYZ bounds can be merged directly. Other bounds need both children.
    if let Some(xyz) = bounds.as_xyz_bounds_mut() {
      self.bounds.add_bounds(xyz)?;
    } else {
      self.child1().get_bounds(bounds)?;
      self.child2().get_bounds(bounds)?;
    }
    Ok(())
  }
}

impl fmt::Display for PathComponentRef<'_, PathNode> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "PathNode ({}) ({})", self.child1(), self.child2())
  }
}

/// Endpoints fill the gaps between segments. A lone vertex has a full
/// circle, the first and last vertices have one clipped circle each,
/// and interior joints use two clipped circles, including straight joints.
trait SegmentEndpoint: PathComponent {
  fn base(&self) -> PathComponentRef<'_, BaseSegmentEndpoint>;
}

/// State common to every endpoint. A bare endpoint has no area, and its
/// section has no cutoff planes.
#[derive(Debug)]
struct BaseSegmentEndpoint {
  planet: BasePlanetObject,
  /// Segment immediately before this endpoint, absent at the start.
  previous: Option<Arc<PathSegment>>,
  /// Index of the center in the path vertices.
  point_index: usize,
}

impl BaseSegmentEndpoint {
  fn new(
    planet_model: Arc<PlanetModel>,
    previous: Option<Arc<PathSegment>>,
    point_index: usize,
  ) -> Self {
    Self {
      planet: BasePlanetObject::new(planet_model),
      previous,
      point_index,
    }
  }
}

impl PathComponentRef<'_, BaseSegmentEndpoint> {
  /// Shares the original point, including its lazily computed angles.
  fn point(&self) -> &GeoPoint {
    &self.points[self.point_index]
  }
}

impl SegmentEndpoint for PathComponentRef<'_, BaseSegmentEndpoint> {
  fn base(&self) -> PathComponentRef<'_, BaseSegmentEndpoint> {
    PathComponentRef::new(self.component, self.points)
  }
}

impl Membership for PathComponentRef<'_, BaseSegmentEndpoint> {
  fn is_within_vector(&self, _point: &Vector) -> Result<bool> {
    Ok(false)
  }

  fn is_within(&self, _x: f64, _y: f64, _z: f64) -> Result<bool> {
    Ok(false)
  }
}

// Membership, section and projection tests must use the full endpoint,
// including any cutoff planes supplied by the concrete type.
impl PathComponentRef<'_, BaseSegmentEndpoint> {
  fn get_starting_distance<D: DistanceStyle>(&self, distance_style: &D) -> f64 {
    let Some(previous) = self.previous.as_deref() else {
      return distance_style.to_aggregation_form(0.0);
    };
    let previous = self.with_component(previous);
    distance_style.aggregate_distances(&[
      previous.get_starting_distance(distance_style),
      previous.full_path_distance(distance_style),
    ])
  }

  fn distance<T: SegmentEndpoint, D: DistanceStyle>(
    endpoint: &T,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    if !endpoint.is_within(x, y, z)? {
      return Ok(f64::INFINITY);
    }
    let starting_distance = endpoint.get_starting_distance(distance_style);
    let path_distance = endpoint.path_distance(distance_style, x, y, z)?;
    Ok(distance_style.aggregate_distances(&[starting_distance, path_distance]))
  }

  fn nearest_distance<T: SegmentEndpoint, D: DistanceStyle>(
    endpoint: &T,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<Option<DistancePair>> {
    if !endpoint.is_within_section(x, y, z)? {
      return Ok(None);
    }
    Ok(Some(DistancePair {
      path_center_distance: endpoint.path_center_distance(distance_style, x, y, z)?,
      distance_along_path: distance_style.aggregate_distances(&[
        endpoint.get_starting_distance(distance_style),
        endpoint.nearest_path_distance(distance_style, x, y, z)?,
      ]),
    }))
  }

  fn full_path_distance<D: DistanceStyle>(&self, distance_style: &D) -> f64 {
    distance_style.to_aggregation_form(0.0)
  }

  fn path_delta_distance<T: SegmentEndpoint, D: DistanceStyle>(
    endpoint: &T,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    if !endpoint.is_within(x, y, z)? {
      return Ok(f64::INFINITY);
    }
    let the_distance = distance_style.to_aggregation_form(distance_style.compute_distance_xyz(
      endpoint.base().point(),
      x,
      y,
      z,
    ));
    Ok(distance_style.aggregate_distances(&[the_distance, the_distance]))
  }

  fn path_distance<T: SegmentEndpoint, D: DistanceStyle>(
    endpoint: &T,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    if !endpoint.is_within(x, y, z)? {
      return Ok(f64::INFINITY);
    }
    Ok(
      distance_style.to_aggregation_form(distance_style.compute_distance_xyz(
        endpoint.base().point(),
        x,
        y,
        z,
      )),
    )
  }

  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    Ok(
      distance_style.to_aggregation_form(distance_style.compute_distance_xyz(
        self.point(),
        x,
        y,
        z,
      )),
    )
  }
}

// Share the same distance calculations across all four endpoint types.
macro_rules! endpoint_distances {
  () => {
    fn get_starting_distance<D: DistanceStyle>(&self, distance_style: &D) -> f64 {
      self.base().get_starting_distance(distance_style)
    }

    fn distance<D: DistanceStyle>(
      &self,
      distance_style: &D,
      x: f64,
      y: f64,
      z: f64,
    ) -> Result<f64> {
      PathComponentRef::<BaseSegmentEndpoint>::distance(self, distance_style, x, y, z)
    }

    fn nearest_distance<D: DistanceStyle>(
      &self,
      distance_style: &D,
      x: f64,
      y: f64,
      z: f64,
    ) -> Result<Option<DistancePair>> {
      PathComponentRef::<BaseSegmentEndpoint>::nearest_distance(self, distance_style, x, y, z)
    }

    fn full_path_distance<D: DistanceStyle>(&self, distance_style: &D) -> f64 {
      self.base().full_path_distance(distance_style)
    }

    fn path_delta_distance<D: DistanceStyle>(
      &self,
      distance_style: &D,
      x: f64,
      y: f64,
      z: f64,
    ) -> Result<f64> {
      PathComponentRef::<BaseSegmentEndpoint>::path_delta_distance(self, distance_style, x, y, z)
    }

    fn path_distance<D: DistanceStyle>(
      &self,
      distance_style: &D,
      x: f64,
      y: f64,
      z: f64,
    ) -> Result<f64> {
      PathComponentRef::<BaseSegmentEndpoint>::path_distance(self, distance_style, x, y, z)
    }

    fn outside_distance<D: DistanceStyle>(
      &self,
      distance_style: &D,
      x: f64,
      y: f64,
      z: f64,
    ) -> Result<f64> {
      self.base().outside_distance(distance_style, x, y, z)
    }
  };
}

impl PathComponent for PathComponentRef<'_, BaseSegmentEndpoint> {
  fn is_within_section(&self, _x: f64, _y: f64, _z: f64) -> Result<bool> {
    Ok(true)
  }

  fn is_within_section_vector(&self, _point: &Vector) -> Result<bool> {
    Ok(true)
  }

  endpoint_distances!();

  fn nearest_path_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    self.nearest_path_distance_for(self, distance_style, x, y, z)
  }

  fn path_center_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    self.path_center_distance_for(self, distance_style, x, y, z)
  }

  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    _p: &Plane,
    _plane_bounds: Option<&XYZBounds>,
    _notable_points: &[P],
    _bounds: &[&M],
  ) -> Result<bool> {
    Ok(false)
  }

  fn intersects_shape<S: GeoShape>(&self, _geo_shape: &S) -> Result<bool> {
    Ok(false)
  }
}

impl PathComponentRef<'_, BaseSegmentEndpoint> {
  /// A reachable endpoint adds no length to the path.
  fn nearest_path_distance_for<T: SegmentEndpoint, D: DistanceStyle>(
    &self,
    endpoint: &T,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    if !endpoint.is_within_section(x, y, z)? {
      return Ok(f64::INFINITY);
    }
    Ok(distance_style.to_aggregation_form(0.0))
  }

  /// Measure from the center only in the section belonging to this endpoint.
  fn path_center_distance_for<T: SegmentEndpoint, D: DistanceStyle>(
    &self,
    endpoint: &T,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    if !endpoint.is_within_section(x, y, z)? {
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

  /// Use the full endpoint's membership test for planetary extrema.
  fn add_bounds<T: SegmentEndpoint + GeoBaseBounds, B: Bounds>(
    &self,
    endpoint: &T,
    bounds: &mut B,
  ) -> Result<()> {
    geo_base_bounds::get_bounds(endpoint, bounds)?;
    bounds.add_point(self.point());
    Ok(())
  }
}

impl Bounded for PathComponentRef<'_, BaseSegmentEndpoint> {
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    self.add_bounds(self, bounds)
  }
}

impl PlanetObject for PathComponentRef<'_, BaseSegmentEndpoint> {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.planet.get_planet_model()
  }
}

impl SerializableObject for PathComponentRef<'_, BaseSegmentEndpoint> {
  fn write<W: Write + ?Sized>(&self, _output_stream: &mut W) -> Result<()> {
    Err(LuceneError::unsupported_operation(""))
  }
}

impl GeoBounds for PathComponentRef<'_, BaseSegmentEndpoint> {}
impl GeoBaseBounds for PathComponentRef<'_, BaseSegmentEndpoint> {}

impl PartialEq for PathComponentRef<'_, BaseSegmentEndpoint> {
  fn eq(&self, other: &Self) -> bool {
    self.point() == other.point() && self.planet == other.planet
  }
}

impl PathComponentRef<'_, BaseSegmentEndpoint> {
  /// The Java endpoint hash combines only the center and the planet.
  /// Rust hash tables use each field's native handling of signed zero.
  #[allow(dead_code)]
  fn hash_code(&self) -> i32 {
    self
      .point()
      .hash_code()
      .wrapping_add(self.planet.hash_code())
  }
}

impl Hash for PathComponentRef<'_, BaseSegmentEndpoint> {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.point().hash(state);
    self.planet.hash(state);
  }
}

impl fmt::Display for PathComponentRef<'_, BaseSegmentEndpoint> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "SegmentEndpoint ({})", self.point())
  }
}

/// A circular endpoint without a cutoff from an adjoining segment.
#[derive(Debug)]
struct CircleSegmentEndpoint {
  base: BaseSegmentEndpoint,
  /// Bounds the circular cap around the endpoint.
  circle_plane: SidedPlane,
}
impl CircleSegmentEndpoint {
  /// Fits a circle through the upper and lower segment corners.
  fn new(
    planet_model: Arc<PlanetModel>,
    previous: Option<Arc<PathSegment>>,
    points: &[GeoPoint],
    point_index: usize,
    upper_point: &GeoPoint,
    lower_point: &GeoPoint,
  ) -> Result<Self> {
    let base = BaseSegmentEndpoint::new(planet_model, previous, point_index);
    let point = &points[point_index];
    let circle_plane =
      SidedPlane::construct_sided_plane_from_two_points(point, upper_point, lower_point)?;
    debug_assert!(circle_plane.is_within_vector(point)?);
    Ok(Self { base, circle_plane })
  }

  /// A single vertex needs a plane through the two boundary points whose
  /// normal lies in the supplied plane.
  fn with_normal(
    planet_model: Arc<PlanetModel>,
    previous: Option<Arc<PathSegment>>,
    points: &[GeoPoint],
    point_index: usize,
    normal_plane: &Plane,
    upper_point: &GeoPoint,
    lower_point: &GeoPoint,
  ) -> Result<Self> {
    let base = BaseSegmentEndpoint::new(planet_model, previous, point_index);
    let point = &points[point_index];
    let circle_plane = SidedPlane::construct_normalized_perpendicular_sided_plane(
      point,
      normal_plane,
      upper_point,
      lower_point,
    )?
    .ok_or_else(|| LuceneError::illegal_state("Cannot construct path endpoint circle"))?;
    debug_assert!(circle_plane.is_within_vector(point)?);
    Ok(Self { base, circle_plane })
  }

  /// Accepts a circle plane already fitted at a junction.
  #[allow(dead_code)]
  fn with_plane(
    planet_model: Arc<PlanetModel>,
    previous: Option<Arc<PathSegment>>,
    point_index: usize,
    circle_plane: SidedPlane,
  ) -> Self {
    Self {
      base: BaseSegmentEndpoint::new(planet_model, previous, point_index),
      circle_plane,
    }
  }
}

impl Membership for PathComponentRef<'_, CircleSegmentEndpoint> {
  fn is_within_vector(&self, point: &Vector) -> Result<bool> {
    self.circle_plane.is_within_vector(point)
  }

  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    self.circle_plane.is_within(x, y, z)
  }
}

impl SegmentEndpoint for PathComponentRef<'_, CircleSegmentEndpoint> {
  fn base(&self) -> PathComponentRef<'_, BaseSegmentEndpoint> {
    self.with_component(&self.base)
  }
}

impl PathComponent for PathComponentRef<'_, CircleSegmentEndpoint> {
  fn is_within_section(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    self.base().is_within_section(x, y, z)
  }

  fn is_within_section_vector(&self, point: &Vector) -> Result<bool> {
    self.base().is_within_section_vector(point)
  }

  endpoint_distances!();

  fn nearest_path_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    self
      .base()
      .nearest_path_distance_for(self, distance_style, x, y, z)
  }

  fn path_center_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    self
      .base()
      .path_center_distance_for(self, distance_style, x, y, z)
  }

  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    _plane_bounds: Option<&XYZBounds>,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    // The circle has no notable points or cutoff planes of its own.
    self.circle_plane.intersects(
      self.get_planet_model(),
      p,
      notable_points,
      Plane::NO_POINTS,
      bounds,
      Plane::NO_BOUNDS,
    )
  }

  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    geo_shape.intersects(&self.circle_plane, Plane::NO_POINTS, Plane::NO_BOUNDS)
  }
}

impl PathComponentRef<'_, CircleSegmentEndpoint> {
  fn add_bounds<T: SegmentEndpoint + GeoBaseBounds, B: Bounds>(
    &self,
    endpoint: &T,
    bounds: &mut B,
  ) -> Result<()> {
    self.base().add_bounds(endpoint, bounds)?;
    bounds.add_plane(
      self.get_planet_model(),
      &self.circle_plane,
      Plane::NO_BOUNDS,
    )?;
    Ok(())
  }
}

impl Bounded for PathComponentRef<'_, CircleSegmentEndpoint> {
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    self.add_bounds(self, bounds)
  }
}

impl PlanetObject for PathComponentRef<'_, CircleSegmentEndpoint> {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.planet.get_planet_model()
  }
}

impl SerializableObject for PathComponentRef<'_, CircleSegmentEndpoint> {
  fn write<W: Write + ?Sized>(&self, _output_stream: &mut W) -> Result<()> {
    Err(LuceneError::unsupported_operation(""))
  }
}

impl GeoBounds for PathComponentRef<'_, CircleSegmentEndpoint> {}
impl GeoBaseBounds for PathComponentRef<'_, CircleSegmentEndpoint> {}

impl fmt::Display for PathComponentRef<'_, CircleSegmentEndpoint> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "CircleSegmentEndpoint: {}", self.base())
  }
}

/// End of a path. One cutoff plane clips the endpoint circle to the
/// side away from the adjoining segment.
#[derive(Debug)]
struct CutoffSingleCircleSegmentEndpoint {
  circle: CircleSegmentEndpoint,
  /// Upper and lower corners shared with the adjoining segment.
  notable_points: [Arc<GeoPoint>; 2],
  cutoff_plane: SidedPlane,
}

impl CutoffSingleCircleSegmentEndpoint {
  /// Both corners lie on the cutoff plane and on the circle through them.
  fn new(
    planet_model: Arc<PlanetModel>,
    previous: Option<Arc<PathSegment>>,
    points: &[GeoPoint],
    point_index: usize,
    cutoff_plane: &SidedPlane,
    top_edge_point: &Arc<GeoPoint>,
    bottom_edge_point: &Arc<GeoPoint>,
  ) -> Result<Self> {
    let circle = CircleSegmentEndpoint::new(
      planet_model,
      previous,
      points,
      point_index,
      top_edge_point,
      bottom_edge_point,
    )?;
    // Flip the cutoff plane to face away from the adjacent segment.
    let cutoff_plane = SidedPlane::reversed(cutoff_plane);
    let notable_points = [top_edge_point.clone(), bottom_edge_point.clone()];
    Ok(Self {
      circle,
      cutoff_plane,
      notable_points,
    })
  }
}

impl PathComponentRef<'_, CutoffSingleCircleSegmentEndpoint> {
  fn circle(&self) -> PathComponentRef<'_, CircleSegmentEndpoint> {
    self.with_component(&self.circle)
  }
}

impl Membership for PathComponentRef<'_, CutoffSingleCircleSegmentEndpoint> {
  fn is_within_vector(&self, point: &Vector) -> Result<bool> {
    Ok(self.cutoff_plane.is_within_vector(point)? && self.circle().is_within_vector(point)?)
  }

  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(self.cutoff_plane.is_within(x, y, z)? && self.circle().is_within(x, y, z)?)
  }
}

impl SegmentEndpoint for PathComponentRef<'_, CutoffSingleCircleSegmentEndpoint> {
  fn base(&self) -> PathComponentRef<'_, BaseSegmentEndpoint> {
    self.with_component(&self.circle.base)
  }
}

impl PathComponent for PathComponentRef<'_, CutoffSingleCircleSegmentEndpoint> {
  fn is_within_section_vector(&self, point: &Vector) -> Result<bool> {
    self.cutoff_plane.is_within_vector(point)
  }

  fn is_within_section(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    self.cutoff_plane.is_within(x, y, z)
  }

  endpoint_distances!();

  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    _plane_bounds: Option<&XYZBounds>,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    self.circle.circle_plane.intersects(
      self.get_planet_model(),
      p,
      notable_points,
      &self.notable_points,
      bounds,
      &[&self.cutoff_plane],
    )
  }

  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    geo_shape.intersects(
      &self.circle.circle_plane,
      &self.notable_points,
      &[&self.cutoff_plane],
    )
  }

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
    self
      .base()
      .nearest_path_distance_for(self, distance_style, x, y, z)
  }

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
    self
      .base()
      .path_center_distance_for(self, distance_style, x, y, z)
  }
}

impl Bounded for PathComponentRef<'_, CutoffSingleCircleSegmentEndpoint> {
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    self.circle().add_bounds(self, bounds)?;
    let planet_model = self.get_planet_model();
    let circle_plane = &self.circle.circle_plane;
    let cutoff_plane = &self.cutoff_plane;
    bounds.add_plane(planet_model, circle_plane, &[cutoff_plane])?;
    bounds.add_plane(planet_model, cutoff_plane, &[circle_plane])?;
    bounds.add_intersection(planet_model, circle_plane, cutoff_plane, Plane::NO_BOUNDS)?;
    bounds.add_intersection(planet_model, cutoff_plane, circle_plane, Plane::NO_BOUNDS)?;
    Ok(())
  }
}

impl PlanetObject for PathComponentRef<'_, CutoffSingleCircleSegmentEndpoint> {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.circle.base.planet.get_planet_model()
  }
}

impl SerializableObject for PathComponentRef<'_, CutoffSingleCircleSegmentEndpoint> {
  fn write<W: Write + ?Sized>(&self, _output_stream: &mut W) -> Result<()> {
    Err(LuceneError::unsupported_operation(""))
  }
}

impl GeoBounds for PathComponentRef<'_, CutoffSingleCircleSegmentEndpoint> {}
impl GeoBaseBounds for PathComponentRef<'_, CutoffSingleCircleSegmentEndpoint> {}

impl fmt::Display for PathComponentRef<'_, CutoffSingleCircleSegmentEndpoint> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "CutoffSingleCircleSegmentEndpoint: {}", self.circle())
  }
}

/// A joint between two segments. Each circle passes through both corners
/// of one segment and, if present, a corner beyond that segment's cutoff.
/// A point belongs to the joint if both cutoffs admit it and either circle
/// contains it. Intersections and bounds also use both clipped circles.
#[derive(Debug)]
struct CutoffDualCircleSegmentEndpoint {
  base: BaseSegmentEndpoint,
  /// Circle through the previous segment corners and any outlying current corner.
  circle_plane1: SidedPlane,
  /// Circle through the current segment corners and any outlying previous corner.
  circle_plane2: SidedPlane,
  // Share the two or three notable points with the adjoining segments.
  notable_points1: SmallVec<Arc<GeoPoint>, 3>,
  /// Points on the second circle shared with the adjacent segments.
  notable_points2: SmallVec<Arc<GeoPoint>, 3>,
  boundary_plane1: SidedPlane,
  boundary_plane2: SidedPlane,
}
impl CutoffDualCircleSegmentEndpoint {
  #[allow(clippy::too_many_arguments)]
  fn new(
    planet_model: Arc<PlanetModel>,
    previous: Option<Arc<PathSegment>>,
    points: &[GeoPoint],
    point_index: usize,
    prev_cutoff_plane: &SidedPlane,
    next_cutoff_plane: &SidedPlane,
    prev_urhc: &Arc<GeoPoint>,
    prev_lrhc: &Arc<GeoPoint>,
    current_ulhc: &Arc<GeoPoint>,
    current_llhc: &Arc<GeoPoint>,
  ) -> Result<Self> {
    let base = BaseSegmentEndpoint::new(planet_model, previous, point_index);
    let point = &points[point_index];
    // The first plane contains both previous endpoints and the current endpoint
    // beyond the end of the previous segment, if there is one.
    let (circle_plane1, notable_points1) = if !prev_cutoff_plane.is_within_vector(current_ulhc)? {
      (
        SidedPlane::construct_normalized_three_point_sided_plane(
          point,
          prev_urhc,
          prev_lrhc,
          current_ulhc,
        ),
        [prev_urhc.clone(), prev_lrhc.clone(), current_ulhc.clone()]
          .into_iter()
          .collect::<SmallVec<_, 3>>(),
      )
    } else if !prev_cutoff_plane.is_within_vector(current_llhc)? {
      (
        SidedPlane::construct_normalized_three_point_sided_plane(
          point,
          prev_urhc,
          prev_lrhc,
          current_llhc,
        ),
        [prev_urhc.clone(), prev_lrhc.clone(), current_llhc.clone()]
          .into_iter()
          .collect::<SmallVec<_, 3>>(),
      )
    } else {
      (
        Some(SidedPlane::construct_sided_plane_from_two_points(
          point, prev_urhc, prev_lrhc,
        )?),
        [prev_urhc.clone(), prev_lrhc.clone()]
          .into_iter()
          .collect::<SmallVec<_, 3>>(),
      )
    };
    // The second plane uses the current endpoints and the preceding outlying endpoint.
    let (circle_plane2, notable_points2) = if !next_cutoff_plane.is_within_vector(prev_urhc)? {
      (
        SidedPlane::construct_normalized_three_point_sided_plane(
          point,
          current_ulhc,
          current_llhc,
          prev_urhc,
        ),
        [
          current_ulhc.clone(),
          current_llhc.clone(),
          prev_urhc.clone(),
        ]
        .into_iter()
        .collect::<SmallVec<_, 3>>(),
      )
    } else if !next_cutoff_plane.is_within_vector(prev_lrhc)? {
      (
        SidedPlane::construct_normalized_three_point_sided_plane(
          point,
          current_ulhc,
          current_llhc,
          prev_lrhc,
        ),
        [
          current_ulhc.clone(),
          current_llhc.clone(),
          prev_lrhc.clone(),
        ]
        .into_iter()
        .collect::<SmallVec<_, 3>>(),
      )
    } else {
      (
        Some(SidedPlane::construct_sided_plane_from_two_points(
          point,
          current_ulhc,
          current_llhc,
        )?),
        [current_ulhc.clone(), current_llhc.clone()]
          .into_iter()
          .collect::<SmallVec<_, 3>>(),
      )
    };
    let boundary_plane1 = SidedPlane::reversed(prev_cutoff_plane);
    let boundary_plane2 = SidedPlane::reversed(next_cutoff_plane);
    let circle_plane1 = circle_plane1
      .ok_or_else(|| LuceneError::illegal_state("Cannot construct first path endpoint circle"))?;
    let circle_plane2 = circle_plane2
      .ok_or_else(|| LuceneError::illegal_state("Cannot construct second path endpoint circle"))?;
    Ok(Self {
      base,
      circle_plane1,
      circle_plane2,
      notable_points1,
      notable_points2,
      boundary_plane1,
      boundary_plane2,
    })
  }
}

impl Membership for PathComponentRef<'_, CutoffDualCircleSegmentEndpoint> {
  fn is_within_vector(&self, point: &Vector) -> Result<bool> {
    for m in [&self.boundary_plane1, &self.boundary_plane2] {
      if !m.is_within_vector(point)? {
        return Ok(false);
      }
    }
    Ok(self.circle_plane1.is_within_vector(point)? || self.circle_plane2.is_within_vector(point)?)
  }

  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    for m in [&self.boundary_plane1, &self.boundary_plane2] {
      if !m.is_within(x, y, z)? {
        return Ok(false);
      }
    }
    Ok(self.circle_plane1.is_within(x, y, z)? || self.circle_plane2.is_within(x, y, z)?)
  }
}

impl SegmentEndpoint for PathComponentRef<'_, CutoffDualCircleSegmentEndpoint> {
  fn base(&self) -> PathComponentRef<'_, BaseSegmentEndpoint> {
    self.with_component(&self.base)
  }
}

impl PathComponent for PathComponentRef<'_, CutoffDualCircleSegmentEndpoint> {
  fn is_within_section_vector(&self, point: &Vector) -> Result<bool> {
    for m in [&self.boundary_plane1, &self.boundary_plane2] {
      if !m.is_within_vector(point)? {
        return Ok(false);
      }
    }
    Ok(true)
  }

  fn is_within_section(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    for m in [&self.boundary_plane1, &self.boundary_plane2] {
      if !m.is_within(x, y, z)? {
        return Ok(false);
      }
    }
    Ok(true)
  }

  endpoint_distances!();

  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    _plane_bounds: Option<&XYZBounds>,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    let cutoff_planes = &[&self.boundary_plane1, &self.boundary_plane2];
    Ok(
      self.circle_plane1.intersects(
        self.get_planet_model(),
        p,
        notable_points,
        &self.notable_points1,
        bounds,
        cutoff_planes,
      )? || self.circle_plane2.intersects(
        self.get_planet_model(),
        p,
        notable_points,
        &self.notable_points2,
        bounds,
        cutoff_planes,
      )?,
    )
  }

  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    let cutoff_planes = &[&self.boundary_plane1, &self.boundary_plane2];
    Ok(
      geo_shape.intersects(&self.circle_plane1, &self.notable_points1, cutoff_planes)?
        || geo_shape.intersects(&self.circle_plane2, &self.notable_points2, cutoff_planes)?,
    )
  }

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
    self
      .base()
      .nearest_path_distance_for(self, distance_style, x, y, z)
  }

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
    self
      .base()
      .path_center_distance_for(self, distance_style, x, y, z)
  }
}

impl Bounded for PathComponentRef<'_, CutoffDualCircleSegmentEndpoint> {
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    self.base().add_bounds(self, bounds)?;
    let planet_model = self.get_planet_model();
    let circle_plane1 = &self.circle_plane1;
    let circle_plane2 = &self.circle_plane2;
    let boundary_plane1 = &self.boundary_plane1;
    let boundary_plane2 = &self.boundary_plane2;
    bounds.add_plane(
      planet_model,
      circle_plane1,
      &[boundary_plane1, boundary_plane2],
    )?;
    bounds.add_plane(
      planet_model,
      circle_plane2,
      &[boundary_plane1, boundary_plane2],
    )?;
    bounds.add_plane(
      planet_model,
      boundary_plane1,
      &[circle_plane1, boundary_plane2],
    )?;
    bounds.add_plane(
      planet_model,
      boundary_plane1,
      &[circle_plane2, boundary_plane2],
    )?;
    bounds.add_plane(
      planet_model,
      boundary_plane2,
      &[circle_plane1, boundary_plane1],
    )?;
    bounds.add_plane(
      planet_model,
      boundary_plane2,
      &[circle_plane2, boundary_plane1],
    )?;
    bounds.add_intersection(
      planet_model,
      circle_plane1,
      boundary_plane1,
      &[boundary_plane2],
    )?;
    bounds.add_intersection(
      planet_model,
      circle_plane1,
      boundary_plane2,
      &[boundary_plane1],
    )?;
    bounds.add_intersection(
      planet_model,
      circle_plane2,
      boundary_plane1,
      &[boundary_plane2],
    )?;
    bounds.add_intersection(
      planet_model,
      circle_plane2,
      boundary_plane2,
      &[boundary_plane1],
    )?;
    Ok(())
  }
}

impl PlanetObject for PathComponentRef<'_, CutoffDualCircleSegmentEndpoint> {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.planet.get_planet_model()
  }
}

impl SerializableObject for PathComponentRef<'_, CutoffDualCircleSegmentEndpoint> {
  fn write<W: Write + ?Sized>(&self, _output_stream: &mut W) -> Result<()> {
    Err(LuceneError::unsupported_operation(""))
  }
}

impl GeoBounds for PathComponentRef<'_, CutoffDualCircleSegmentEndpoint> {}
impl GeoBaseBounds for PathComponentRef<'_, CutoffDualCircleSegmentEndpoint> {}

impl fmt::Display for PathComponentRef<'_, CutoffDualCircleSegmentEndpoint> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "CutoffDualCircleSegmentEndpoint: {}", self.base())
  }
}

/// Precomputed geometry for one segment of the path.
#[derive(Debug)]
struct PathSegment {
  base: BasePlanetObject,
  /// Previous segment, used to accumulate distance from the path's start.
  previous: Option<Arc<PathSegment>>,
  /// Adjacent entries in the original point list delimit this segment.
  start_index: usize,
  /// Distance to the segment's start for each cached distance style.
  start_distance_cache: RwLock<HashMap<Identity, f64>>,
  /// Normalized plane through both endpoints and the planet's center.
  normalized_connecting_plane: Plane,
  /// Upper boundary parallel to the plane through the center line.
  upper_connecting_plane: SidedPlane,
  /// Lower boundary parallel to the plane through the center line.
  lower_connecting_plane: SidedPlane,
  /// Plane through the planet's center and the start point, facing the end point.
  start_cutoff_plane: SidedPlane,
  /// Plane through the planet's center and the end point, facing the start point.
  end_cutoff_plane: SidedPlane,
  /// Upper right corner where the upper boundary meets the end cutoff.
  urhc: Arc<GeoPoint>,
  /// Lower right corner at the end cutoff.
  lrhc: Arc<GeoPoint>,
  /// Upper left corner at the start cutoff.
  ulhc: Arc<GeoPoint>,
  /// Lower left corner at the start cutoff.
  llhc: Arc<GeoPoint>,
}

impl PathSegment {
  /// Offsets the connecting plane on both sides and locates each of the
  /// four corners on the planet, starting with the upper left corner.
  fn new(
    planet_model: Arc<PlanetModel>,
    previous: Option<Arc<PathSegment>>,
    points: &[GeoPoint],
    start_index: usize,
    normalized_connecting_plane: Plane,
    plane_bounding_offset: f64,
  ) -> Result<Self> {
    let base = BasePlanetObject::new(planet_model);
    let planet_model = base.get_planet_model();
    let start = &points[start_index];
    let end = &points[start_index + 1];
    // Either start or end should be on the correct side.
    let upper_connecting_plane =
      SidedPlane::from_vector(start, &normalized_connecting_plane, -plane_bounding_offset)?;
    let lower_connecting_plane =
      SidedPlane::from_vector(start, &normalized_connecting_plane, plane_bounding_offset)?;
    debug_assert!(upper_connecting_plane.is_within_vector(start)?);
    debug_assert!(upper_connecting_plane.is_within_vector(end)?);
    debug_assert!(lower_connecting_plane.is_within_vector(start)?);
    debug_assert!(lower_connecting_plane.is_within_vector(end)?);
    // Cutoff planes use opposite endpoints as correct side examples.
    let start_cutoff_plane = SidedPlane::new(end, &normalized_connecting_plane, start)?;
    debug_assert!(start_cutoff_plane.is_within_vector(end)?);
    debug_assert!(start_cutoff_plane.is_within_vector(start)?);
    let end_cutoff_plane = SidedPlane::new(start, &normalized_connecting_plane, end)?;
    debug_assert!(end_cutoff_plane.is_within_vector(start)?);
    debug_assert!(end_cutoff_plane.is_within_vector(end)?);

    let upper_side = &[&upper_connecting_plane];
    let lower_side = &[&lower_connecting_plane];
    let start_side = &[&start_cutoff_plane];
    let end_side = &[&end_cutoff_plane];

    let mut corners = upper_connecting_plane.find_intersections_with_bounds(
      planet_model,
      &start_cutoff_plane,
      lower_side,
      end_side,
    )?;
    if corners.is_empty() {
      return Err(LuceneError::illegal_argument(
        "Some segment boundary points are off the ellipsoid; path too wide",
      ));
    }
    if corners.len() > 1 {
      return Err(LuceneError::illegal_argument(
        "Ambiguous boundary points; path too short",
      ));
    }
    let ulhc = Arc::new(corners.remove(0));

    let mut corners = upper_connecting_plane.find_intersections_with_bounds(
      planet_model,
      &end_cutoff_plane,
      lower_side,
      start_side,
    )?;
    if corners.is_empty() {
      return Err(LuceneError::illegal_argument(
        "Some segment boundary points are off the ellipsoid; path too wide",
      ));
    }
    if corners.len() > 1 {
      return Err(LuceneError::illegal_argument(
        "Ambiguous boundary points; path too short",
      ));
    }
    let urhc = Arc::new(corners.remove(0));

    let mut corners = lower_connecting_plane.find_intersections_with_bounds(
      planet_model,
      &start_cutoff_plane,
      upper_side,
      end_side,
    )?;
    if corners.is_empty() {
      return Err(LuceneError::illegal_argument(
        "Some segment boundary points are off the ellipsoid; path too wide",
      ));
    }
    if corners.len() > 1 {
      return Err(LuceneError::illegal_argument(
        "Ambiguous boundary points; path too short",
      ));
    }
    let llhc = Arc::new(corners.remove(0));

    let mut corners = lower_connecting_plane.find_intersections_with_bounds(
      planet_model,
      &end_cutoff_plane,
      upper_side,
      start_side,
    )?;
    if corners.is_empty() {
      return Err(LuceneError::illegal_argument(
        "Some segment boundary points are off the ellipsoid; path too wide",
      ));
    }
    if corners.len() > 1 {
      return Err(LuceneError::illegal_argument(
        "Ambiguous boundary points; path too short",
      ));
    }
    let lrhc = Arc::new(corners.remove(0));
    Ok(Self {
      base,
      previous,
      start_index,
      start_distance_cache: Default::default(),
      normalized_connecting_plane,
      upper_connecting_plane,
      lower_connecting_plane,
      start_cutoff_plane,
      end_cutoff_plane,
      urhc,
      lrhc,
      ulhc,
      llhc,
    })
  }
}

impl PathComponentRef<'_, PathSegment> {
  /// Borrows the starting vertex from the original path.
  fn start(&self) -> &GeoPoint {
    &self.points[self.start_index]
  }

  /// Borrows the next vertex in path order as the end of this segment.
  fn end(&self) -> &GeoPoint {
    &self.points[self.start_index + 1]
  }
}

impl Drop for PathSegment {
  fn drop(&mut self) {
    // A failed build may leave only the chain of previous segments.
    // Release its uniquely owned tail without recursing through a long path.
    let mut previous = self.previous.take();
    while let Some(mut segment) = previous.and_then(Arc::into_inner) {
      previous = segment.previous.take();
    }
  }
}

impl Membership for PathComponentRef<'_, PathSegment> {
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(
      self.start_cutoff_plane.is_within(x, y, z)?
        && self.end_cutoff_plane.is_within(x, y, z)?
        && self.upper_connecting_plane.is_within(x, y, z)?
        && self.lower_connecting_plane.is_within(x, y, z)?,
    )
  }
}

impl PathComponent for PathComponentRef<'_, PathSegment> {
  fn full_path_distance<D: DistanceStyle>(&self, distance_style: &D) -> f64 {
    let end = self.end();
    distance_style.to_aggregation_form(distance_style.compute_distance_xyz(
      self.start(),
      end.x,
      end.y,
      end.z,
    ))
  }

  fn is_within_section_vector(&self, point: &Vector) -> Result<bool> {
    Ok(
      self.start_cutoff_plane.is_within_vector(point)?
        && self.end_cutoff_plane.is_within_vector(point)?,
    )
  }

  fn is_within_section(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(self.start_cutoff_plane.is_within(x, y, z)? && self.end_cutoff_plane.is_within(x, y, z)?)
  }

  fn get_starting_distance<D: DistanceStyle>(&self, distance_style: &D) -> f64 {
    let key = distance_style.identity();
    if let Some(&dist) = self.start_distance_cache.read().get(key) {
      return dist;
    }
    let dist = self.compute_starting_distance(distance_style);
    self.start_distance_cache.write().insert(key.clone(), dist);
    dist
  }

  fn distance<D: DistanceStyle>(&self, distance_style: &D, x: f64, y: f64, z: f64) -> Result<f64> {
    if !self.is_within(x, y, z)? {
      return Ok(f64::INFINITY);
    }
    let starting_distance = self.get_starting_distance(distance_style);
    let path_distance = self.path_distance(distance_style, x, y, z)?;
    Ok(distance_style.from_aggregation_form(
      distance_style.aggregate_distances(&[starting_distance, path_distance]),
    ))
  }

  fn nearest_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<Option<DistancePair>> {
    if !self.is_within_section(x, y, z)? {
      return Ok(None);
    }
    Ok(Some(DistancePair {
      path_center_distance: self.path_center_distance(distance_style, x, y, z)?,
      distance_along_path: distance_style.aggregate_distances(&[
        self.get_starting_distance(distance_style),
        self.nearest_path_distance(distance_style, x, y, z)?,
      ]),
    }))
  }

  /// Measures to the path center only between the two cutoff planes.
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
    // Compute the perpendicular plane without allocating a vector. At a pole
    // of the connecting plane, the point cannot distinguish one perpendicular.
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
      0.,
    );

    let intersection_points = self
      .normalized_connecting_plane
      .find_intersections(
        self.get_planet_model(),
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

  /// Measures along the path to the point in the perpendicular plane.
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
    // Compute the perpendicular plane without allocating a vector. At a pole
    // of the connecting plane, the point cannot distinguish one perpendicular.
    let perp_x = self.normalized_connecting_plane.y * z - self.normalized_connecting_plane.z * y;
    let perp_y = self.normalized_connecting_plane.z * x - self.normalized_connecting_plane.x * z;
    let perp_z = self.normalized_connecting_plane.x * y - self.normalized_connecting_plane.y * x;
    let magnitude = (perp_x * perp_x + perp_y * perp_y + perp_z * perp_z).sqrt();
    if magnitude.abs() < Vector::MINIMUM_RESOLUTION {
      return Ok(distance_style.to_aggregation_form(0.));
    }
    let norm_factor = 1.0 / magnitude;
    let normalized_perp_plane = Plane::new(
      perp_x * norm_factor,
      perp_y * norm_factor,
      perp_z * norm_factor,
      0.,
    );

    let intersection_points = self
      .normalized_connecting_plane
      .find_intersections(
        self.get_planet_model(),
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

  /// Cost of an excursion to and from the path.
  fn path_delta_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    if !self.is_within(x, y, z)? {
      return Ok(f64::INFINITY);
    }
    // Compute the perpendicular plane without allocating a vector. At a pole
    // of the connecting plane, the point cannot distinguish one perpendicular.
    let perp_x = self.normalized_connecting_plane.y * z - self.normalized_connecting_plane.z * y;
    let perp_y = self.normalized_connecting_plane.z * x - self.normalized_connecting_plane.x * z;
    let perp_z = self.normalized_connecting_plane.x * y - self.normalized_connecting_plane.y * x;
    let magnitude = (perp_x * perp_x + perp_y * perp_y + perp_z * perp_z).sqrt();
    if magnitude.abs() < Vector::MINIMUM_RESOLUTION {
      let the_distance = distance_style.compute_distance_xyz(self.start(), x, y, z);
      return Ok(distance_style.aggregate_distances(&[the_distance, the_distance]));
    }
    let norm_factor = 1.0 / magnitude;
    let normalized_perp_plane = Plane::new(
      perp_x * norm_factor,
      perp_y * norm_factor,
      perp_z * norm_factor,
      0.,
    );

    let intersection_points = self
      .normalized_connecting_plane
      .find_intersections(
        self.get_planet_model(),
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
    let the_distance =
      distance_style.to_aggregation_form(distance_style.compute_distance_xyz(the_point, x, y, z));
    Ok(distance_style.aggregate_distances(&[the_distance, the_distance]))
  }

  /// Adds the distance along the path and the distance from the projection
  /// to the supplied point.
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
    // Compute the perpendicular plane without allocating a vector. At a pole
    // of the connecting plane, the point cannot distinguish one perpendicular.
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
      0.,
    );
    // Compute the intersection just once for both terms of the distance.
    let intersection_points = self
      .normalized_connecting_plane
      .find_intersections(
        self.get_planet_model(),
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

  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    // Find the minimum exterior distance to a bounded plane or corner.
    // The enclosing shape has already handled interior points.
    let upper_distance = distance_style.compute_plane_distance_xyz(
      self.get_planet_model(),
      &self.upper_connecting_plane,
      x,
      y,
      z,
      &[
        &self.lower_connecting_plane,
        &self.start_cutoff_plane,
        &self.end_cutoff_plane,
      ],
    )?;
    let lower_distance = distance_style.compute_plane_distance_xyz(
      self.get_planet_model(),
      &self.lower_connecting_plane,
      x,
      y,
      z,
      &[
        &self.upper_connecting_plane,
        &self.start_cutoff_plane,
        &self.end_cutoff_plane,
      ],
    )?;
    let start_distance = distance_style.compute_plane_distance_xyz(
      self.get_planet_model(),
      &self.start_cutoff_plane,
      x,
      y,
      z,
      &[
        &self.end_cutoff_plane,
        &self.lower_connecting_plane,
        &self.upper_connecting_plane,
      ],
    )?;
    let end_distance = distance_style.compute_plane_distance_xyz(
      self.get_planet_model(),
      &self.end_cutoff_plane,
      x,
      y,
      z,
      &[
        &self.start_cutoff_plane,
        &self.lower_connecting_plane,
        &self.upper_connecting_plane,
      ],
    )?;
    let ulhc_distance = distance_style.compute_distance_xyz(&self.ulhc, x, y, z);
    let urhc_distance = distance_style.compute_distance_xyz(&self.urhc, x, y, z);
    let llhc_distance = distance_style.compute_distance_xyz(&self.llhc, x, y, z);
    let lrhc_distance = distance_style.compute_distance_xyz(&self.lrhc, x, y, z);
    Ok(distance_style.to_aggregation_form(CoreHelper::min_f64(
      CoreHelper::min_f64(
        CoreHelper::min_f64(upper_distance, lower_distance),
        CoreHelper::min_f64(start_distance, end_distance),
      ),
      CoreHelper::min_f64(
        CoreHelper::min_f64(ulhc_distance, urhc_distance),
        CoreHelper::min_f64(llhc_distance, lrhc_distance),
      ),
    )))
  }

  /// Only the upper and lower edges are exterior boundaries. The two
  /// corner pairs serve as notable points without copying their coordinates.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    _plane_bounds: Option<&XYZBounds>,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    Ok(
      self.upper_connecting_plane.intersects(
        self.get_planet_model(),
        p,
        notable_points,
        &[self.ulhc.as_ref(), self.urhc.as_ref()],
        bounds,
        &[
          &self.lower_connecting_plane,
          &self.start_cutoff_plane,
          &self.end_cutoff_plane,
        ],
      )? || self.lower_connecting_plane.intersects(
        self.get_planet_model(),
        p,
        notable_points,
        &[self.llhc.as_ref(), self.lrhc.as_ref()],
        bounds,
        &[
          &self.upper_connecting_plane,
          &self.start_cutoff_plane,
          &self.end_cutoff_plane,
        ],
      )?,
    )
  }

  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    Ok(
      geo_shape.intersects(
        &self.upper_connecting_plane,
        &[self.ulhc.as_ref(), self.urhc.as_ref()],
        &[
          &self.lower_connecting_plane,
          &self.start_cutoff_plane,
          &self.end_cutoff_plane,
        ],
      )? || geo_shape.intersects(
        &self.lower_connecting_plane,
        &[self.llhc.as_ref(), self.lrhc.as_ref()],
        &[
          &self.upper_connecting_plane,
          &self.start_cutoff_plane,
          &self.end_cutoff_plane,
        ],
      )?,
    )
  }
}

impl PathComponentRef<'_, PathSegment> {
  /// Follow uncached predecessors in reverse, then accumulate lengths in
  /// path order. Keeping the pending segments here avoids a call frame per
  /// segment when the first query reaches the far end of a long path.
  fn compute_starting_distance<D: DistanceStyle>(&self, distance_style: &D) -> f64 {
    let Some(mut previous) = self.previous.as_deref() else {
      return 0.0;
    };
    let key = distance_style.identity();
    let mut pending = SmallVec::<&PathSegment, 8>::new();
    let mut distance = loop {
      if let Some(&cached) = previous.start_distance_cache.read().get(key) {
        break cached;
      }
      let Some(parent) = previous.previous.as_deref() else {
        previous
          .start_distance_cache
          .write()
          .insert(key.clone(), 0.0);
        break 0.0;
      };
      pending.push(previous);
      previous = parent;
    };

    // Each predecessor's starting distance is cached before its full
    // length is measured. The caller caches the result for this segment.
    loop {
      distance = distance_style.aggregate_distances(&[
        distance,
        self
          .with_component(previous)
          .full_path_distance(distance_style),
      ]);
      let Some(next) = pending.pop() else {
        return distance;
      };
      next
        .start_distance_cache
        .write()
        .insert(key.clone(), distance);
      previous = next;
    }
  }
}

impl Bounded for PathComponentRef<'_, PathSegment> {
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    geo_base_bounds::get_bounds(self, bounds)?;
    // Include all bounding planes and corner points.
    let m = self.get_planet_model();
    let upper = &self.upper_connecting_plane;
    let lower = &self.lower_connecting_plane;
    let start = &self.start_cutoff_plane;
    let end = &self.end_cutoff_plane;
    bounds
      .add_point(self.start())
      .add_point(self.end())
      .add_point(&self.ulhc)
      .add_point(&self.urhc)
      .add_point(&self.lrhc)
      .add_point(&self.llhc)
      .add_plane(m, upper, &[lower, start, end])?
      .add_plane(m, lower, &[upper, start, end])?
      .add_plane(m, start, &[end, upper, lower])?
      .add_plane(m, end, &[start, upper, lower])?
      .add_intersection(m, upper, start, &[lower, end])?
      .add_intersection(m, start, lower, &[end, upper])?
      .add_intersection(m, lower, end, &[upper, start])?
      .add_intersection(m, end, upper, &[start, lower])?;
    Ok(())
  }
}

impl PlanetObject for PathComponentRef<'_, PathSegment> {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl SerializableObject for PathComponentRef<'_, PathSegment> {
  fn write<W: Write + ?Sized>(&self, _output_stream: &mut W) -> Result<()> {
    Err(LuceneError::unsupported_operation(""))
  }
}

impl GeoBounds for PathComponentRef<'_, PathSegment> {}
impl GeoBaseBounds for PathComponentRef<'_, PathSegment> {}

impl fmt::Display for PathComponentRef<'_, PathSegment> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "PathSegment ({}, {}, {}, {})",
      self.ulhc, self.urhc, self.lrhc, self.llhc
    )
  }
}

/// Builds a balanced binary tree from components in traversal order.
/// Each stack entry carries its subtree depth in the parallel depth stack.
struct TreeBuilder<'a> {
  /// Merging nodes computes their bounds from the original vertices.
  points: &'a [GeoPoint],
  component_stack: Vec<PathComponentEnum>,
  depth_stack: Vec<usize>,
}

impl<'a> TreeBuilder<'a> {
  fn new(max: usize, points: &'a [GeoPoint]) -> Self {
    Self {
      points,
      component_stack: Vec::with_capacity(max),
      depth_stack: Vec::with_capacity(max),
    }
  }

  /// A new leaf has depth zero. Merge top pairs while their depths match.
  fn add_component(&mut self, component: PathComponentEnum) -> Result<()> {
    self.component_stack.push(component);
    self.depth_stack.push(0);
    while self.depth_stack.len() >= 2 {
      if self.depth_stack[self.depth_stack.len() - 1]
        == self.depth_stack[self.depth_stack.len() - 2]
      {
        self.merge_top()?;
      } else {
        break;
      }
    }
    Ok(())
  }

  /// Fold any remaining subtrees, even when their depths differ.
  fn get_root(mut self) -> Result<Option<PathComponentEnum>> {
    if self.component_stack.is_empty() {
      return Ok(None);
    }
    while self.component_stack.len() > 1 {
      self.merge_top()?;
    }
    Ok(self.component_stack.pop())
  }

  /// Pop the right child first and preserve left-to-right traversal order.
  fn merge_top(&mut self) -> Result<()> {
    let missing = || LuceneError::illegal_state("A path node requires two components");
    self.depth_stack.pop();
    let second_component = self.component_stack.pop().ok_or_else(missing)?;
    let new_depth = self.depth_stack.pop().ok_or_else(missing)? + 1;
    let first_component = self.component_stack.pop().ok_or_else(missing)?;
    self.depth_stack.push(new_depth);
    self
      .component_stack
      .push(PathComponentEnum::Node(Arc::new(PathNode::new(
        first_component,
        second_component,
        self.points,
      )?)));
    Ok(())
  }
}
