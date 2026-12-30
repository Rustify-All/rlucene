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
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::number::format_java_float;
use crate::spatial3d::geom::base_planet_object::BasePlanetObject;
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::bounds::Bounds;
use crate::spatial3d::geom::distance_style::DistanceStyle;
use crate::spatial3d::geom::geo_area::GeoArea;
use crate::spatial3d::geom::geo_area_shape::GeoAreaShape;
use crate::spatial3d::geom::geo_base_area_shape::{self, GeoBaseAreaShape};
use crate::spatial3d::geom::geo_base_bounds::{self, GeoBaseBounds};
use crate::spatial3d::geom::geo_base_membership_shape::{self, GeoBaseMembershipShape};
use crate::spatial3d::geom::geo_base_polygon::GeoBasePolygon;
use crate::spatial3d::geom::geo_base_shape::GeoBaseShape;
use crate::spatial3d::geom::geo_bounds::GeoBounds;
use crate::spatial3d::geom::geo_membership_shape::GeoMembershipShape;
use crate::spatial3d::geom::geo_outside_distance::GeoOutsideDistance;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_polygon::GeoPolygon;
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::planet_object::PlanetObject;
use crate::spatial3d::geom::serializable_object::{
  SerializableObject, read_boolean, read_int, read_point_array, write_boolean, write_int,
  write_point_array,
};
use crate::spatial3d::geom::sided_plane::SidedPlane;
use crate::spatial3d::geom::vector::Vector;
use crate::spatial3d::geom::xyz_bounds::XYZBounds;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::fmt::{self, Display, Formatter, Write as _};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::sync::Arc;

/// A complex polygon designed for very large numbers of edges.
///
/// Other polygon representations can take O(N²) time to set up and O(N) time
/// to evaluate. Here, linking the N edges takes O(N) time. For each axis,
/// we sort the edges and build an interval tree in linear time from the
/// sorted edges. In the best case, evaluation takes O(log N) time.
///
/// Intersection and membership tests need temporary storage, for example to
/// compare two-leg routes and track edges already counted on either leg.
#[derive(Clone, Debug)]
pub struct GeoComplexPolygon {
  base: BasePlanetObject,
  index: Arc<PolygonIndex>,
  /// Whether the test point is in the polygon.
  test_point1_in_set: bool,
  test_point1: GeoPoint,
  /// Fixed coordinate planes through the test point and the parallel planes
  /// above and below each one. Planes too close to a pole are omitted.
  test_point1_fixed_y_plane: Plane,
  test_point1_fixed_y_above_plane: Option<Plane>,
  test_point1_fixed_y_below_plane: Option<Plane>,
  test_point1_fixed_x_plane: Plane,
  test_point1_fixed_x_above_plane: Option<Plane>,
  test_point1_fixed_x_below_plane: Option<Plane>,
  test_point1_fixed_z_plane: Plane,
  test_point1_fixed_z_above_plane: Option<Plane>,
  test_point1_fixed_z_below_plane: Option<Plane>,
}

/// The three interval trees and ring links refer to the same immutable edge array.
/// Clones of the polygon share the complete index.
#[derive(Debug)]
struct PolygonIndex {
  /// Original rings in serialization order. Edges refer to their vertices by index.
  points_list: Vec<Vec<GeoPoint>>,
  x_tree: Tree,
  y_tree: Tree,
  z_tree: Tree,
  /// The last vertex of each ring serves as its edge point.
  edge_points: Vec<GeoPoint>,
  /// First edge of each ring, in the same order as the edge points.
  shape_start_edges: Vec<usize>,
  all_edges: Vec<Edge>,
}

impl GeoComplexPolygon {
  const NEAR_EDGE_CUTOFF: f64 = -Vector::MINIMUM_RESOLUTION * 10000.0;

  /// Constructs a complex polygon on `planet_model` from a list of rings and
  /// a single test point known to be inside or outside the polygon.
  ///
  /// Each ring in `points_list` has an implicit return edge from its last
  /// vertex to its first, so N points describe N edges. Adjacent numerically
  /// identical points must already have been filtered out. Edges are assumed
  /// not to intersect. The rings may include both outer boundaries and holes.
  ///
  /// Set `test_point_in_set` to true if `test_point` is within the polygon.
  ///
  /// # Errors
  ///
  /// Rejects an empty ring, a test point on an edge, or geometry that
  /// does not define the required edge planes and bounds.
  pub fn new(
    planet_model: Arc<PlanetModel>,
    mut points_list: Vec<Vec<GeoPoint>>,
    test_point: GeoPoint,
    test_point_in_set: bool,
  ) -> Result<Self> {
    Self::from_points_list(
      planet_model,
      &mut points_list,
      test_point,
      test_point_in_set,
    )
  }

  /// Takes the rings only on success. If the test point is unsuitable,
  /// the factory can try another point against the same rings.
  pub(super) fn from_points_list(
    planet_model: Arc<PlanetModel>,
    points_list: &mut Vec<Vec<GeoPoint>>,
    test_point: GeoPoint,
    test_point_in_set: bool,
  ) -> Result<Self> {
    let base = BasePlanetObject::new(planet_model);
    let planet_model = base.get_planet_model();
    debug_assert!(
      planet_model.point_on_surface_xyz(test_point.x, test_point.y, test_point.z),
      "Test point is not on the ellipsoid surface"
    );
    // Construct and index the edges of all rings.
    let mut edge_points = Vec::with_capacity(points_list.len());
    let mut shape_start_edges = Vec::with_capacity(points_list.len());
    let mut all_edges: Vec<Edge> = Vec::with_capacity(points_list.iter().map(Vec::len).sum());
    for (ring, shape_points) in points_list.iter().enumerate() {
      let last_geo_point = shape_points.last().ok_or_else(|| {
        LuceneError::array_index_out_of_bounds("Index -1 out of bounds for length 0")
      })?;
      // Start with the return edge from the last vertex to the first.
      edge_points.push(last_geo_point.clone());
      let mut start = shape_points.len() - 1;
      let mut last_edge: Option<usize> = None;
      let first_edge = all_edges.len();
      for (end, this_geo_point) in shape_points.iter().enumerate() {
        debug_assert!(
          planet_model.point_on_surface(this_geo_point),
          "Polygon edge point must be on surface; {this_geo_point} is not"
        );
        let edge = Edge::new(planet_model, ring, shape_points, start, end)?;
        // A point on an edge cannot serve as the test point for counting crossings.
        if edge.is_within(test_point.x, test_point.y, test_point.z)? {
          return Err(LuceneError::illegal_argument(
            "Test point is on polygon edge: not allowed",
          ));
        }
        let index = all_edges.len();
        all_edges.push(edge);
        // Link the previous edge to this one.
        if let Some(previous) = last_edge {
          all_edges[previous].next = index;
        }
        last_edge = Some(index);
        start = end;
      }
      // Close the ring and remember where to start traversing it.
      if let Some(last_edge) = last_edge {
        all_edges[last_edge].next = first_edge;
      }
      shape_start_edges.push(first_edge);
    }

    let x_tree = Tree::new::<XTree>(&all_edges)?;
    let y_tree = Tree::new::<YTree>(&all_edges)?;
    let z_tree = Tree::new::<ZTree>(&all_edges)?;

    // Keep the test point as supplied.
    let test_point1 = test_point;
    // Construct the fixed planes through the test point.
    let test_point1_fixed_y_plane = Plane::new(0.0, 1.0, 0.0, -test_point1.y);
    let test_point1_fixed_x_plane = Plane::new(1.0, 0.0, 0.0, -test_point1.x);
    let test_point1_fixed_z_plane = Plane::new(0.0, 0.0, 1.0, -test_point1.z);

    let plane = Plane::parallel(&test_point1_fixed_y_plane, true);
    // The plane's Y coordinate is -D. Compare it with the planet's maximum
    // and minimum Y poles and discard the plane if it is too close to either.
    // Apply the same check to both parallel planes on each axis.
    let test_point1_fixed_y_above_plane = if -plane.d - planet_model.get_maximum_y_value()
      > Self::NEAR_EDGE_CUTOFF
      || planet_model.get_minimum_y_value() + plane.d > Self::NEAR_EDGE_CUTOFF
    {
      None
    } else {
      Some(plane)
    };

    let plane = Plane::parallel(&test_point1_fixed_y_plane, false);
    let test_point1_fixed_y_below_plane = if -plane.d - planet_model.get_maximum_y_value()
      > Self::NEAR_EDGE_CUTOFF
      || planet_model.get_minimum_y_value() + plane.d > Self::NEAR_EDGE_CUTOFF
    {
      None
    } else {
      Some(plane)
    };

    let plane = Plane::parallel(&test_point1_fixed_x_plane, true);
    let test_point1_fixed_x_above_plane = if -plane.d - planet_model.get_maximum_x_value()
      > Self::NEAR_EDGE_CUTOFF
      || planet_model.get_minimum_x_value() + plane.d > Self::NEAR_EDGE_CUTOFF
    {
      None
    } else {
      Some(plane)
    };

    let plane = Plane::parallel(&test_point1_fixed_x_plane, false);
    let test_point1_fixed_x_below_plane = if -plane.d - planet_model.get_maximum_x_value()
      > Self::NEAR_EDGE_CUTOFF
      || planet_model.get_minimum_x_value() + plane.d > Self::NEAR_EDGE_CUTOFF
    {
      None
    } else {
      Some(plane)
    };

    let plane = Plane::parallel(&test_point1_fixed_z_plane, true);
    let test_point1_fixed_z_above_plane = if -plane.d - planet_model.get_maximum_z_value()
      > Self::NEAR_EDGE_CUTOFF
      || planet_model.get_minimum_z_value() + plane.d > Self::NEAR_EDGE_CUTOFF
    {
      None
    } else {
      Some(plane)
    };

    let plane = Plane::parallel(&test_point1_fixed_z_plane, false);
    let test_point1_fixed_z_below_plane = if -plane.d - planet_model.get_maximum_z_value()
      > Self::NEAR_EDGE_CUTOFF
      || planet_model.get_minimum_z_value() + plane.d > Self::NEAR_EDGE_CUTOFF
    {
      None
    } else {
      Some(plane)
    };

    // At this point we know only whether the test point is in the set.
    Ok(Self {
      base,
      index: Arc::new(PolygonIndex {
        points_list: std::mem::take(points_list),
        x_tree,
        y_tree,
        z_tree,
        edge_points,
        shape_start_edges,
        all_edges,
      }),
      test_point1_in_set: test_point_in_set,
      test_point1,
      test_point1_fixed_y_plane,
      test_point1_fixed_y_above_plane,
      test_point1_fixed_y_below_plane,
      test_point1_fixed_x_plane,
      test_point1_fixed_x_above_plane,
      test_point1_fixed_x_below_plane,
      test_point1_fixed_z_plane,
      test_point1_fixed_z_above_plane,
      test_point1_fixed_z_below_plane,
    })
  }

  /// Deserializes the rings, test point and membership flag from `input_stream`
  /// and rebuilds the edge index on `planet_model`.
  ///
  /// # Errors
  ///
  /// Propagates stream failures and the construction errors of [`Self::new`].
  pub fn read<R: Read + ?Sized>(
    planet_model: Arc<PlanetModel>,
    input_stream: &mut R,
  ) -> Result<Self> {
    let points_list = Self::read_points_list(&planet_model, input_stream)?;
    let test_point = GeoPoint::read_with_planet_model(&planet_model, input_stream)?;
    let test_point_in_set = read_boolean(input_stream)?;
    Self::new(planet_model, points_list, test_point, test_point_in_set)
  }

  /// Reads each ring as an array of surface points.
  fn read_points_list<R: Read + ?Sized>(
    planet_model: &PlanetModel,
    input_stream: &mut R,
  ) -> Result<Vec<Vec<GeoPoint>>> {
    let count = read_int(input_stream)?;
    if count < 0 {
      return Err(LuceneError::illegal_argument(format!(
        "Illegal Capacity: {count}"
      )));
    }
    let mut array = Vec::new();
    for _ in 0..count {
      array.push(read_point_array(planet_model, input_stream)?);
    }
    Ok(array)
  }
}

impl SerializableObject for GeoComplexPolygon {
  /// Writes the original rings, the test point and its membership flag, in that order.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    Self::write_points_list(output_stream, &self.index.points_list)?;
    self.test_point1.write(output_stream)?;
    write_boolean(output_stream, self.test_point1_in_set)
  }
}

impl GeoComplexPolygon {
  /// Writes the ring count followed by the point array for each ring.
  fn write_points_list<W: Write + ?Sized>(
    output_stream: &mut W,
    points_list: &[Vec<GeoPoint>],
  ) -> Result<()> {
    write_int(
      output_stream,
      i32::try_from(points_list.len())
        .map_err(|_| LuceneError::illegal_argument("array too long"))?,
    )?;
    for points in points_list {
      write_point_array(output_stream, points)?;
    }
    Ok(())
  }
}

impl Membership for GeoComplexPolygon {
  /// Determines membership by counting edge crossings from the known test point.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    self.is_in_set(
      x,
      y,
      z,
      &self.test_point1,
      self.test_point1_in_set,
      self.test_point1_fixed_x_plane,
      self.test_point1_fixed_x_above_plane,
      self.test_point1_fixed_x_below_plane,
      self.test_point1_fixed_y_plane,
      self.test_point1_fixed_y_above_plane,
      self.test_point1_fixed_y_below_plane,
      self.test_point1_fixed_z_plane,
      self.test_point1_fixed_z_above_plane,
      self.test_point1_fixed_z_below_plane,
    )
  }
}

impl GeoComplexPolygon {
  /// Given a test point, its membership and the associated planes, determine whether
  /// the check point is in the set. An even number of crossings preserves membership.
  /// A point on an edge is always inside.
  #[allow(clippy::too_many_arguments)]
  fn is_in_set(
    &self,
    x: f64,
    y: f64,
    z: f64,
    test_point: &GeoPoint,
    test_point_in_set: bool,
    test_point_fixed_x_plane: Plane,
    test_point_fixed_x_above_plane: Option<Plane>,
    test_point_fixed_x_below_plane: Option<Plane>,
    test_point_fixed_y_plane: Plane,
    test_point_fixed_y_above_plane: Option<Plane>,
    test_point_fixed_y_below_plane: Option<Plane>,
    test_point_fixed_z_plane: Plane,
    test_point_fixed_z_above_plane: Option<Plane>,
    test_point_fixed_z_below_plane: Option<Plane>,
  ) -> Result<bool> {
    // If we're right on top of the point, we know the answer.
    if test_point.is_numerically_identical_xyz(x, y, z) {
      return Ok(test_point_in_set);
    }

    // If we're right on top of any of the test planes, we navigate solely on that plane.
    if let (Some(above), Some(below)) = (
      test_point_fixed_y_above_plane,
      test_point_fixed_y_below_plane,
    ) && test_point_fixed_y_plane.evaluate_is_zero_xyz(x, y, z)
    {
      // Use the XZ plane exclusively. Traverse from the test point to the check point
      // using the y tree because y is fixed.
      let Some(crossings) = self.traverse_linear_crossings(
        test_point,
        test_point_fixed_y_plane,
        above,
        below,
        x,
        y,
        z,
        &self.index.y_tree,
        test_point.y,
      )?
      else {
        return Ok(true);
      };
      return Ok(if crossings & 1 == 0 {
        test_point_in_set
      } else {
        !test_point_in_set
      });
    }
    if let (Some(above), Some(below)) = (
      test_point_fixed_x_above_plane,
      test_point_fixed_x_below_plane,
    ) && test_point_fixed_x_plane.evaluate_is_zero_xyz(x, y, z)
    {
      // Use the YZ plane exclusively. Traverse from the test point to the check point
      // using the x tree because x is fixed.
      let Some(crossings) = self.traverse_linear_crossings(
        test_point,
        test_point_fixed_x_plane,
        above,
        below,
        x,
        y,
        z,
        &self.index.x_tree,
        test_point.x,
      )?
      else {
        return Ok(true);
      };
      return Ok(if crossings & 1 == 0 {
        test_point_in_set
      } else {
        !test_point_in_set
      });
    }
    if let (Some(above), Some(below)) = (
      test_point_fixed_z_above_plane,
      test_point_fixed_z_below_plane,
    ) && test_point_fixed_z_plane.evaluate_is_zero_xyz(x, y, z)
    {
      // Use the XY plane exclusively. Traverse from the test point to the check point
      // using the z tree because z is fixed.
      let Some(crossings) = self.traverse_linear_crossings(
        test_point,
        test_point_fixed_z_plane,
        above,
        below,
        x,
        y,
        z,
        &self.index.z_tree,
        test_point.z,
      )?
      else {
        return Ok(true);
      };
      return Ok(if crossings & 1 == 0 {
        test_point_in_set
      } else {
        !test_point_in_set
      });
    }

    // This is the expensive part. Changes here have a large effect on query throughput.
    // We need two planes to reach the check point. Find out which pairs will work.
    let planet_model = &self.base.planet_model;
    let travel_plane_fixed_x = Plane::new(1.0, 0.0, 0.0, -x);
    let travel_plane_fixed_y = Plane::new(0.0, 1.0, 0.0, -y);
    let travel_plane_fixed_z = Plane::new(0.0, 0.0, 1.0, -z);
    let plane = Plane::parallel(&travel_plane_fixed_y, true);
    let fixed_y_above_plane = if -plane.d - planet_model.get_maximum_y_value()
      > Self::NEAR_EDGE_CUTOFF
      || planet_model.get_minimum_y_value() + plane.d > Self::NEAR_EDGE_CUTOFF
    {
      None
    } else {
      Some(plane)
    };

    let plane = Plane::parallel(&travel_plane_fixed_y, false);
    let fixed_y_below_plane = if -plane.d - planet_model.get_maximum_y_value()
      > Self::NEAR_EDGE_CUTOFF
      || planet_model.get_minimum_y_value() + plane.d > Self::NEAR_EDGE_CUTOFF
    {
      None
    } else {
      Some(plane)
    };

    let plane = Plane::parallel(&travel_plane_fixed_x, true);
    let fixed_x_above_plane = if -plane.d - planet_model.get_maximum_x_value()
      > Self::NEAR_EDGE_CUTOFF
      || planet_model.get_minimum_x_value() + plane.d > Self::NEAR_EDGE_CUTOFF
    {
      None
    } else {
      Some(plane)
    };

    let plane = Plane::parallel(&travel_plane_fixed_x, false);
    let fixed_x_below_plane = if -plane.d - planet_model.get_maximum_x_value()
      > Self::NEAR_EDGE_CUTOFF
      || planet_model.get_minimum_x_value() + plane.d > Self::NEAR_EDGE_CUTOFF
    {
      None
    } else {
      Some(plane)
    };

    let plane = Plane::parallel(&travel_plane_fixed_z, true);
    let fixed_z_above_plane = if -plane.d - planet_model.get_maximum_z_value()
      > Self::NEAR_EDGE_CUTOFF
      || planet_model.get_minimum_z_value() + plane.d > Self::NEAR_EDGE_CUTOFF
    {
      None
    } else {
      Some(plane)
    };

    let plane = Plane::parallel(&travel_plane_fixed_z, false);
    let fixed_z_below_plane = if -plane.d - planet_model.get_maximum_z_value()
      > Self::NEAR_EDGE_CUTOFF
      || planet_model.get_minimum_z_value() + plane.d > Self::NEAR_EDGE_CUTOFF
    {
      None
    } else {
      Some(plane)
    };

    // For each pair, the offset planes on both sides must meet the ellipsoid
    // within the numerical tolerance. Their fixed coordinates leave only one
    // coordinate to solve for in the ellipsoid equation.
    let mut traversal_strategies = Vec::with_capacity(12);

    // Find the intersections of each travel plane with the two complementary test point
    // planes. Each pair can yield two points on the planet, giving up to twelve routes.

    if let (Some(test_above), Some(test_below), Some(fixed_above), Some(fixed_below)) = (
      test_point_fixed_y_above_plane,
      test_point_fixed_y_below_plane,
      fixed_x_above_plane,
      fixed_x_below_plane,
    ) {
      // Check if the planes intersect inside the world.
      let check_above = 4.0
        * (fixed_above.d * fixed_above.d * planet_model.inverse_xy_scaling_squared
          + test_above.d * test_above.d * planet_model.inverse_xy_scaling_squared
          - 1.0);
      let check_below = 4.0
        * (fixed_below.d * fixed_below.d * planet_model.inverse_xy_scaling_squared
          + test_below.d * test_below.d * planet_model.inverse_xy_scaling_squared
          - 1.0);
      if check_above < Vector::MINIMUM_RESOLUTION_SQUARED
        && check_below < Vector::MINIMUM_RESOLUTION_SQUARED
      {
        let x_intersections_y = travel_plane_fixed_x
          .find_intersections(planet_model, &test_point_fixed_y_plane, Plane::NO_BOUNDS)?
          .ok_or_else(|| LuceneError::illegal_state("Coplanar traversal planes"))?;
        for p in x_intersections_y {
          // From the test point, follow the XZ plane (fixed y), then the YZ plane (fixed x).
          // Rank routes by the sum of squared chord lengths, a proxy for the
          // number of crossings. Each leg has one fixed coordinate.
          let tp_delta1 = test_point.x - p.x;
          let tp_delta2 = test_point.z - p.z;
          let cp_delta1 = y - p.y;
          let cp_delta2 = z - p.z;
          let new_distance = tp_delta1 * tp_delta1
            + tp_delta2 * tp_delta2
            + cp_delta1 * cp_delta1
            + cp_delta2 * cp_delta2;
          traversal_strategies.push(TraversalStrategy::new(
            new_distance,
            test_point.y,
            x,
            test_point_fixed_y_plane,
            test_above,
            test_below,
            travel_plane_fixed_x,
            fixed_above,
            fixed_below,
            &self.index.y_tree,
            &self.index.x_tree,
            p,
          ));
        }
      }
    }

    if let (Some(test_above), Some(test_below), Some(fixed_above), Some(fixed_below)) = (
      test_point_fixed_z_above_plane,
      test_point_fixed_z_below_plane,
      fixed_x_above_plane,
      fixed_x_below_plane,
    ) {
      // Check if the planes intersect inside the world.
      let check_above = 4.0
        * (fixed_above.d * fixed_above.d * planet_model.inverse_xy_scaling_squared
          + test_above.d * test_above.d * planet_model.inverse_z_scaling_squared
          - 1.0);
      let check_below = 4.0
        * (fixed_below.d * fixed_below.d * planet_model.inverse_xy_scaling_squared
          + test_below.d * test_below.d * planet_model.inverse_z_scaling_squared
          - 1.0);
      if check_above < Vector::MINIMUM_RESOLUTION_SQUARED
        && check_below < Vector::MINIMUM_RESOLUTION_SQUARED
      {
        let x_intersections_z = travel_plane_fixed_x
          .find_intersections(planet_model, &test_point_fixed_z_plane, Plane::NO_BOUNDS)?
          .ok_or_else(|| LuceneError::illegal_state("Coplanar traversal planes"))?;
        for p in x_intersections_z {
          // From the test point, follow the XY plane (fixed z), then the YZ plane (fixed x).
          let tp_delta1 = test_point.x - p.x;
          let tp_delta2 = test_point.y - p.y;
          let cp_delta1 = y - p.y;
          let cp_delta2 = z - p.z;
          let new_distance = tp_delta1 * tp_delta1
            + tp_delta2 * tp_delta2
            + cp_delta1 * cp_delta1
            + cp_delta2 * cp_delta2;
          traversal_strategies.push(TraversalStrategy::new(
            new_distance,
            test_point.z,
            x,
            test_point_fixed_z_plane,
            test_above,
            test_below,
            travel_plane_fixed_x,
            fixed_above,
            fixed_below,
            &self.index.z_tree,
            &self.index.x_tree,
            p,
          ));
        }
      }
    }

    if let (Some(test_above), Some(test_below), Some(fixed_above), Some(fixed_below)) = (
      test_point_fixed_x_above_plane,
      test_point_fixed_x_below_plane,
      fixed_y_above_plane,
      fixed_y_below_plane,
    ) {
      // Check if the planes intersect inside the world.
      let check_above = 4.0
        * (test_above.d * test_above.d * planet_model.inverse_xy_scaling_squared
          + fixed_above.d * fixed_above.d * planet_model.inverse_xy_scaling_squared
          - 1.0);
      let check_below = 4.0
        * (test_below.d * test_below.d * planet_model.inverse_xy_scaling_squared
          + fixed_below.d * fixed_below.d * planet_model.inverse_xy_scaling_squared
          - 1.0);
      if check_above < Vector::MINIMUM_RESOLUTION_SQUARED
        && check_below < Vector::MINIMUM_RESOLUTION_SQUARED
      {
        let y_intersections_x = travel_plane_fixed_y
          .find_intersections(planet_model, &test_point_fixed_x_plane, Plane::NO_BOUNDS)?
          .ok_or_else(|| LuceneError::illegal_state("Coplanar traversal planes"))?;
        for p in y_intersections_x {
          // From the test point, follow the YZ plane (fixed x), then the XZ plane (fixed y).
          let tp_delta1 = test_point.y - p.y;
          let tp_delta2 = test_point.z - p.z;
          let cp_delta1 = x - p.x;
          let cp_delta2 = z - p.z;
          let new_distance = tp_delta1 * tp_delta1
            + tp_delta2 * tp_delta2
            + cp_delta1 * cp_delta1
            + cp_delta2 * cp_delta2;
          traversal_strategies.push(TraversalStrategy::new(
            new_distance,
            test_point.x,
            y,
            test_point_fixed_x_plane,
            test_above,
            test_below,
            travel_plane_fixed_y,
            fixed_above,
            fixed_below,
            &self.index.x_tree,
            &self.index.y_tree,
            p,
          ));
        }
      }
    }

    if let (Some(test_above), Some(test_below), Some(fixed_above), Some(fixed_below)) = (
      test_point_fixed_z_above_plane,
      test_point_fixed_z_below_plane,
      fixed_y_above_plane,
      fixed_y_below_plane,
    ) {
      // Check if the planes intersect inside the world.
      let check_above = 4.0
        * (test_above.d * test_above.d * planet_model.inverse_z_scaling_squared
          + fixed_above.d * fixed_above.d * planet_model.inverse_xy_scaling_squared
          - 1.0);
      let check_below = 4.0
        * (test_below.d * test_below.d * planet_model.inverse_z_scaling_squared
          + fixed_below.d * fixed_below.d * planet_model.inverse_xy_scaling_squared
          - 1.0);
      if check_above < Vector::MINIMUM_RESOLUTION_SQUARED
        && check_below < Vector::MINIMUM_RESOLUTION_SQUARED
      {
        let y_intersections_z = travel_plane_fixed_y
          .find_intersections(planet_model, &test_point_fixed_z_plane, Plane::NO_BOUNDS)?
          .ok_or_else(|| LuceneError::illegal_state("Coplanar traversal planes"))?;
        for p in y_intersections_z {
          // From the test point, follow the XY plane (fixed z), then the XZ plane (fixed y).
          let tp_delta1 = test_point.x - p.x;
          let tp_delta2 = test_point.y - p.y;
          let cp_delta1 = x - p.x;
          let cp_delta2 = z - p.z;
          let new_distance = tp_delta1 * tp_delta1
            + tp_delta2 * tp_delta2
            + cp_delta1 * cp_delta1
            + cp_delta2 * cp_delta2;
          traversal_strategies.push(TraversalStrategy::new(
            new_distance,
            test_point.z,
            y,
            test_point_fixed_z_plane,
            test_above,
            test_below,
            travel_plane_fixed_y,
            fixed_above,
            fixed_below,
            &self.index.z_tree,
            &self.index.y_tree,
            p,
          ));
        }
      }
    }

    if let (Some(test_above), Some(test_below), Some(fixed_above), Some(fixed_below)) = (
      test_point_fixed_x_above_plane,
      test_point_fixed_x_below_plane,
      fixed_z_above_plane,
      fixed_z_below_plane,
    ) {
      // Check if the planes intersect inside the world.
      let check_above = 4.0
        * (test_above.d * test_above.d * planet_model.inverse_xy_scaling_squared
          + fixed_above.d * fixed_above.d * planet_model.inverse_z_scaling_squared
          - 1.0);
      let check_below = 4.0
        * (test_below.d * test_below.d * planet_model.inverse_xy_scaling_squared
          + fixed_below.d * fixed_below.d * planet_model.inverse_z_scaling_squared
          - 1.0);
      if check_above < Vector::MINIMUM_RESOLUTION_SQUARED
        && check_below < Vector::MINIMUM_RESOLUTION_SQUARED
      {
        let z_intersections_x = travel_plane_fixed_z
          .find_intersections(planet_model, &test_point_fixed_x_plane, Plane::NO_BOUNDS)?
          .ok_or_else(|| LuceneError::illegal_state("Coplanar traversal planes"))?;
        for p in z_intersections_x {
          // From the test point, follow the YZ plane (fixed x), then the XY plane (fixed z).
          let tp_delta1 = test_point.y - p.y;
          let tp_delta2 = test_point.z - p.z;
          let cp_delta1 = y - p.y;
          let cp_delta2 = x - p.x;
          let new_distance = tp_delta1 * tp_delta1
            + tp_delta2 * tp_delta2
            + cp_delta1 * cp_delta1
            + cp_delta2 * cp_delta2;
          traversal_strategies.push(TraversalStrategy::new(
            new_distance,
            test_point.x,
            z,
            test_point_fixed_x_plane,
            test_above,
            test_below,
            travel_plane_fixed_z,
            fixed_above,
            fixed_below,
            &self.index.x_tree,
            &self.index.z_tree,
            p,
          ));
        }
      }
    }

    if let (Some(test_above), Some(test_below), Some(fixed_above), Some(fixed_below)) = (
      test_point_fixed_y_above_plane,
      test_point_fixed_y_below_plane,
      fixed_z_above_plane,
      fixed_z_below_plane,
    ) {
      // Check if the planes intersect inside the world.
      let check_above = 4.0
        * (test_above.d * test_above.d * planet_model.inverse_xy_scaling_squared
          + fixed_above.d * fixed_above.d * planet_model.inverse_z_scaling_squared
          - 1.0);
      let check_below = 4.0
        * (test_below.d * test_below.d * planet_model.inverse_xy_scaling_squared
          + fixed_below.d * fixed_below.d * planet_model.inverse_z_scaling_squared
          - 1.0);
      if check_above < Vector::MINIMUM_RESOLUTION_SQUARED
        && check_below < Vector::MINIMUM_RESOLUTION_SQUARED
      {
        let z_intersections_y = travel_plane_fixed_z
          .find_intersections(planet_model, &test_point_fixed_y_plane, Plane::NO_BOUNDS)?
          .ok_or_else(|| LuceneError::illegal_state("Coplanar traversal planes"))?;
        for p in z_intersections_y {
          // From the test point, follow the XZ plane (fixed y), then the XY plane (fixed z).
          let tp_delta1 = test_point.x - p.x;
          let tp_delta2 = test_point.z - p.z;
          let cp_delta1 = y - p.y;
          let cp_delta2 = x - p.x;
          let new_distance = tp_delta1 * tp_delta1
            + tp_delta2 * tp_delta2
            + cp_delta1 * cp_delta1
            + cp_delta2 * cp_delta2;
          traversal_strategies.push(TraversalStrategy::new(
            new_distance,
            test_point.y,
            z,
            test_point_fixed_y_plane,
            test_above,
            test_below,
            travel_plane_fixed_z,
            fixed_above,
            fixed_below,
            &self.index.y_tree,
            &self.index.z_tree,
            p,
          ));
        }
      }
    }

    // Keep generation order for equal traversal distances.
    traversal_strategies.sort_by(TraversalStrategy::compare_to);
    if traversal_strategies.is_empty() {
      return Err(LuceneError::illegal_argument(
        "No dual-plane travel strategies were found",
      ));
    }
    // Loop through travel strategies, in order, until we find one that works.
    for ts in traversal_strategies {
      match ts.apply(self, test_point, test_point_in_set, x, y, z) {
        // Retry only a geometrically invalid route. Propagate other errors.
        Err(e) if matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
        result => return result,
      }
    }
    Err(LuceneError::illegal_argument(
      "Exhausted all traversal strategies",
    ))
  }
}

impl PlanetObject for GeoComplexPolygon {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoBounds for GeoComplexPolygon {}

impl GeoBaseBounds for GeoComplexPolygon {}

impl GeoBaseShape for GeoComplexPolygon {}

impl GeoMembershipShape for GeoComplexPolygon {}

impl GeoBaseAreaShape for GeoComplexPolygon {}

impl GeoPolygon for GeoComplexPolygon {}

impl GeoBasePolygon for GeoComplexPolygon {}

impl GeoArea for GeoComplexPolygon {
  /// Compares the rings and edge samples using the common area relationship rules.
  fn get_relationship<S: GeoShape>(&self, shape: &S) -> Result<i32> {
    geo_base_area_shape::get_relationship(self, shape)
  }
}

impl GeoShape for GeoComplexPolygon {
  /// Returns the final vertex of each ring, in input order.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Cow::Borrowed(&self.index.edge_points)
  }

  /// Narrows the search to the smallest coordinate interval of the
  /// bounded plane, including the plane's notable points.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    // Create the intersector.
    let mut intersector = IntersectorEdgeIterator::new(
      self.get_planet_model(),
      &self.index.points_list,
      p,
      notable_points,
      bounds,
    );
    // First, compute the bounds for the plane.
    let mut xyz_bounds = XYZBounds::new();
    p.record_xyz_bounds(self.get_planet_model(), &mut xyz_bounds, bounds)?;
    for point in notable_points {
      xyz_bounds.add_point(point.as_ref());
    }
    // If we have no bounds at all then the answer is "false".
    let (Some(max_x), Some(min_x), Some(max_y), Some(min_y), Some(max_z), Some(min_z)) = (
      xyz_bounds.get_maximum_x(),
      xyz_bounds.get_minimum_x(),
      xyz_bounds.get_maximum_y(),
      xyz_bounds.get_minimum_y(),
      xyz_bounds.get_maximum_z(),
      xyz_bounds.get_minimum_z(),
    ) else {
      return Ok(false);
    };
    // Figure out which tree likely works best.
    let x_delta = max_x - min_x;
    let y_delta = max_y - min_y;
    let z_delta = max_z - min_z;
    // Select the smallest range.
    if x_delta <= y_delta && x_delta <= z_delta {
      // Drill down in x.
      return Ok(!self.index.x_tree.traverse_range(
        &self.index.all_edges,
        &mut intersector,
        min_x,
        max_x,
      )?);
    } else if y_delta <= x_delta && y_delta <= z_delta {
      // Drill down in y.
      return Ok(!self.index.y_tree.traverse_range(
        &self.index.all_edges,
        &mut intersector,
        min_y,
        max_y,
      )?);
    } else if z_delta <= x_delta && z_delta <= y_delta {
      // Drill down in z.
      return Ok(!self.index.z_tree.traverse_range(
        &self.index.all_edges,
        &mut intersector,
        min_z,
        max_z,
      )?);
    }
    Ok(true)
  }
}

impl GeoAreaShape for GeoComplexPolygon {
  /// Visits only edges overlapping the shortest axis of the shape's bounds.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    // Create the intersector.
    let mut intersector = IntersectorShapeIterator::new(geo_shape, &self.index.points_list);
    // First, compute the bounds of the shape.
    let mut xyz_bounds = XYZBounds::new();
    geo_shape.get_bounds(&mut xyz_bounds)?;
    // Figure out which tree likely works best.
    let max_x = xyz_bounds
      .get_maximum_x()
      .ok_or_else(|| LuceneError::illegal_state("Missing maximum x"))?;
    let min_x = xyz_bounds
      .get_minimum_x()
      .ok_or_else(|| LuceneError::illegal_state("Missing minimum x"))?;
    let max_y = xyz_bounds
      .get_maximum_y()
      .ok_or_else(|| LuceneError::illegal_state("Missing maximum y"))?;
    let min_y = xyz_bounds
      .get_minimum_y()
      .ok_or_else(|| LuceneError::illegal_state("Missing minimum y"))?;
    let max_z = xyz_bounds
      .get_maximum_z()
      .ok_or_else(|| LuceneError::illegal_state("Missing maximum z"))?;
    let min_z = xyz_bounds
      .get_minimum_z()
      .ok_or_else(|| LuceneError::illegal_state("Missing minimum z"))?;
    let x_delta = max_x - min_x;
    let y_delta = max_y - min_y;
    let z_delta = max_z - min_z;
    // Select the smallest range.
    if x_delta <= y_delta && x_delta <= z_delta {
      // Drill down in x.
      return Ok(!self.index.x_tree.traverse_range(
        &self.index.all_edges,
        &mut intersector,
        min_x,
        max_x,
      )?);
    } else if y_delta <= x_delta && y_delta <= z_delta {
      // Drill down in y.
      return Ok(!self.index.y_tree.traverse_range(
        &self.index.all_edges,
        &mut intersector,
        min_y,
        max_y,
      )?);
    } else if z_delta <= x_delta && z_delta <= y_delta {
      // Drill down in z.
      return Ok(!self.index.z_tree.traverse_range(
        &self.index.all_edges,
        &mut intersector,
        min_z,
        max_z,
      )?);
    }
    Ok(true)
  }
}

impl Bounded for GeoComplexPolygon {
  /// Includes the planet extrema first, then visits each ring in edge order.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    geo_base_bounds::get_bounds(self, bounds)?;
    for &start_edge in self.index.shape_start_edges.iter() {
      let mut current_edge = start_edge;
      loop {
        let edge = &self.index.all_edges[current_edge];
        bounds.add_point(edge.start_point(&self.index.points_list));
        bounds.add_plane(
          self.get_planet_model(),
          &edge.plane,
          &[&edge.start_plane, &edge.end_plane],
        )?;
        current_edge = edge.next;
        if current_edge == start_edge {
          break;
        }
      }
    }
    Ok(())
  }
}

impl GeoOutsideDistance for GeoComplexPolygon {
  /// Measures the separation between a surface point and this polygon.
  fn compute_outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    geo_base_membership_shape::compute_outside_distance(self, distance_style, point)
  }

  /// Returns zero inside the polygon, including its boundary.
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

impl GeoBaseMembershipShape for GeoComplexPolygon {
  /// Tests both the start vertex and the bounded plane of every edge.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let mut minimum_distance = f64::INFINITY;
    for &shape_start_edge in self.index.shape_start_edges.iter() {
      let mut shape_edge = shape_start_edge;
      loop {
        let edge = &self.index.all_edges[shape_edge];
        let new_dist =
          distance_style.compute_distance_xyz(edge.start_point(&self.index.points_list), x, y, z);
        if new_dist < minimum_distance {
          minimum_distance = new_dist;
        }
        let new_plane_dist = distance_style.compute_plane_distance_xyz(
          self.get_planet_model(),
          &edge.plane,
          x,
          y,
          z,
          &[&edge.start_plane, &edge.end_plane],
        )?;
        if new_plane_dist < minimum_distance {
          minimum_distance = new_plane_dist;
        }
        shape_edge = edge.next;
        if shape_edge == shape_start_edge {
          break;
        }
      }
    }
    Ok(minimum_distance)
  }
}

impl GeoComplexPolygon {
  /// Creates a linear crossing edge iterator with the appropriate cutoff planes for
  /// this geometry and traverses one leg. Returns `None` if the endpoint is on an edge.
  #[allow(clippy::too_many_arguments)]
  fn traverse_linear_crossings(
    &self,
    test_point: &GeoPoint,
    plane: Plane,
    above_plane: Plane,
    below_plane: Plane,
    the_point_x: f64,
    the_point_y: f64,
    the_point_z: f64,
    tree: &Tree,
    value: f64,
  ) -> Result<Option<i32>> {
    fn count<I: CountingEdgeIterator>(
      tree: &Tree,
      edges: &[Edge],
      iterator: &mut I,
      value: f64,
    ) -> Result<Option<i32>> {
      // Traverse from the test point to the check point. A point on an edge needs no count.
      tree.traverse(edges, iterator, value)?;
      Ok((!iterator.is_on_edge()).then(|| iterator.get_crossing_count()))
    }

    // If the check point and the test point are parallel, we cannot determine the
    // sidedness of the bounding planes. Testing for parallelism directly proved
    // unreliable, so let the sector constructor determine whether it can build them.
    match SectorLinearCrossingEdgeIterator::new(
      self,
      test_point,
      plane,
      above_plane,
      below_plane,
      the_point_x,
      the_point_y,
      the_point_z,
    ) {
      Ok(mut iterator) => count(tree, &self.index.all_edges, &mut iterator, value),
      Err(e) if matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)) => {
        // Assume we could not construct the bounding planes. Try the full iterator instead.
        let mut iterator = FullLinearCrossingEdgeIterator::new(
          self,
          test_point,
          plane,
          above_plane,
          below_plane,
          the_point_x,
          the_point_y,
          the_point_z,
        )?;
        count(tree, &self.index.all_edges, &mut iterator, value)
      },
      Err(e) => Err(e),
    }
  }

  /// Midpoint used to choose the visible half of the edge's plane.
  const HALF_PROPORTIONS: [f64; 1] = [0.5];
}

/// A single edge with the bounds needed to determine intersections reliably for
/// the even/odd rule. All three trees refer to the same edge by index.
#[derive(Debug)]
struct Edge {
  // Indices borrow the same vertices for adjacent edges and avoid copying
  // a pair of GeoPoints into each edge's notable point array.
  ring: usize,
  start: usize,
  end: usize,
  start_plane: SidedPlane,
  end_plane: SidedPlane,
  backing_plane: SidedPlane,
  plane: Plane,
  plane_bounds: XYZBounds,
  next: usize,
}

impl Edge {
  /// Clip the connecting plane at both vertices and retain the side
  /// containing the point halfway along the arc.
  fn new(
    pm: &PlanetModel,
    ring: usize,
    points: &[GeoPoint],
    start: usize,
    end: usize,
  ) -> Result<Self> {
    let start_point = &points[start];
    let end_point = &points[end];
    let plane = Plane::from_points(start_point, end_point)?;
    let start_plane = SidedPlane::new(end_point, &plane, start_point)?;
    let end_plane = SidedPlane::new(start_point, &plane, end_point)?;
    let interpolation_point = &plane.interpolate(
      pm,
      start_point,
      end_point,
      &GeoComplexPolygon::HALF_PROPORTIONS,
    )?[0];
    let backing_plane = SidedPlane::from_vector(interpolation_point, interpolation_point, 0.0)?;
    let mut plane_bounds = XYZBounds::new();
    plane_bounds.add_point(start_point);
    plane_bounds.add_point(end_point);
    plane_bounds.add_plane(pm, &plane, &[&start_plane, &end_plane, &backing_plane])?;
    Ok(Self {
      ring,
      start,
      end,
      start_plane,
      end_plane,
      backing_plane,
      plane,
      plane_bounds,
      next: 0,
    })
  }

  fn start_point<'a>(&self, points: &'a [Vec<GeoPoint>]) -> &'a GeoPoint {
    &points[self.ring][self.start]
  }

  fn end_point<'a>(&self, points: &'a [Vec<GeoPoint>]) -> &'a GeoPoint {
    &points[self.ring][self.end]
  }

  /// A point on an edge must satisfy all three clipping planes.
  fn is_within(&self, the_point_x: f64, the_point_y: f64, the_point_z: f64) -> Result<bool> {
    Ok(
      self
        .plane
        .evaluate_is_zero_xyz(the_point_x, the_point_y, the_point_z)
        && self
          .start_plane
          .is_within(the_point_x, the_point_y, the_point_z)?
        && self
          .end_plane
          .is_within(the_point_x, the_point_y, the_point_z)?
        && self
          .backing_plane
          .is_within(the_point_x, the_point_y, the_point_z)?,
    )
  }
}

/// Describes a two-plane traversal. Strategies are sorted by estimated travel
/// distance so that the shortest route is tried first.
struct TraversalStrategy<'a> {
  traversal_distance: f64,
  first_leg_value: f64,
  second_leg_value: f64,
  first_leg_plane: Plane,
  first_leg_above_plane: Plane,
  first_leg_below_plane: Plane,
  second_leg_plane: Plane,
  second_leg_above_plane: Plane,
  second_leg_below_plane: Plane,
  first_leg_tree: &'a Tree,
  second_leg_tree: &'a Tree,
  intersection_point: GeoPoint,
}

impl<'a> TraversalStrategy<'a> {
  #[allow(clippy::too_many_arguments)]
  fn new(
    traversal_distance: f64,
    first_leg_value: f64,
    second_leg_value: f64,
    first_leg_plane: Plane,
    first_leg_above_plane: Plane,
    first_leg_below_plane: Plane,
    second_leg_plane: Plane,
    second_leg_above_plane: Plane,
    second_leg_below_plane: Plane,
    first_leg_tree: &'a Tree,
    second_leg_tree: &'a Tree,
    intersection_point: GeoPoint,
  ) -> Self {
    Self {
      traversal_distance,
      first_leg_value,
      second_leg_value,
      first_leg_plane,
      first_leg_above_plane,
      first_leg_below_plane,
      second_leg_plane,
      second_leg_above_plane,
      second_leg_below_plane,
      first_leg_tree,
      second_leg_tree,
      intersection_point,
    }
  }

  /// Tries two independent legs first. If the common intersection falls
  /// on an edge, count both legs together so that each edge is visited once.
  fn apply(
    &self,
    polygon: &GeoComplexPolygon,
    test_point: &GeoPoint,
    test_point_in_set: bool,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<bool> {
    // First try two individual legs. If that fails, try the dual crossing iterator.
    let result = (|| {
      // First determine whether the intersection point is in the set. Traverse the
      // first leg from the test point to the intersection using its fixed coordinate.
      let Some(crossings) = polygon.traverse_linear_crossings(
        test_point,
        self.first_leg_plane,
        self.first_leg_above_plane,
        self.first_leg_below_plane,
        self.intersection_point.x,
        self.intersection_point.y,
        self.intersection_point.z,
        self.first_leg_tree,
        self.first_leg_value,
      )?
      else {
        // An intersection on an edge prevents counting the two legs independently.
        // The second leg needs a starting point known to be inside or outside.
        return Err(LuceneError::illegal_argument(
          "Intersection point landed on an edge -- illegal path",
        ));
      };
      let intersection_point_in_set = if crossings & 1 == 0 {
        test_point_in_set
      } else {
        !test_point_in_set
      };
      // Now traverse the final leg from the intersection point to the check point.
      let Some(crossings) = polygon.traverse_linear_crossings(
        &self.intersection_point,
        self.second_leg_plane,
        self.second_leg_above_plane,
        self.second_leg_below_plane,
        x,
        y,
        z,
        self.second_leg_tree,
        self.second_leg_value,
      )?
      else {
        return Ok(true);
      };
      Ok(if crossings & 1 == 0 {
        intersection_point_in_set
      } else {
        !intersection_point_in_set
      })
    })();
    match result {
      Err(e) if matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)) => {
        // When a leg is invalid, for example at a boundary intersection,
        // count both legs together before abandoning this route.
        let mut edge_iterator = DualCrossingEdgeIterator::new(
          polygon,
          test_point,
          self.first_leg_plane,
          self.first_leg_above_plane,
          self.first_leg_below_plane,
          self.second_leg_plane,
          self.second_leg_above_plane,
          self.second_leg_below_plane,
          x,
          y,
          z,
          &self.intersection_point,
        )?;
        self.first_leg_tree.traverse(
          &polygon.index.all_edges,
          &mut edge_iterator,
          self.first_leg_value,
        )?;
        if edge_iterator.is_on_edge() {
          return Ok(true);
        }
        self.second_leg_tree.traverse(
          &polygon.index.all_edges,
          &mut edge_iterator,
          self.second_leg_value,
        )?;
        Ok(
          edge_iterator.is_on_edge()
            || if edge_iterator.get_crossing_count() & 1 == 0 {
              test_point_in_set
            } else {
              !test_point_in_set
            },
        )
      },
      result => result,
    }
  }
}

impl Display for TraversalStrategy<'_> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "{{firstLegValue={}; secondLegValue={}; firstLegPlane={}; secondLegPlane={}; intersectionPoint={}}}",
      format_java_float(self.first_leg_value),
      format_java_float(self.second_leg_value),
      self.first_leg_plane,
      self.second_leg_plane,
      self.intersection_point
    )
  }
}

impl TraversalStrategy<'_> {
  fn compare_to(&self, other: &Self) -> Ordering {
    if self.traversal_distance < other.traversal_distance {
      return Ordering::Less;
    } else if self.traversal_distance > other.traversal_distance {
      return Ordering::Greater;
    }
    Ordering::Equal
  }
}

/// The tree calls this iterator once for each edge whose interval overlaps the query.
trait EdgeIterator {
  /// Return true to continue visiting matches or false to stop the traversal.
  fn matches(&mut self, edge: &Edge) -> Result<bool>;
}

/// An edge iterator that also records crossings during traversal.
trait CountingEdgeIterator: EdgeIterator {
  /// Returns the crossing count. Only its parity is needed to determine membership.
  fn get_crossing_count(&self) -> i32;
  /// Returns whether the endpoint lies on an edge.
  fn is_on_edge(&self) -> bool;
}

/// A node represents one edge by its minimum and maximum values along the chosen axis.
/// The tree orders edges by their lower bounds. Each node stores the greatest upper
/// bound in its subtree so a search can skip entire groups of nonoverlapping edges.
#[derive(Debug)]
struct Node {
  edge: usize,
  low: f64,
  high: f64,
  left: Option<usize>,
  right: Option<usize>,
  max: f64,
}

impl Node {
  fn new(edge: usize, minimum_value: f64, maximum_value: f64) -> Self {
    Self {
      edge,
      low: minimum_value,
      high: maximum_value,
      left: None,
      right: None,
      max: maximum_value,
    }
  }
  /// Visit this edge and then the left and right subtrees in order, stopping on request.
  fn traverse<I: EdgeIterator>(
    &self,
    edges: &[Edge],
    nodes: &[Node],
    edge_iterator: &mut I,
    min_value: f64,
    max_value: f64,
  ) -> Result<bool> {
    // No edge in this subtree can match if the query starts above its maximum.
    if min_value <= self.max {
      // Does this node overlap?
      if min_value <= self.high
        && max_value >= self.low
        && !edge_iterator.matches(&edges[self.edge])?
      {
        return Ok(false);
      }
      if let Some(left) = self.left
        && !nodes[left].traverse(edges, nodes, edge_iterator, min_value, max_value)?
      {
        return Ok(false);
      }
      // Every interval on the right starts at or above this lower bound.
      if let Some(right) = self.right
        && max_value >= self.low
        && !nodes[right].traverse(edges, nodes, edge_iterator, min_value, max_value)?
      {
        return Ok(false);
      }
    }
    Ok(true)
  }
}

/// A balanced interval tree over the polygon edges along one coordinate axis.
#[derive(Debug)]
struct Tree {
  root_node: Option<usize>,
  nodes: Vec<Node>,
}

impl Tree {
  /// Builds the tree from all edges using the bounds for the selected axis.
  fn new<A: TreeAxis>(all_edges: &[Edge]) -> Result<Self> {
    // Sort the edge intervals by their lower bounds, breaking ties by upper bound.
    let mut nodes = Vec::with_capacity(all_edges.len());
    for (i, edge) in all_edges.iter().enumerate() {
      nodes.push(Node::new(i, A::get_minimum(edge)?, A::get_maximum(edge)?));
    }
    nodes.sort_by(|left, right| {
      CoreHelper::compare_f64(left.low, right.low)
        .then_with(|| CoreHelper::compare_f64(left.max, right.max))
    });
    let high = nodes.len() as isize - 1;
    let root_node = Self::create_tree(&mut nodes, 0, high);
    Ok(Self { root_node, nodes })
  }
  /// Builds a balanced subtree from a sorted range of edge intervals.
  fn create_tree(nodes: &mut [Node], low: isize, high: isize) -> Option<usize> {
    if low > high {
      return None;
    }
    // Use the midpoint as the root.
    let mid = (low + high) >> 1;
    let i = mid as usize;
    // Build both children.
    let left = Self::create_tree(nodes, low, mid - 1);
    let right = Self::create_tree(nodes, mid + 1, high);
    nodes[i].left = left;
    nodes[i].right = right;
    // Pull each child's maximum up to this node.
    if let Some(left) = left {
      nodes[i].max = CoreHelper::max_f64(nodes[i].max, nodes[left].max);
    }
    if let Some(right) = right {
      nodes[i].max = CoreHelper::max_f64(nodes[i].max, nodes[right].max);
    }
    Some(i)
  }
  /// Visit every edge whose interval contains the given value.
  /// Returns false if the iterator stops the traversal early.
  fn traverse<I: EdgeIterator>(
    &self,
    edges: &[Edge],
    edge_iterator: &mut I,
    value: f64,
  ) -> Result<bool> {
    self.traverse_range(edges, edge_iterator, value, value)
  }
  /// Visit overlapping edges, calling the iterator at most once per edge.
  /// Returns false if the iterator stops the traversal early.
  fn traverse_range<I: EdgeIterator>(
    &self,
    edges: &[Edge],
    edge_iterator: &mut I,
    min_value: f64,
    max_value: f64,
  ) -> Result<bool> {
    let Some(root_node) = self.root_node else {
      return Ok(true);
    };
    self.nodes[root_node].traverse(edges, &self.nodes, edge_iterator, min_value, max_value)
  }
}

/// Supplies the coordinate bounds used to build an interval tree.
trait TreeAxis {
  /// Returns the minimum coordinate of the edge along this axis.
  fn get_minimum(edge: &Edge) -> Result<f64>;
  /// Returns the maximum coordinate of the edge along this axis.
  fn get_maximum(edge: &Edge) -> Result<f64>;
}

/// Edge intervals along the z-axis.
struct ZTree;

impl TreeAxis for ZTree {
  fn get_minimum(edge: &Edge) -> Result<f64> {
    edge
      .plane_bounds
      .get_minimum_z()
      .ok_or_else(|| LuceneError::illegal_state("Missing lower bound for polygon edge"))
  }

  fn get_maximum(edge: &Edge) -> Result<f64> {
    edge
      .plane_bounds
      .get_maximum_z()
      .ok_or_else(|| LuceneError::illegal_state("Missing upper bound for polygon edge"))
  }
}

/// Edge intervals along the y-axis.
struct YTree;

impl TreeAxis for YTree {
  fn get_minimum(edge: &Edge) -> Result<f64> {
    edge
      .plane_bounds
      .get_minimum_y()
      .ok_or_else(|| LuceneError::illegal_state("Missing lower bound for polygon edge"))
  }

  fn get_maximum(edge: &Edge) -> Result<f64> {
    edge
      .plane_bounds
      .get_maximum_y()
      .ok_or_else(|| LuceneError::illegal_state("Missing upper bound for polygon edge"))
  }
}

/// Edge intervals along the x-axis.
struct XTree;

impl TreeAxis for XTree {
  fn get_minimum(edge: &Edge) -> Result<f64> {
    edge
      .plane_bounds
      .get_minimum_x()
      .ok_or_else(|| LuceneError::illegal_state("Missing lower bound for polygon edge"))
  }

  fn get_maximum(edge: &Edge) -> Result<f64> {
    edge
      .plane_bounds
      .get_maximum_x()
      .ok_or_else(|| LuceneError::illegal_state("Missing upper bound for polygon edge"))
  }
}

/// Stops at the first edge that intersects the plane within the supplied bounds.
struct IntersectorEdgeIterator<'a, P, M: ?Sized> {
  planet_model: &'a PlanetModel,
  points: &'a [Vec<GeoPoint>],
  plane: &'a Plane,
  notable_points: &'a [P],
  bounds: &'a [&'a M],
}

impl<'a, P, M: ?Sized> IntersectorEdgeIterator<'a, P, M> {
  fn new(
    planet_model: &'a PlanetModel,
    points: &'a [Vec<GeoPoint>],
    plane: &'a Plane,
    notable_points: &'a [P],
    bounds: &'a [&'a M],
  ) -> Self {
    Self {
      planet_model,
      points,
      plane,
      notable_points,
      bounds,
    }
  }
}

impl<P: AsRef<GeoPoint>, M: Membership + ?Sized> EdgeIterator
  for IntersectorEdgeIterator<'_, P, M>
{
  fn matches(&mut self, edge: &Edge) -> Result<bool> {
    Ok(!self.plane.intersects(
      self.planet_model,
      &edge.plane,
      self.notable_points,
      &[edge.start_point(self.points), edge.end_point(self.points)],
      self.bounds,
      &[&edge.start_plane, &edge.end_plane],
    )?)
  }
}

/// Stops at the first edge that intersects the supplied shape.
struct IntersectorShapeIterator<'a, S> {
  shape: &'a S,
  points: &'a [Vec<GeoPoint>],
}

impl<'a, S> IntersectorShapeIterator<'a, S> {
  fn new(shape: &'a S, points: &'a [Vec<GeoPoint>]) -> Self {
    Self { shape, points }
  }
}

impl<S: GeoShape> EdgeIterator for IntersectorShapeIterator<'_, S> {
  fn matches(&mut self, edge: &Edge) -> Result<bool> {
    Ok(!self.shape.intersects(
      &edge.plane,
      &[edge.start_point(self.points), edge.end_point(self.points)],
      &[&edge.start_plane, &edge.end_plane],
    )?)
  }
}

/// Counts verifiable edge crossings over half the world.
struct FullLinearCrossingEdgeIterator<'a> {
  polygon: &'a GeoComplexPolygon,
  plane: Plane,
  above_plane: Plane,
  below_plane: Plane,
  bound: SidedPlane,
  the_point_x: f64,
  the_point_y: f64,
  the_point_z: f64,
  on_edge: bool,
  above_crossing_count: i32,
  below_crossing_count: i32,
}

impl<'a> FullLinearCrossingEdgeIterator<'a> {
  #[allow(clippy::too_many_arguments)]
  fn new(
    polygon: &'a GeoComplexPolygon,
    test_point: &GeoPoint,
    plane: Plane,
    above_plane: Plane,
    below_plane: Plane,
    the_point_x: f64,
    the_point_y: f64,
    the_point_z: f64,
  ) -> Result<Self> {
    debug_assert!(
      plane.evaluate_is_zero_xyz(the_point_x, the_point_y, the_point_z),
      "Check point is not on travel plane"
    );
    debug_assert!(
      plane.evaluate_is_zero(test_point),
      "Test point is not on travel plane"
    );
    if plane.vector.is_numerically_identical(test_point) {
      return Err(LuceneError::illegal_argument(
        "Plane vector identical to testpoint vector",
      ));
    }
    // Either half of the world will do, but we must choose exactly one.
    let bound = SidedPlane::from_points(&plane, test_point)?;
    Ok(Self {
      polygon,
      plane,
      above_plane,
      below_plane,
      bound,
      the_point_x,
      the_point_y,
      the_point_z,
      on_edge: false,
      above_crossing_count: 0,
      below_crossing_count: 0,
    })
  }
}

impl CountingEdgeIterator for FullLinearCrossingEdgeIterator<'_> {
  fn get_crossing_count(&self) -> i32 {
    self.above_crossing_count.min(self.below_crossing_count)
  }

  fn is_on_edge(&self) -> bool {
    self.on_edge
  }
}

impl EdgeIterator for FullLinearCrossingEdgeIterator<'_> {
  fn matches(&mut self, edge: &Edge) -> Result<bool> {
    // Early exit if the point is on the edge.
    if edge.is_within(self.the_point_x, self.the_point_y, self.the_point_z)? {
      self.on_edge = true;
      return Ok(false);
    }

    // Follow the same checks as the dual crossing iterator for a single leg.
    // The tree can return edges that miss the travel plane. Check for an intersection first.
    let plane_crossings = self.plane.find_intersections(
      &self.polygon.base.planet_model,
      &edge.plane,
      &[&self.bound, &edge.start_plane, &edge.end_plane],
    )?;
    if plane_crossings.is_some_and(|crossings| crossings.is_empty())
        // Rounding can hide an intersection at an endpoint. Check both endpoints before skipping.
        && !self.plane.evaluate_is_zero(edge.start_point(&self.polygon.index.points_list))
        && !self.plane.evaluate_is_zero(edge.end_point(&self.polygon.index.points_list))
    {
      return Ok(true);
    }

    // Once the travel plane check passes, count crossings against the
    // envelope planes on either side of it.
    let above_crossings = self.count_crossings(edge, &self.above_plane, &self.bound)?;
    self.above_crossing_count += above_crossings;
    let below_crossings = self.count_crossings(edge, &self.below_plane, &self.bound)?;
    self.below_crossing_count += below_crossings;
    Ok(true)
  }
}

impl FullLinearCrossingEdgeIterator<'_> {
  /// Find intersections with the envelope plane and determine which are actual crossings.
  fn count_crossings(
    &self,
    edge: &Edge,
    envelope_plane: &Plane,
    envelope_bound: &SidedPlane,
  ) -> Result<i32> {
    let intersections = edge.plane.find_intersections(
      &self.polygon.base.planet_model,
      envelope_plane,
      &[envelope_bound],
    )?;
    let mut crossings = 0;
    if let Some(intersections) = intersections {
      for intersection in intersections {
        if edge.start_plane.strictly_within(&intersection)
          && edge.end_plane.strictly_within(&intersection)
        {
          // The intersection is strictly inside the edge, clear of any shared endpoint.
          crossings +=
            i32::from(self.edge_crosses_envelope(&edge.plane, &intersection, envelope_plane)?);
        }
      }
    }
    Ok(crossings)
  }

  /// The edge crosses the envelope if exactly one adjoining point lies
  /// on the travel plane within the chosen half of the world.
  fn edge_crosses_envelope(
    &self,
    edge_plane: &Plane,
    intersection_point: &GeoPoint,
    envelope_plane: &Plane,
  ) -> Result<bool> {
    let Some(adjoining_points) =
      self
        .polygon
        .find_adjoining_points(edge_plane, intersection_point, envelope_plane)?
    else {
      // If the planes are effectively parallel, assume a crossing.
      return Ok(true);
    };
    let mut within_count = 0;
    for adjoining in adjoining_points {
      if self.plane.evaluate_is_zero(&adjoining) && self.bound.is_within_vector(&adjoining)? {
        within_count += 1;
      }
    }
    Ok((within_count & 1) != 0)
  }
}

/// Counts verifiable edge crossings in a sector spanning less than half the world.
struct SectorLinearCrossingEdgeIterator<'a> {
  polygon: &'a GeoComplexPolygon,
  plane: Plane,
  above_plane: Plane,
  below_plane: Plane,
  bound1: SidedPlane,
  bound2: SidedPlane,
  the_point_x: f64,
  the_point_y: f64,
  the_point_z: f64,
  on_edge: bool,
  above_crossing_count: i32,
  below_crossing_count: i32,
}

impl<'a> SectorLinearCrossingEdgeIterator<'a> {
  #[allow(clippy::too_many_arguments)]
  fn new(
    polygon: &'a GeoComplexPolygon,
    test_point: &GeoPoint,
    plane: Plane,
    above_plane: Plane,
    below_plane: Plane,
    the_point_x: f64,
    the_point_y: f64,
    the_point_z: f64,
  ) -> Result<Self> {
    debug_assert!(
      plane.evaluate_is_zero_xyz(the_point_x, the_point_y, the_point_z),
      "Check point is not on travel plane"
    );
    debug_assert!(
      plane.evaluate_is_zero(test_point),
      "Test point is not on travel plane"
    );
    // Guard against two coincident bounds that could exclude every point.
    let bound1 = SidedPlane::from_xyz(the_point_x, the_point_y, the_point_z, &plane, test_point)?;
    let bound2 =
      SidedPlane::from_point_xyz(test_point, &plane, the_point_x, the_point_y, the_point_z)?;
    if bound1.is_numerically_identical(&bound2) {
      return Err(LuceneError::illegal_argument(
        "Sector iterator unreliable when bounds planes are numerically identical",
      ));
    }
    Ok(Self {
      polygon,
      plane,
      above_plane,
      below_plane,
      bound1,
      bound2,
      the_point_x,
      the_point_y,
      the_point_z,
      on_edge: false,
      above_crossing_count: 0,
      below_crossing_count: 0,
    })
  }
}

impl CountingEdgeIterator for SectorLinearCrossingEdgeIterator<'_> {
  fn get_crossing_count(&self) -> i32 {
    self.above_crossing_count.min(self.below_crossing_count)
  }

  fn is_on_edge(&self) -> bool {
    self.on_edge
  }
}

impl EdgeIterator for SectorLinearCrossingEdgeIterator<'_> {
  fn matches(&mut self, edge: &Edge) -> Result<bool> {
    // Early exit if the point is on the edge.
    if edge.is_within(self.the_point_x, self.the_point_y, self.the_point_z)? {
      // A point on the boundary is inside the polygon by definition.
      self.on_edge = true;
      return Ok(false);
    }

    // Follow the same checks as the dual crossing iterator for a single leg.
    // The tree can return edges that miss the travel plane. Check for an intersection first.
    let plane_crossings = self.plane.find_intersections(
      &self.polygon.base.planet_model,
      &edge.plane,
      &[
        &self.bound1,
        &self.bound2,
        &edge.start_plane,
        &edge.end_plane,
      ],
    )?;
    // Coincident planes yield no distinct intersection points. Keep those edges for counting.
    if plane_crossings.is_some_and(|crossings| crossings.is_empty())
        // Rounding can hide an intersection at an endpoint. Check both endpoints before skipping.
        && !self.plane.evaluate_is_zero(edge.start_point(&self.polygon.index.points_list))
        && !self.plane.evaluate_is_zero(edge.end_point(&self.polygon.index.points_list))
    {
      // The edge misses the travel plane.
      return Ok(true);
    }

    // Once the travel plane check passes, count crossings against the
    // envelope planes on either side of it.
    let above_crossings =
      self.count_crossings(edge, &self.above_plane, &self.bound1, &self.bound2)?;
    self.above_crossing_count += above_crossings;
    let below_crossings =
      self.count_crossings(edge, &self.below_plane, &self.bound1, &self.bound2)?;
    self.below_crossing_count += below_crossings;
    Ok(true)
  }
}

impl SectorLinearCrossingEdgeIterator<'_> {
  /// Find intersections with the envelope plane and determine which are actual crossings.
  fn count_crossings(
    &self,
    edge: &Edge,
    envelope_plane: &Plane,
    envelope_bound1: &SidedPlane,
    envelope_bound2: &SidedPlane,
  ) -> Result<i32> {
    let intersections = edge.plane.find_intersections(
      &self.polygon.base.planet_model,
      envelope_plane,
      &[envelope_bound1, envelope_bound2],
    )?;
    let mut crossings = 0;
    if let Some(intersections) = intersections {
      for intersection in intersections {
        if edge.start_plane.strictly_within(&intersection)
          && edge.end_plane.strictly_within(&intersection)
        {
          // The intersection is strictly inside the edge, clear of any shared endpoint.
          let counter =
            i32::from(self.edge_crosses_envelope(&edge.plane, &intersection, envelope_plane)?);
          crossings += counter;
        }
      }
    }
    Ok(crossings)
  }

  /// The edge crosses the envelope if exactly one adjoining point lies
  /// on the travel plane within both sector bounds.
  fn edge_crosses_envelope(
    &self,
    edge_plane: &Plane,
    intersection_point: &GeoPoint,
    envelope_plane: &Plane,
  ) -> Result<bool> {
    let Some(adjoining_points) =
      self
        .polygon
        .find_adjoining_points(edge_plane, intersection_point, envelope_plane)?
    else {
      // If the planes are effectively parallel, assume a crossing.
      return Ok(true);
    };
    let mut within_count = 0;
    for adjoining in adjoining_points {
      if self.plane.evaluate_is_zero(&adjoining)
        && self.bound1.is_within_vector(&adjoining)?
        && self.bound2.is_within_vector(&adjoining)?
      {
        within_count += 1;
      }
    }
    Ok((within_count & 1) != 0)
  }
}

/// The inside and outside envelope planes for both legs and the cutoff
/// planes at the two corners, computed together on first use.
struct InsideOutside {
  test_point_inside_plane: Plane,
  test_point_outside_plane: Plane,
  travel_inside_plane: Plane,
  travel_outside_plane: Plane,
  inside_test_point_cutoff_plane: SidedPlane,
  inside_travel_cutoff_plane: SidedPlane,
  outside_test_point_cutoff_plane: SidedPlane,
  outside_travel_cutoff_plane: SidedPlane,
}

/// Counts verifiable edge crossings on a two-leg journey. When the legs
/// meet on an edge, a single iterator can assess that edge for both legs.
struct DualCrossingEdgeIterator<'a> {
  polygon: &'a GeoComplexPolygon,
  // Remember the edges already tallied on either leg. Most transitions cross
  // no edges at all, so allocate the set only when we encounter an edge.
  seen_edges: Option<HashSet<(usize, usize)>>,
  test_point: &'a GeoPoint,
  test_point_plane: Plane,
  test_point_above_plane: Plane,
  test_point_below_plane: Plane,
  travel_plane: Plane,
  travel_above_plane: Plane,
  travel_below_plane: Plane,
  the_point_x: f64,
  the_point_y: f64,
  the_point_z: f64,
  intersection_point: &'a GeoPoint,
  test_point_cutoff_plane: SidedPlane,
  check_point_cutoff_plane: SidedPlane,
  test_point_other_cutoff_plane: SidedPlane,
  check_point_other_cutoff_plane: SidedPlane,
  // Compute the inside and outside planes only as needed.
  inside_outside: Option<InsideOutside>,
  on_edge: bool,
  // Keep separate crossing counts for the inner and outer envelopes.
  inner_crossing_count: i32,
  outer_crossing_count: i32,
}

impl<'a> DualCrossingEdgeIterator<'a> {
  /// Bounds each leg between its endpoint and the intersection. Functionally
  /// identical cutoff planes cannot reliably delimit a leg.
  #[allow(clippy::too_many_arguments)]
  fn new(
    polygon: &'a GeoComplexPolygon,
    test_point: &'a GeoPoint,
    test_point_plane: Plane,
    test_point_above_plane: Plane,
    test_point_below_plane: Plane,
    travel_plane: Plane,
    travel_above_plane: Plane,
    travel_below_plane: Plane,
    the_point_x: f64,
    the_point_y: f64,
    the_point_z: f64,
    intersection_point: &'a GeoPoint,
  ) -> Result<Self> {
    debug_assert!(
      travel_plane.evaluate_is_zero(intersection_point),
      "intersection point must be on travel plane"
    );
    debug_assert!(
      test_point_plane.evaluate_is_zero(intersection_point),
      "intersection point must be on test point plane"
    );
    debug_assert!(
      !test_point.is_numerically_identical(intersection_point),
      "test point is the same as intersection point"
    );
    debug_assert!(
      !intersection_point.is_numerically_identical_xyz(the_point_x, the_point_y, the_point_z),
      "check point is same as intersection point"
    );

    // Bound the first leg from the test point to the intersection.
    let test_point_bound1 = SidedPlane::new(intersection_point, &test_point_plane, test_point)?;
    let test_point_bound2 = SidedPlane::new(test_point, &test_point_plane, intersection_point)?;
    if test_point_bound1.is_functionally_identical(&test_point_bound2) {
      return Err(LuceneError::illegal_argument(
        "Dual iterator unreliable when bounds planes are functionally identical",
      ));
    }
    let test_point_cutoff_plane = test_point_bound1;
    let test_point_other_cutoff_plane = test_point_bound2;
    // Bound the travel leg from the intersection to the check point.
    let check_point_bound1 = SidedPlane::from_point_xyz(
      intersection_point,
      &travel_plane,
      the_point_x,
      the_point_y,
      the_point_z,
    )?;
    let check_point_bound2 = SidedPlane::from_xyz(
      the_point_x,
      the_point_y,
      the_point_z,
      &travel_plane,
      intersection_point,
    )?;
    if check_point_bound1.is_functionally_identical(&check_point_bound2) {
      return Err(LuceneError::illegal_argument(
        "Dual iterator unreliable when bounds planes are functionally identical",
      ));
    }
    let check_point_cutoff_plane = check_point_bound1;
    let check_point_other_cutoff_plane = check_point_bound2;

    // The intersection must lie within the bounds of both legs.
    debug_assert!(test_point_cutoff_plane.is_within_vector(intersection_point)?);
    debug_assert!(test_point_other_cutoff_plane.is_within_vector(intersection_point)?);
    debug_assert!(check_point_cutoff_plane.is_within_vector(intersection_point)?);
    debug_assert!(check_point_other_cutoff_plane.is_within_vector(intersection_point)?);
    Ok(Self {
      polygon,
      seen_edges: None,
      test_point,
      test_point_plane,
      test_point_above_plane,
      test_point_below_plane,
      travel_plane,
      travel_above_plane,
      travel_below_plane,
      the_point_x,
      the_point_y,
      the_point_z,
      intersection_point,
      test_point_cutoff_plane,
      check_point_cutoff_plane,
      test_point_other_cutoff_plane,
      check_point_other_cutoff_plane,
      inside_outside: None,
      on_edge: false,
      inner_crossing_count: 0,
      outer_crossing_count: 0,
    })
  }

  /// Finds the inside and outside corners of the two envelopes and caches
  /// their cutoff planes for the rest of the traversal.
  fn compute_inside_outside(&mut self) -> Result<()> {
    if self.inside_outside.is_some() {
      return Ok(());
    }
    // Take the side of the travel plane that contains the test point.
    let intersection_bound1 =
      SidedPlane::from_vector(self.test_point, &self.travel_plane, self.travel_plane.d)?;
    // Take the side of the test point plane that contains the check point.
    let intersection_bound2 = SidedPlane::from_vector_xyz(
      self.the_point_x,
      self.the_point_y,
      self.the_point_z,
      &self.test_point_plane,
      self.test_point_plane.d,
    )?;
    debug_assert!(intersection_bound1.is_within_vector(self.intersection_point)?);
    debug_assert!(intersection_bound2.is_within_vector(self.intersection_point)?);

    // Try all four pairs of above and below planes. The pair that intersects
    // within both bounds forms the inside borders. Its opposite forms the
    // outside borders.
    // A pair can have two solutions on the ellipsoid. We need the one near
    // the chosen intersection. Each original plane fixes one coordinate
    // through its D value, so the coordinates help distinguish the solutions.
    let planet_model = &self.polygon.base.planet_model;
    let bounds = [&intersection_bound1, &intersection_bound2];
    let above_above = self
      .travel_above_plane
      .find_intersections(planet_model, &self.test_point_above_plane, &bounds)?
      .ok_or_else(|| LuceneError::illegal_state("above + above should not be coplanar"))?;
    let above_below = self
      .travel_above_plane
      .find_intersections(planet_model, &self.test_point_below_plane, &bounds)?
      .ok_or_else(|| LuceneError::illegal_state("above + below should not be coplanar"))?;
    let below_below = self
      .travel_below_plane
      .find_intersections(planet_model, &self.test_point_below_plane, &bounds)?
      .ok_or_else(|| LuceneError::illegal_state("below + below should not be coplanar"))?;
    let below_above = self
      .travel_below_plane
      .find_intersections(planet_model, &self.test_point_above_plane, &bounds)?
      .ok_or_else(|| LuceneError::illegal_state("below + above should not be coplanar"))?;
    debug_assert_eq!(
      [&above_above, &above_below, &below_below, &below_above]
        .iter()
        .filter(|v| !v.is_empty())
        .count(),
      1,
      "Can be exactly one inside point"
    );
    let (
      travel_inside_plane,
      test_point_inside_plane,
      travel_outside_plane,
      test_point_outside_plane,
      inside_inside_points,
    ) = if !above_above.is_empty() {
      (
        self.travel_above_plane,
        self.test_point_above_plane,
        self.travel_below_plane,
        self.test_point_below_plane,
        above_above,
      )
    } else if !above_below.is_empty() {
      (
        self.travel_above_plane,
        self.test_point_below_plane,
        self.travel_below_plane,
        self.test_point_above_plane,
        above_below,
      )
    } else if !below_below.is_empty() {
      (
        self.travel_below_plane,
        self.test_point_below_plane,
        self.travel_above_plane,
        self.test_point_above_plane,
        below_below,
      )
    } else if !below_above.is_empty() {
      (
        self.travel_below_plane,
        self.test_point_above_plane,
        self.travel_above_plane,
        self.test_point_below_plane,
        below_above,
      )
    } else {
      return Err(LuceneError::illegal_state(format!(
        "Can't find traversal intersection among: {}, {}, {}, {}",
        self.travel_above_plane,
        self.test_point_above_plane,
        self.travel_below_plane,
        self.test_point_below_plane
      )));
    };

    // Find the inside-inside intersection corresponding to the original
    // intersection. Two coordinates should be close to the original ones,
    // though the third may differ.
    let inside_inside_point = self.pick_proximate(&inside_inside_points)?;
    // Find the outside-outside intersection. The test point and check point
    // cutoff planes add no useful constraint here.
    let outside_outside_points = test_point_outside_plane
      .find_intersections(planet_model, &travel_outside_plane, Plane::NO_BOUNDS)?
      .ok_or_else(|| LuceneError::illegal_state("Coplanar outside planes"))?;
    let outside_outside_point = self.pick_proximate(&outside_outside_points)?;
    let inside_travel_cutoff_plane = SidedPlane::from_xyz(
      self.the_point_x,
      self.the_point_y,
      self.the_point_z,
      &travel_inside_plane,
      inside_inside_point,
    )?;
    let outside_travel_cutoff_plane = SidedPlane::from_xyz(
      self.the_point_x,
      self.the_point_y,
      self.the_point_z,
      &travel_inside_plane,
      outside_outside_point,
    )?;
    let inside_test_point_cutoff_plane = SidedPlane::new(
      self.test_point,
      &test_point_inside_plane,
      inside_inside_point,
    )?;
    let outside_test_point_cutoff_plane = SidedPlane::new(
      self.test_point,
      &test_point_outside_plane,
      outside_outside_point,
    )?;
    self.inside_outside = Some(InsideOutside {
      test_point_inside_plane,
      test_point_outside_plane,
      travel_inside_plane,
      travel_outside_plane,
      inside_test_point_cutoff_plane,
      inside_travel_cutoff_plane,
      outside_test_point_cutoff_plane,
      outside_travel_cutoff_plane,
    });
    Ok(())
  }

  /// Selects the off-plane intersection nearest the original intersection.
  /// A missing intersection or an exact tie leaves the traversal ambiguous.
  fn pick_proximate<'b>(&self, points: &'b [GeoPoint]) -> Result<&'b GeoPoint> {
    if points.is_empty() {
      return Err(LuceneError::illegal_argument(
        "No off-plane intersection points were found; can't compute traversal",
      ));
    } else if points.len() == 1 {
      return Ok(&points[0]);
    }
    let p1_dist = GeoComplexPolygon::compute_squared_distance(&points[0], self.intersection_point);
    let p2_dist = GeoComplexPolygon::compute_squared_distance(&points[1], self.intersection_point);
    if p1_dist < p2_dist {
      Ok(&points[0])
    } else if p2_dist < p1_dist {
      Ok(&points[1])
    } else {
      Err(LuceneError::illegal_argument(format!(
        "Neither off-plane intersection point matched intersection point; intersection = {}; offplane choice 0: {}; offplane choice 1: {}",
        self.intersection_point, points[0], points[1]
      )))
    }
  }
}

impl CountingEdgeIterator for DualCrossingEdgeIterator<'_> {
  fn get_crossing_count(&self) -> i32 {
    // The smaller total gives the correct parity even when the exact
    // number of crossings is unknown.
    self.inner_crossing_count.min(self.outer_crossing_count)
  }

  fn is_on_edge(&self) -> bool {
    self.on_edge
  }
}

impl EdgeIterator for DualCrossingEdgeIterator<'_> {
  fn matches(&mut self, edge: &Edge) -> Result<bool> {
    // A check point on the edge settles membership immediately.
    if edge.is_within(self.the_point_x, self.the_point_y, self.the_point_z)? {
      self.on_edge = true;
      return Ok(false);
    }
    // Treat edges that touch either leg alike.
    // 1. Assess an edge through the intersection on the first leg that sees it.
    // 2. Count its crossings with all four inner and outer envelope planes.
    // 3. Add the inner and outer counts to their respective totals.
    // 4. After both legs, use the smaller total to determine crossing parity.
    // Both traversals can visit the same edge. Record its identity so we
    // assess it only once.
    // Every vertex ends exactly one edge of its ring. This pair identifies
    // that edge in all three trees, even if another ring shares coordinates.
    let identity = (edge.ring, edge.end);
    let seen = self.seen_edges.get_or_insert_with(HashSet::new);
    if !seen.insert(identity) {
      return Ok(true);
    }

    // This is the first visit to this edge. Prepare the envelope planes.
    self.compute_inside_outside()?;
    // The trees can supply edges that miss both legs. Check for an actual
    // intersection with the bounded travel plane first.
    let planet_model = &self.polygon.base.planet_model;
    let travel_crossings = self.travel_plane.find_intersections(
      planet_model,
      &edge.plane,
      &[
        &self.check_point_cutoff_plane,
        &self.check_point_other_cutoff_plane,
        &edge.start_plane,
        &edge.end_plane,
      ],
    )?;
    if travel_crossings.is_some_and(|v| v.is_empty()) {
      // The edge missed the travel plane. Try the test point plane next.
      let test_point_crossings = self.test_point_plane.find_intersections(
        planet_model,
        &edge.plane,
        &[
          &self.test_point_cutoff_plane,
          &self.test_point_other_cutoff_plane,
          &edge.start_plane,
          &edge.end_plane,
        ],
      )?;
      if test_point_crossings.is_some_and(|v| v.is_empty())
        // As a last resort, see if the endpoints are on either plane. The intersection
        // computation might not detect near-miss edges otherwise.
        && !self.travel_plane.evaluate_is_zero(edge.start_point(&self.polygon.index.points_list))
        && !self.travel_plane.evaluate_is_zero(edge.end_point(&self.polygon.index.points_list))
        && !self.test_point_plane.evaluate_is_zero(edge.start_point(&self.polygon.index.points_list))
        && !self.test_point_plane.evaluate_is_zero(edge.end_point(&self.polygon.index.points_list))
      {
        return Ok(true);
      }
    }

    // Count crossings against the inner and outer envelopes. We have
    // already established that the edge touches at least one leg.
    let planes = expect_invariant!(
      self.inside_outside.as_ref(),
      "compute_inside_outside initializes the planes before counting crossings"
    );
    self.inner_crossing_count += self.count_crossings(
      edge,
      &planes.travel_inside_plane,
      &self.check_point_cutoff_plane,
      &planes.inside_travel_cutoff_plane,
      &planes.test_point_inside_plane,
      &self.test_point_cutoff_plane,
      &planes.inside_test_point_cutoff_plane,
    )?;
    self.outer_crossing_count += self.count_crossings(
      edge,
      &planes.travel_outside_plane,
      &self.check_point_cutoff_plane,
      &planes.outside_travel_cutoff_plane,
      &planes.test_point_outside_plane,
      &self.test_point_cutoff_plane,
      &planes.outside_test_point_cutoff_plane,
    )?;
    Ok(true)
  }
}

impl DualCrossingEdgeIterator<'_> {
  #[allow(clippy::too_many_arguments)]
  /// Finds intersections with a pair of envelope planes, removes duplicates
  /// and checks which intersections actually cross the envelope.
  fn count_crossings(
    &self,
    edge: &Edge,
    travel_envelope_plane: &Plane,
    travel_envelope_bound1: &SidedPlane,
    travel_envelope_bound2: &SidedPlane,
    test_point_envelope_plane: &Plane,
    test_point_envelope_bound1: &SidedPlane,
    test_point_envelope_bound2: &SidedPlane,
  ) -> Result<i32> {
    let planet_model = &self.polygon.base.planet_model;
    let travel_intersections = edge.plane.find_intersections(
      planet_model,
      travel_envelope_plane,
      &[travel_envelope_bound1, travel_envelope_bound2],
    )?;
    let test_point_intersections = edge.plane.find_intersections(
      planet_model,
      test_point_envelope_plane,
      &[test_point_envelope_bound1, test_point_envelope_bound2],
    )?;
    let mut crossings = 0;
    if let Some(travel_intersections) = travel_intersections {
      for intersection in travel_intersections {
        if edge.start_plane.strictly_within(&intersection)
          && edge.end_plane.strictly_within(&intersection)
        {
          // If both envelopes meet the edge at the same point, leave that
          // intersection for the test point envelope below.
          let mut not_dup = true;
          if let Some(test_point_intersections) = &test_point_intersections {
            for other_intersection in test_point_intersections {
              if edge.start_plane.strictly_within(other_intersection)
                && edge.end_plane.strictly_within(other_intersection)
                && intersection.is_numerically_identical(other_intersection)
              {
                not_dup = false;
                break;
              }
            }
          }
          if !not_dup {
            continue;
          }
          // This intersection belongs only to the travel envelope.
          crossings += i32::from(self.edge_crosses_envelope(
            &edge.plane,
            &intersection,
            travel_envelope_plane,
          )?);
        }
      }
    }
    if let Some(test_point_intersections) = test_point_intersections {
      // Each remaining intersection can now be assessed exactly once.
      for intersection in test_point_intersections {
        if edge.start_plane.strictly_within(&intersection)
          && edge.end_plane.strictly_within(&intersection)
        {
          crossings += i32::from(self.edge_crosses_envelope(
            &edge.plane,
            &intersection,
            test_point_envelope_plane,
          )?);
        }
      }
    }
    Ok(crossings)
  }

  /// Checks whether the edge crosses the envelope at this intersection.
  /// Count adjoining points on either bounded leg. An odd count means
  /// the edge crosses the envelope.
  fn edge_crosses_envelope(
    &self,
    edge_plane: &Plane,
    intersection_point: &GeoPoint,
    envelope_plane: &Plane,
  ) -> Result<bool> {
    let Some(adjoining_points) =
      self
        .polygon
        .find_adjoining_points(edge_plane, intersection_point, envelope_plane)?
    else {
      // Couldn't find good adjoining points, so just assume there is a crossing.
      return Ok(true);
    };
    let mut within_count = 0;
    for adjoining in adjoining_points {
      if (self.travel_plane.evaluate_is_zero(&adjoining)
        && self.check_point_cutoff_plane.is_within_vector(&adjoining)?
        && self
          .check_point_other_cutoff_plane
          .is_within_vector(&adjoining)?)
        || (self.test_point_plane.evaluate_is_zero(&adjoining)
          && self.test_point_cutoff_plane.is_within_vector(&adjoining)?
          && self
            .test_point_other_cutoff_plane
            .is_within_vector(&adjoining)?)
      {
        within_count += 1;
      }
    }
    Ok((within_count & 1) != 0)
  }
}

impl GeoComplexPolygon {
  /// Step along the edge in both directions. A large step can skip a
  /// transition, while rounding can hide one if the step is too small.
  const DELTA_DISTANCE: f64 = Vector::MINIMUM_RESOLUTION;
  /// At this limit the planes are effectively parallel. Count a crossing.
  const MAX_ITERATIONS: usize = 100;
  /// Both adjoining points must exceed this offset from the envelope plane
  /// before we can assess a crossing.
  const OFF_PLANE_AMOUNT: f64 = Vector::MINIMUM_RESOLUTION * 0.1;

  /// Finds two adjoining points on the ellipsoid, starting about
  /// `MINIMUM_RESOLUTION` away on either side of the intersection.
  /// The edge plane must pass through the center of the planet.
  /// Returns `None` if the planes are effectively parallel and no suitable
  /// pair can be found.
  fn find_adjoining_points(
    &self,
    plane: &Plane,
    point_on_plane: &GeoPoint,
    envelope_plane: &Plane,
  ) -> Result<Option<[GeoPoint; 2]>> {
    // The normalized perpendicular gives the direction along the edge.
    let perpendicular = Vector::from_cross_product(plane, point_on_plane)?;
    let mut distance_factor = 0.0;
    for _ in 0..Self::MAX_ITERATIONS {
      distance_factor += Self::DELTA_DISTANCE;
      // Step in opposite directions from the original point and project
      // both points back onto the ellipsoid.
      let point_a = self.base.planet_model.create_surface_point_xyz(
        point_on_plane.x + perpendicular.x * distance_factor,
        point_on_plane.y + perpendicular.y * distance_factor,
        point_on_plane.z + perpendicular.z * distance_factor,
      );
      let point_b = self.base.planet_model.create_surface_point_xyz(
        point_on_plane.x - perpendicular.x * distance_factor,
        point_on_plane.y - perpendicular.y * distance_factor,
        point_on_plane.z - perpendicular.z * distance_factor,
      );
      if envelope_plane.evaluate(&point_a).abs() > Self::OFF_PLANE_AMOUNT
        && envelope_plane.evaluate(&point_b).abs() > Self::OFF_PLANE_AMOUNT
      {
        return Ok(Some([point_a, point_b]));
      }
      // At least one point is still too close. Try a larger step.
    }
    // The iteration limit leaves the crossing unresolved.
    Ok(None)
  }

  /// Squared chord length is sufficient for ordering two intersections.
  fn compute_squared_distance(check_point: &GeoPoint, intersection_point: &GeoPoint) -> f64 {
    let distance_x = check_point.x - intersection_point.x;
    let distance_y = check_point.y - intersection_point.y;
    let distance_z = check_point.z - intersection_point.z;
    distance_x * distance_x + distance_y * distance_y + distance_z * distance_z
  }
}

impl PartialEq for GeoComplexPolygon {
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base
      && self.test_point1_in_set == other.test_point1_in_set
      && self.test_point1 == other.test_point1
      && self.index.points_list == other.index.points_list
  }
}

impl GeoComplexPolygon {
  /// Combines the model, membership bit, reference point and ordered rings.
  pub fn hash_code(&self) -> i32 {
    let mut result = self.base.hash_code();
    result = result
      .wrapping_mul(31)
      .wrapping_add(if self.test_point1_in_set { 1231 } else { 1237 });
    result = result
      .wrapping_mul(31)
      .wrapping_add(self.test_point1.hash_code());
    let mut lists_hash = 1i32;
    for points in self.index.points_list.iter() {
      let mut points_hash = 1i32;
      for p in points {
        points_hash = points_hash.wrapping_mul(31).wrapping_add(p.hash_code());
      }
      lists_hash = lists_hash.wrapping_mul(31).wrapping_add(points_hash);
    }
    result.wrapping_mul(31).wrapping_add(lists_hash)
  }
}

impl Hash for GeoComplexPolygon {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.test_point1_in_set.hash(state);
    self.test_point1.hash(state);
    self.index.points_list.hash(state);
  }
}

impl Display for GeoComplexPolygon {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    let mut edge_description = String::new();
    for &shape_start_edge in self.index.shape_start_edges.iter() {
      self.fill_in_edge_description(&mut edge_description, shape_start_edge)?;
    }
    write!(
      f,
      "GeoComplexPolygon: {{planetmodel={}, number of shapes={}, address={:x}, testPoint={}, testPointInSet={}, shapes={{{}}}}}",
      self.base.planet_model,
      self.index.shape_start_edges.len(),
      self.hash_code() as u32,
      self.test_point1,
      self.test_point1_in_set,
      edge_description
    )
  }
}

impl GeoComplexPolygon {
  /// Show up to twenty start points per ring, following the edge links.
  fn fill_in_edge_description(&self, description: &mut String, start_edge: usize) -> fmt::Result {
    description.push_str(" {");
    let mut current_edge = start_edge;
    let mut edge_counter = 0;
    loop {
      if edge_counter > 0 {
        description.push_str(", ");
      }
      if edge_counter >= 20 {
        description.push_str("...");
        break;
      }
      write!(
        description,
        "{}",
        self.index.all_edges[current_edge].start_point(&self.index.points_list)
      )?;
      current_edge = self.index.all_edges[current_edge].next;
      if current_edge == start_edge {
        break;
      }
      edge_counter += 1;
    }
    Ok(())
  }
}
