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
use crate::core::geo::geo_encoding_utils::GeoEncodingUtils;
use crate::core::geo::geo_utils::{GeoUtils, WindingOrder};
use crate::core::geo::point::Point;
use crate::core::geo::polygon::Polygon;
use crate::core::geo::rectangle::Rectangle;
use crate::core::geo::xy_encoding_utils::XYEncodingUtils;
use crate::core::geo::xy_polygon::XYPolygon;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::format_java_float;

// The code is a modified version of the JavaScript implementation provided by Mapbox
// under the following license:
//
// ISC License
//
// Copyright (c) 2016, Mapbox
//
// Permission to use, copy, modify, and/or distribute this software for any purpose with or
// without fee is hereby granted, provided that the above copyright notice and this permission
// notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH' REGARD TO THIS
// SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE
// AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
// WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT,
// NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE
// OF THIS SOFTWARE.

/// Computes a triangular mesh for a polygon using Mapbox's [earcut](https://github.com/mapbox/earcut)
/// algorithm, based on Martin Held's FIST and David Eberly's ear clipping.
///
/// Polygons must have nonzero area and no self-intersections. Holes may only touch at one vertex.
/// Extremely small coordinates can cause floating-point underflow.
pub struct Tessellator {
  // Indices preserve node identity across ring edits, including bridge endpoints that
  // share a polygon vertex index. Removed nodes keep their links until the mesh is done.
  nodes: Vec<Node>,
}

type NodeId = usize;
// Use the vertex count as a heuristic for switching to Morton order.
const VERTEX_THRESHOLD: isize = 80;
/// Recovery stage for one ring. Retry filtering and local repairs in the
/// same loop. After a successful split, recursively clip each subring
/// starting again at `Init`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State {
  Init,
  Cure,
  Split,
}

impl State {
  fn as_str(&self) -> &'static str {
    match self {
      State::Init => "INIT",
      State::Cure => "CURE",
      State::Split => "SPLIT",
    }
  }
}

enum Hole<'a> {
  LatLon(&'a Polygon),
  XY(&'a XYPolygon),
}

impl Tessellator {
  /// Triangulates a latitude/longitude polygon, optionally checking for self-intersections.
  pub fn tessellate(polygon: &Polygon, check_self_intersections: bool) -> Result<Vec<Triangle>> {
    Self::tessellate_with_monitor::<NoMonitor>(polygon, check_self_intersections, None)
  }

  /// Triangulates a latitude/longitude polygon and reports intermediate steps to a monitor.
  /// Use [`Self::tessellate`] when no monitor is needed.
  pub fn tessellate_with_monitor<M: Monitor>(
    polygon: &Polygon,
    check_self_intersections: bool,
    mut monitor: Option<&mut M>,
  ) -> Result<Vec<Triangle>> {
    let mut mesh = Self {
      nodes: Vec::with_capacity(polygon.num_points()),
    };
    // Establish a doubly-linked list of the shell points, correcting their winding order.
    let mut outer_node = mesh
      .create_doubly_linked_list(
        polygon.get_poly_lons(),
        polygon.get_poly_lats(),
        polygon.winding_order(),
        true,
        0,
        WindingOrder::Cw,
      )?
      .ok_or_else(|| LuceneError::illegal_argument("Malformed shape detected in Tessellator!"))?;
    // A shell that loops back after one or two vertices cannot form a triangle.
    if outer_node == mesh.nodes[outer_node].next
      || outer_node == mesh.nodes[mesh.nodes[outer_node].next].next
    {
      return Err(LuceneError::illegal_argument(
        "at least three non-collinear points required",
      ));
    }
    // Bridge the holes to the shell before triangulating the resulting ring.
    if polygon.num_holes() > 0 {
      outer_node = mesh.eliminate_holes(polygon, outer_node)?;
    }

    // Count input vertices, including closing vertices and holes, until
    // the count exceeds 80. Smaller rings use the ordinary scan.
    let mut threshold = VERTEX_THRESHOLD - polygon.num_points() as isize;
    let mut i = 0;
    while threshold >= 0 && i < polygon.num_holes() {
      threshold -= polygon.get_hole(i).num_points() as isize;
      i += 1;
    }
    let morton_optimized = threshold < 0;
    if morton_optimized {
      mesh.sort_by_morton(outer_node);
    }
    if check_self_intersections {
      mesh.check_intersection(outer_node, morton_optimized)?;
    }

    // Calculate the tessellation using the doubly linked list.
    let mut result = Vec::new();
    mesh.earcut_linked_list(
      outer_node,
      &mut result,
      State::Init,
      morton_optimized,
      &mut monitor,
      0,
    )?;
    if result.is_empty() {
      mesh.notify_monitor_status(MONITOR_FAILED, &mut monitor, None, &result)?;
      return Err(LuceneError::illegal_argument(
        "Unable to Tessellate shape. Possible malformed shape detected.",
      ));
    }
    mesh.notify_monitor_status(MONITOR_COMPLETED, &mut monitor, None, &result)?;
    Ok(result)
  }

  /// Triangulates a Cartesian polygon, optionally checking for self-intersections.
  pub fn tessellate_xy(
    polygon: &XYPolygon,
    check_self_intersections: bool,
  ) -> Result<Vec<Triangle>> {
    Self::tessellate_xy_with_monitor::<NoMonitor>(polygon, check_self_intersections, None)
  }

  /// Triangulates a Cartesian polygon with optional self-intersection checks
  /// and progress callbacks. With a monitor, snapshots call [`Point::new`]
  /// with y as latitude and x as longitude. This can reject otherwise valid
  /// Cartesian coordinates outside the geographic ranges. Use
  /// [`Self::tessellate_xy`] when no monitor is needed.
  pub fn tessellate_xy_with_monitor<M: Monitor>(
    polygon: &XYPolygon,
    check_self_intersections: bool,
    mut monitor: Option<&mut M>,
  ) -> Result<Vec<Triangle>> {
    let mut mesh = Self {
      nodes: Vec::with_capacity(polygon.num_points()),
    };
    // Establish a doubly-linked list of the shell points, correcting their winding order.
    let mut outer_node = mesh
      .create_doubly_linked_list(
        &XYEncodingUtils::float_array_to_double_array(polygon.get_poly_x()),
        &XYEncodingUtils::float_array_to_double_array(polygon.get_poly_y()),
        polygon.get_winding_order(),
        false,
        0,
        WindingOrder::Cw,
      )?
      .ok_or_else(|| LuceneError::illegal_argument("Malformed shape detected in Tessellator!"))?;
    // A shell that loops back after one or two vertices cannot form a triangle.
    if outer_node == mesh.nodes[outer_node].next
      || outer_node == mesh.nodes[mesh.nodes[outer_node].next].next
    {
      return Err(LuceneError::illegal_argument(
        "at least three non-collinear points required",
      ));
    }
    // Bridge the holes to the shell before triangulating the resulting ring.
    if polygon.num_holes() > 0 {
      outer_node = mesh.eliminate_holes_xy(polygon, outer_node)?;
    }

    // Count input vertices, including closing vertices and holes, until
    // the count exceeds 80. Smaller rings use the ordinary scan.
    let mut threshold = VERTEX_THRESHOLD - polygon.num_points() as isize;
    let mut i = 0;
    while threshold >= 0 && i < polygon.num_holes() {
      threshold -= polygon.get_hole(i).num_points() as isize;
      i += 1;
    }
    let morton_optimized = threshold < 0;
    if morton_optimized {
      mesh.sort_by_morton(outer_node);
    }
    if check_self_intersections {
      mesh.check_intersection(outer_node, morton_optimized)?;
    }

    // Calculate the tessellation using the doubly linked list.
    let mut result = Vec::new();
    mesh.earcut_linked_list(
      outer_node,
      &mut result,
      State::Init,
      morton_optimized,
      &mut monitor,
      0,
    )?;
    if result.is_empty() {
      mesh.notify_monitor_status(MONITOR_FAILED, &mut monitor, None, &result)?;
      return Err(LuceneError::illegal_argument(
        "Unable to Tessellate shape. Possible malformed shape detected.",
      ));
    }
    mesh.notify_monitor_status(MONITOR_COMPLETED, &mut monitor, None, &result)?;
    Ok(result)
  }

  /// Creates a circular doubly linked list using polygon points in the specified winding order.
  fn create_doubly_linked_list(
    &mut self,
    x: &[f64],
    y: &[f64],
    poly_winding_order: WindingOrder,
    is_geo: bool,
    mut start_index: usize,
    winding_order: WindingOrder,
  ) -> Result<Option<NodeId>> {
    let mut last_node = None;
    // Link points into the circular doubly-linked list in the specified winding order.
    if winding_order == poly_winding_order {
      for i in 0..x.len() {
        let index = start_index;
        start_index += 1;
        last_node = Some(self.insert_node(x, y, index, i, last_node, is_geo)?);
      }
    } else {
      for i in (0..x.len()).rev() {
        let index = start_index;
        start_index += 1;
        last_node = Some(self.insert_node(x, y, index, i, last_node, is_geo)?);
      }
    }
    // The closing vertex repeats the first vertex's coordinates.
    // Unlink the last node and follow its retained link to the first.
    if let Some(last) = last_node
      && self.is_vertex_equals(last, self.nodes[last].next)
    {
      self.remove_node(last, true);
      last_node = Some(self.nodes[last].next);
    }

    // Continue filtering from the retained ring position, if there is one.
    Ok(last_node.map(|last| self.filter_points(last, None)))
  }

  fn eliminate_holes_xy(&mut self, polygon: &XYPolygon, outer_node: NodeId) -> Result<NodeId> {
    // Keep a reference to each hole alongside its filtered list.
    let mut hole_list = Vec::with_capacity(polygon.num_holes());
    // Iterate through each array of hole vertices.
    let holes = polygon.get_holes();
    let mut node_index = polygon.num_points();
    for hole in holes {
      // Create the doubly-linked hole list.
      let list = self.create_doubly_linked_list(
        &XYEncodingUtils::float_array_to_double_array(hole.get_poly_x()),
        &XYEncodingUtils::float_array_to_double_array(hole.get_poly_y()),
        hole.get_winding_order(),
        false,
        node_index,
        WindingOrder::Ccw,
      )?;
      // Only a nonempty hole list can supply a bridge vertex.
      if let Some(list) = list {
        // Add the leftmost vertex of the hole.
        let left_most = self.fetch_leftmost(list);
        hole_list.push((left_most, Hole::XY(hole)));
      }
      node_index += hole.num_points();
    }
    Ok(self.eliminate_holes_list(hole_list, outer_node))
  }

  /// Links every hole into the outer loop, producing a single-ring polygon without holes.
  fn eliminate_holes(&mut self, polygon: &Polygon, outer_node: NodeId) -> Result<NodeId> {
    // Keep a reference to each hole alongside its filtered list.
    let mut hole_list = Vec::with_capacity(polygon.num_holes());
    // Iterate through each array of hole vertices.
    let holes = polygon.get_holes();
    let mut node_index = polygon.num_points();
    for hole in holes {
      // Create the doubly-linked hole list.
      let list = self.create_doubly_linked_list(
        hole.get_poly_lons(),
        hole.get_poly_lats(),
        hole.winding_order(),
        true,
        node_index,
        WindingOrder::Ccw,
      )?;
      let list = list
        .filter(|&node| node != self.nodes[node].next)
        .ok_or_else(|| {
          LuceneError::illegal_argument(format!("Points are all coplanar in hole: {hole}"))
        })?;
      // Add the leftmost vertex of the hole.
      let left_most = self.fetch_leftmost(list);
      hole_list.push((left_most, Hole::LatLon(hole)));
      node_index += hole.num_points();
    }
    Ok(self.eliminate_holes_list(hole_list, outer_node))
  }

  fn eliminate_holes_list(
    &mut self,
    mut hole_list: Vec<(NodeId, Hole<'_>)>,
    mut outer_node: NodeId,
  ) -> NodeId {
    // Order holes by the x and then y coordinates of their leftmost vertices.
    hole_list.sort_by(|(node_a, _), (node_b, _)| {
      let p_node_a = &self.nodes[*node_a];
      let p_node_b = &self.nodes[*node_b];
      let mut diff = p_node_a.get_x() - p_node_b.get_x();
      if diff == 0.0 {
        diff = p_node_a.get_y() - p_node_b.get_y();
        if diff == 0.0 {
          // Distinct holes can share this point. Compare the lower of each pair of neighboring y values.
          let a = CoreHelper::min_f64(
            self.nodes[p_node_a.previous].get_y(),
            self.nodes[p_node_a.next].get_y(),
          );
          let b = CoreHelper::min_f64(
            self.nodes[p_node_b.previous].get_y(),
            self.nodes[p_node_b.next].get_y(),
          );
          diff = a - b;
        }
      }
      diff.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });

    // Process holes from left to right.
    for (hole_node, hole) in hole_list {
      // Use the hole's bounds to find a connection to the outer ring before triangulation.
      let (hole_min_x, hole_max_x, hole_min_y, hole_max_y) = match hole {
        Hole::LatLon(poly) => (poly.min_lon, poly.max_lon, poly.min_lat, poly.max_lat),
        Hole::XY(poly) => (
          f64::from(poly.min_x),
          f64::from(poly.max_x),
          f64::from(poly.min_y),
          f64::from(poly.max_y),
        ),
      };
      self.eliminate_hole(
        hole_node, outer_node, hole_min_x, hole_max_x, hole_min_y, hole_max_y,
      );
      // Filter the new polygon.
      outer_node = self.filter_points(outer_node, Some(self.nodes[outer_node].next));
    }
    // Return the index of a vertex on the updated outer ring.
    outer_node
  }

  /// Finds a bridge between vertices that connects a hole with an outer ring, and links it.
  fn eliminate_hole(
    &mut self,
    hole_node: NodeId,
    outer_node: NodeId,
    hole_min_x: f64,
    hole_max_x: f64,
    hole_min_y: f64,
    hole_max_y: f64,
  ) {
    // Attempt to merge the hole using a common point if it exists.
    if self.maybe_merge_hole_with_shared_vertices(
      hole_node, outer_node, hole_min_x, hole_max_x, hole_min_y, hole_max_y,
    ) {
      return;
    }
    // Attempt to find a logical bridge between the hole and outer nodes.
    let outer_node = self.fetch_hole_bridge(hole_node, outer_node);

    // Determine whether a hole bridge could be fetched.
    if let Some(outer_node) = outer_node {
      // Compute if the bridge overlaps with a polygon edge.
      let from_polygon = self.is_point_in_line(outer_node, self.nodes[outer_node].next, hole_node)
        || self.is_point_in_line(hole_node, self.nodes[hole_node].next, outer_node);
      // Splice the hole and shell into one ring using copies of the bridge endpoints.
      let node = self.split_polygon(outer_node, hole_node, from_polygon);
      // Filter the split nodes.
      self.filter_points(node, Some(self.nodes[node].next));
    }
  }

  /// Choose a common vertex between the polygon and the hole if it exists and return true,
  /// otherwise return false.
  fn maybe_merge_hole_with_shared_vertices(
    &mut self,
    hole_node: NodeId,
    outer_node: NodeId,
    hole_min_x: f64,
    hole_max_x: f64,
    hole_min_y: f64,
    hole_max_y: f64,
  ) -> bool {
    // Attempt to find a common point between the hole and outer nodes.
    let mut shared = None;
    let mut next = outer_node;
    loop {
      if Rectangle::contains_point(
        self.nodes[next].get_y(),
        self.nodes[next].get_x(),
        hole_min_y,
        hole_max_y,
        hole_min_x,
        hole_max_x,
      ) && let Some(new_shared_vertex) = self.get_shared_vertex(hole_node, next)
      {
        match shared {
          None => shared = Some((new_shared_vertex, next)),
          Some((shared_vertex, ref mut shared_vertex_connection))
            if new_shared_vertex == shared_vertex =>
          {
            // This can only happen if this vertex has already been used for a bridge. We need to
            // choose the right one.
            *shared_vertex_connection =
              self.get_shared_inside_vertex(shared_vertex, *shared_vertex_connection, next);
          },
          _ => {},
        }
      }
      next = self.nodes[next].next;
      if next == outer_node {
        break;
      }
    }
    if let Some((shared_vertex, shared_vertex_connection)) = shared {
      // Splice the hole and shell into one ring using copies of the bridge endpoints.
      let node = self.split_polygon(shared_vertex_connection, shared_vertex, true);
      // Filter the split nodes.
      self.filter_points(node, Some(self.nodes[node].next));
      return true;
    }
    false
  }

  /// Check if the provided vertex is in the polygon and return it.
  fn get_shared_vertex(&self, polygon: NodeId, vertex: NodeId) -> Option<NodeId> {
    let mut next = polygon;
    loop {
      if self.is_vertex_equals(next, vertex) {
        return Some(next);
      }
      next = self.nodes[next].next;
      if next == polygon {
        break;
      }
    }
    None
  }

  /// Choose the vertex that has a smaller angle with the hole vertex.
  fn get_shared_inside_vertex(
    &self,
    hole_vertex: NodeId,
    candidate_a: NodeId,
    candidate_b: NodeId,
  ) -> NodeId {
    debug_assert!(
      self.is_vertex_equals(hole_vertex, candidate_a)
        && self.is_vertex_equals(hole_vertex, candidate_b),
      "expected a shared vertex at {}",
      self.nodes[hole_vertex].format_links(&self.nodes)
    );
    // We are joining candidate.previous -> hole_vertex -> hole_vertex.next.
    // A negative area means a convex angle. If both are convex/reflex choose the point of
    // minimum angle.
    let prev_a = self.nodes[candidate_a].previous;
    let next = self.nodes[hole_vertex].next;
    let a1 = area(
      self.nodes[prev_a].get_x(),
      self.nodes[prev_a].get_y(),
      self.nodes[hole_vertex].get_x(),
      self.nodes[hole_vertex].get_y(),
      self.nodes[next].get_x(),
      self.nodes[next].get_y(),
    );
    let prev_b = self.nodes[candidate_b].previous;
    let a2 = area(
      self.nodes[prev_b].get_x(),
      self.nodes[prev_b].get_y(),
      self.nodes[hole_vertex].get_x(),
      self.nodes[hole_vertex].get_y(),
      self.nodes[next].get_x(),
      self.nodes[next].get_y(),
    );

    if (a1 < 0.0) != (a2 < 0.0) {
      // One is convex, the other reflex, get the convex one.
      if a1 < a2 { candidate_a } else { candidate_b }
    } else {
      // Both are convex / reflex, choose the smallest angle.
      let angle1 = self.angle(prev_a, candidate_a, next);
      let angle2 = self.angle(prev_b, candidate_b, next);
      if angle1 < angle2 {
        candidate_a
      } else {
        candidate_b
      }
    }
  }

  fn angle(&self, a: NodeId, b: NodeId, c: NodeId) -> f64 {
    let ax = self.nodes[a].get_x() - self.nodes[b].get_x();
    let ay = self.nodes[a].get_y() - self.nodes[b].get_y();
    let cx = self.nodes[c].get_x() - self.nodes[b].get_x();
    let cy = self.nodes[c].get_y() - self.nodes[b].get_y();
    let dot_product = ax * cx + ay * cy;
    let a_length = (ax * ax + ay * ay).sqrt();
    let b_length = (cx * cx + cy * cy).sqrt();
    (dot_product / (a_length * b_length)).acos()
  }

  /// David Eberly's algorithm for finding a bridge between a hole and outer polygon.
  ///
  /// See <http://www.geometrictools.com/Documentation/TriangulationByEarClipping.pdf>.
  fn fetch_hole_bridge(&self, hole_node: NodeId, outer_node: NodeId) -> Option<NodeId> {
    let mut p = outer_node;
    let mut qx = f64::NEG_INFINITY;
    let hx = self.nodes[hole_node].get_x();
    let hy = self.nodes[hole_node].get_y();
    let mut connection = None;
    // 1. Find a segment intersected by a ray from the hole's leftmost point to the left.
    // The segment's endpoint with lesser x will be the potential connection point.
    loop {
      let node = &self.nodes[p];
      if hy <= node.get_y()
        && hy >= self.nodes[node.next].get_y()
        && self.nodes[node.next].get_y() != node.get_y()
      {
        let next = &self.nodes[node.next];
        let x = node.get_x()
          + (hy - node.get_y()) * (next.get_x() - node.get_x()) / (next.get_y() - node.get_y());
        if x <= hx && x > qx {
          qx = x;
          if x == hx {
            if hy == node.get_y() {
              return Some(p);
            }
            if hy == next.get_y() {
              return Some(node.next);
            }
          }
          connection = Some(if node.get_x() < next.get_x() {
            p
          } else {
            node.next
          });
        }
      }
      p = node.next;
      if p == outer_node {
        break;
      }
    }

    let mut connection = connection?;
    if hx == qx {
      return Some(self.nodes[connection].previous);
    }

    // 2. Keep the chosen endpoint unless a locally visible vertex in the
    // triangle formed by the hole, ray intersection and endpoint offers
    // a bridge. Minimize the angle to the ray, breaking ties toward larger x.
    let stop = connection;
    let mx = self.nodes[connection].get_x();
    let my = self.nodes[connection].get_y();
    let mut tan_min = f64::INFINITY;
    p = connection;
    loop {
      let node = &self.nodes[p];
      if hx >= node.get_x()
        && node.get_x() >= mx
        && hx != node.get_x()
        && point_in_ear(
          node.get_x(),
          node.get_y(),
          if hy < my { hx } else { qx },
          hy,
          mx,
          my,
          if hy < my { qx } else { hx },
          hy,
        )
      {
        let tan = (hy - node.get_y()).abs() / (hx - node.get_x()); // Absolute slope of the proposed bridge.
        if (tan < tan_min || (tan == tan_min && node.get_x() > self.nodes[connection].get_x()))
          && self.is_locally_inside(p, hole_node)
        {
          connection = p;
          tan_min = tan;
        }
      }
      p = node.next;
      if p == stop {
        break;
      }
    }
    Some(connection)
  }

  /// Finds the ring vertex with minimum x, breaking ties by minimum y.
  fn fetch_leftmost(&self, start: NodeId) -> NodeId {
    let mut node = start;
    let mut left_most = start;
    loop {
      // Determine if the current node possesses a lesser X position.
      if self.nodes[node].get_x() < self.nodes[left_most].get_x()
        || (self.nodes[node].get_x() == self.nodes[left_most].get_x()
          && self.nodes[node].get_y() < self.nodes[left_most].get_y())
      {
        // Maintain a reference to this node.
        left_most = node;
      }
      // Progress the search to the next node in the doubly-linked list.
      node = self.nodes[node].next;
      if node == start {
        break;
      }
    }

    // Return the node with the smallest X value.
    left_most
  }

  /// Main ear slicing loop for the doubly linked ring.
  fn earcut_linked_list<M: Monitor>(
    &mut self,
    mut curr_ear: NodeId,
    tessellation: &mut Vec<Triangle>,
    mut state: State,
    morton_optimized: bool,
    monitor: &mut Option<&mut M>,
    depth: usize,
  ) -> Result<()> {
    'earcut: loop {
      if self.nodes[curr_ear].previous == self.nodes[curr_ear].next {
        return Ok(());
      }
      let mut stop = curr_ear;
      // Iteratively slice ears.
      loop {
        self.notify_monitor(state, depth, monitor, curr_ear, tessellation)?;
        let prev_node = self.nodes[curr_ear].previous;
        let next_node = self.nodes[curr_ear].next;
        let prev = &self.nodes[prev_node];
        let ear = &self.nodes[curr_ear];
        let next = &self.nodes[next_node];
        // A reflex or collinear corner cannot be clipped as an ear. Test the other vertices
        // only for a convex candidate.
        let is_reflex = area(
          prev.get_x(),
          prev.get_y(),
          ear.get_x(),
          ear.get_y(),
          next.get_x(),
          next.get_y(),
        ) >= 0.0;
        if !is_reflex && self.is_ear(curr_ear, morton_optimized) {
          // Compute if the edges belong to the polygon.
          let ab_from_polygon = prev.is_next_edge_from_polygon;
          let bc_from_polygon = ear.is_next_edge_from_polygon;
          let ca_from_polygon = self.is_edge_from_polygon(prev_node, next_node, morton_optimized);
          // Emit the triangle before unlinking its ear from the ring.
          tessellation.push(Triangle::new(
            prev,
            ab_from_polygon,
            ear,
            bc_from_polygon,
            next,
            ca_from_polygon,
          ));
          self.remove_node(curr_ear, ca_from_polygon);
          // Skip the immediate successor after clipping to reduce sliver triangles.
          curr_ear = self.nodes[next_node].next;
          stop = curr_ear;
        } else {
          curr_ear = next_node;
          // A full pass found no more ears.
          if curr_ear == stop {
            match state {
              State::Init => {
                // Try filtering points and slicing again.
                curr_ear = self.filter_points(curr_ear, None);
                state = State::Cure;
                continue 'earcut;
              },
              State::Cure => {
                // Try curing small self-intersections locally.
                curr_ear = self.cure_local_intersections(curr_ear, tessellation, morton_optimized);
                state = State::Split;
                continue 'earcut;
              },
              State::Split => {
                // As a last resort, split the remaining polygon into two.
                if !self.split_earcut(
                  curr_ear,
                  tessellation,
                  morton_optimized,
                  monitor,
                  depth + 1,
                )? {
                  self.notify_monitor_status(
                    "SPLIT[FAILED]",
                    monitor,
                    Some(curr_ear),
                    tessellation,
                  )?;
                  // No split could triangulate the remaining ring. Returning the triangles
                  // collected so far would silently lose part of the shape.
                  return Err(LuceneError::illegal_argument(
                    "Unable to Tessellate shape. Possible malformed shape detected.",
                  ));
                }
                break;
              },
            }
          }
        }
        if self.nodes[curr_ear].previous == self.nodes[curr_ear].next {
          break;
        }
      }
      break;
    }
    Ok(())
  }

  /// Determines whether a polygon node forms a valid ear with adjacent nodes.
  fn is_ear(&self, ear: NodeId, morton_optimized: bool) -> bool {
    if morton_optimized {
      return self.morton_is_ear(ear);
    }
    // Reject the ear if it contains a reflex or collinear vertex.
    // The triangle test includes points on the edges.
    let ear = &self.nodes[ear];
    let prev = &self.nodes[ear.previous];
    let next = &self.nodes[ear.next];
    let mut node = next.next;
    while node != ear.previous {
      let p = &self.nodes[node];
      if point_in_ear(
        p.get_x(),
        p.get_y(),
        prev.get_x(),
        prev.get_y(),
        ear.get_x(),
        ear.get_y(),
        next.get_x(),
        next.get_y(),
      ) && area(
        self.nodes[p.previous].get_x(),
        self.nodes[p.previous].get_y(),
        p.get_x(),
        p.get_y(),
        self.nodes[p.next].get_x(),
        self.nodes[p.next].get_y(),
      ) >= 0.0
      {
        return false;
      }
      node = p.next;
    }
    true
  }

  /// Uses Morton codes to check the points inside the triangle's bounding box.
  fn morton_is_ear(&self, ear: NodeId) -> bool {
    let ear = &self.nodes[ear];
    let prev = &self.nodes[ear.previous];
    let next = &self.nodes[ear.next];
    // Flip the sign bits so negative encoded values sort before positive ones.
    let min_tx = prev.x.min(ear.x).min(next.x) ^ i32::MIN;
    let min_ty = prev.y.min(ear.y).min(next.y) ^ i32::MIN;
    let max_tx = prev.x.max(ear.x).max(next.x) ^ i32::MIN;
    let max_ty = prev.y.max(ear.y).max(next.y) ^ i32::MIN;
    // Restrict the search for other vertices inside the ear to the Morton range of its bounding
    // box.
    let min_z = BitUtil::interleave(min_tx, min_ty) as u64;
    let max_z = BitUtil::interleave(max_tx, max_ty) as u64;
    let inside = |node: NodeId| {
      let p = &self.nodes[node];
      p.idx != prev.idx
        && p.idx != next.idx
        && point_in_ear(
          p.get_x(),
          p.get_y(),
          prev.get_x(),
          prev.get_y(),
          ear.get_x(),
          ear.get_y(),
          next.get_x(),
          next.get_y(),
        )
        && area(
          self.nodes[p.previous].get_x(),
          self.nodes[p.previous].get_y(),
          p.get_x(),
          p.get_y(),
          self.nodes[p.next].get_x(),
          self.nodes[p.next].get_y(),
        ) >= 0.0
    };
    // Look for points inside the triangle in both directions.
    let mut p = ear.previous_z;
    let mut n = ear.next_z;
    while let Some(pi) = p
      && self.nodes[pi].morton >= min_z
      && let Some(ni) = n
      && self.nodes[ni].morton <= max_z
    {
      if inside(pi) {
        return false;
      }
      p = self.nodes[pi].previous_z;
      if inside(ni) {
        return false;
      }
      n = self.nodes[ni].next_z;
    }
    // First finish the decreasing z-order, then the increasing z-order.
    while let Some(pi) = p
      && self.nodes[pi].morton >= min_z
    {
      if inside(pi) {
        return false;
      }
      p = self.nodes[pi].previous_z;
    }
    while let Some(ni) = n
      && self.nodes[ni].morton <= max_z
    {
      if inside(ni) {
        return false;
      }
      n = self.nodes[ni].next_z;
    }
    true
  }

  /// Iterate through all polygon nodes and remove small local self-intersections.
  fn cure_local_intersections(
    &mut self,
    mut start_node: NodeId,
    tessellation: &mut Vec<Triangle>,
    morton_optimized: bool,
  ) -> NodeId {
    let mut node = start_node;
    loop {
      let next_node = self.nodes[node].next;
      let a = self.nodes[node].previous;
      let b = self.nodes[next_node].next;
      let av = &self.nodes[a];
      let bv = &self.nodes[b];
      let curr = &self.nodes[node];
      let next = &self.nodes[next_node];
      // A self-intersection where edge (v[i-1],v[i]) intersects (v[i+1],v[i+2]).
      if !self.is_vertex_equals(a, b)
        && Self::lines_intersect(
          av.get_x(),
          av.get_y(),
          curr.get_x(),
          curr.get_y(),
          next.get_x(),
          next.get_y(),
          bv.get_x(),
          bv.get_y(),
        )
        && self.is_locally_inside(a, b)
        && self.is_locally_inside(b, a)
        // This call is expensive so do it last.
        && !self.is_intersecting_polygon(a, av.get_x(), av.get_y(), bv.get_x(), bv.get_y())
      {
        // Use the stored boundary flag for adjacent vertices and check the original polygon for
        // other edges.
        let ab = if av.next == node {
          av.is_next_edge_from_polygon
        } else {
          self.is_edge_from_polygon(a, node, morton_optimized)
        };
        let bc = if curr.next == b {
          curr.is_next_edge_from_polygon
        } else {
          self.is_edge_from_polygon(node, b, morton_optimized)
        };
        let ca = if bv.next == a {
          bv.is_next_edge_from_polygon
        } else {
          self.is_edge_from_polygon(a, b, morton_optimized)
        };
        // Both insertions are observable in the tessellation and in monitor callbacks.
        tessellation.push(Triangle::new(av, ab, curr, bc, bv, ca));
        tessellation.push(Triangle::new(av, ab, curr, bc, bv, ca));
        // Unlink both vertices involved in the local intersection.
        self.remove_node(node, ca);
        self.remove_node(self.nodes[node].next, ca);
        start_node = b;
        node = start_node;
      }
      node = self.nodes[node].next;
      if node == start_node {
        break;
      }
    }
    node
  }

  /// Attempt to split a polygon and independently triangulate each side.
  fn split_earcut<M: Monitor>(
    &mut self,
    start: NodeId,
    tessellation: &mut Vec<Triangle>,
    morton_optimized: bool,
    monitor: &mut Option<&mut M>,
    depth: usize,
  ) -> Result<bool> {
    // Search for a valid diagonal that divides the polygon into two.
    let mut search_node = start;
    loop {
      let next_node = self.nodes[search_node].next;
      let mut diagonal = self.nodes[next_node].next;
      while diagonal != self.nodes[search_node].previous {
        if self.nodes[search_node].idx != self.nodes[diagonal].idx
          && self.is_valid_diagonal(search_node, diagonal)
        {
          // Split the ring along the valid diagonal.
          let mut split_node = self.split_polygon(
            search_node,
            diagonal,
            self.is_edge_from_polygon(search_node, diagonal, morton_optimized),
          );
          // Filter both rings near the new diagonal before clipping their ears.
          search_node = self.filter_points(search_node, Some(self.nodes[search_node].next));
          split_node = self.filter_points(split_node, Some(self.nodes[split_node].next));
          // Attempt to earcut both of the resulting polygons.
          if morton_optimized {
            self.sort_by_morton_with_reset(search_node);
            self.sort_by_morton_with_reset(split_node);
          }
          self.notify_monitor_split(depth, monitor, search_node, split_node)?;
          self.earcut_linked_list(
            search_node,
            tessellation,
            State::Init,
            morton_optimized,
            monitor,
            depth,
          )?;
          self.earcut_linked_list(
            split_node,
            tessellation,
            State::Init,
            morton_optimized,
            monitor,
            depth,
          )?;
          Self::notify_monitor_split_end(depth, monitor);
          // Both pieces have been triangulated, so stop searching for a diagonal.
          return Ok(true);
        }
        diagonal = self.nodes[diagonal].next;
      }
      search_node = self.nodes[search_node].next;
      if search_node == start {
        break;
      }
    }
    // If there is some area left, we failed.
    Ok(self.signed_area(start, start) == 0.0)
  }

  /// Scans the linked ring for self-intersections, optionally narrowing
  /// candidate pairs by Morton order. Reports proper crossings and collinear
  /// original edges that pass the strict bounding-box overlap checks.
  fn check_intersection(&self, a: NodeId, is_morton: bool) -> Result<()> {
    let mut next = self.nodes[a].next;
    loop {
      let mut inner_next = self.nodes[next].next;
      if is_morton {
        self.morton_check_intersection(next, inner_next)?;
      } else {
        loop {
          self.check_intersection_point(next, inner_next)?;
          inner_next = self.nodes[inner_next].next;
          if inner_next == self.nodes[next].previous {
            break;
          }
        }
      }
      next = self.nodes[next].next;
      if next == self.nodes[a].previous {
        break;
      }
    }
    Ok(())
  }

  /// Uses the Morton range to find possible intersections with other polygon edges.
  fn morton_check_intersection(&self, a: NodeId, b: NodeId) -> Result<()> {
    let av = &self.nodes[a];
    let bv = &self.nodes[av.next];
    // Edge bbox. Flip the sign bits so negative encoded values sort before positive ones.
    let min_tx = av.x.min(bv.x) ^ i32::MIN;
    let min_ty = av.y.min(bv.y) ^ i32::MIN;
    let max_tx = av.x.max(bv.x) ^ i32::MIN;
    let max_ty = av.y.max(bv.y) ^ i32::MIN;
    // Limit intersection checks to the Morton range of the edge's bounding box.
    let min_z = BitUtil::interleave(min_tx, min_ty) as u64;
    let max_z = BitUtil::interleave(max_tx, max_ty) as u64;

    // Scan candidate vertices in both directions along the Morton links.
    let mut p = self.nodes[b].previous_z;
    let mut n = self.nodes[b].next_z;
    while let Some(pi) = p
      && self.nodes[pi].morton >= min_z
      && let Some(ni) = n
      && self.nodes[ni].morton <= max_z
    {
      self.check_intersection_point(pi, a)?;
      p = self.nodes[pi].previous_z;
      self.check_intersection_point(ni, a)?;
      n = self.nodes[ni].next_z;
    }
    // First finish the decreasing z-order, then the increasing z-order.
    while let Some(pi) = p
      && self.nodes[pi].morton >= min_z
    {
      self.check_intersection_point(pi, a)?;
      p = self.nodes[pi].previous_z;
    }
    while let Some(ni) = n
      && self.nodes[ni].morton <= max_z
    {
      self.check_intersection_point(ni, a)?;
      n = self.nodes[ni].next_z;
    }
    Ok(())
  }

  fn check_intersection_point(&self, a: NodeId, b: NodeId) -> Result<()> {
    if a == b {
      return Ok(());
    }
    let a = &self.nodes[a];
    let b = &self.nodes[b];
    let an = &self.nodes[a.next];
    let bn = &self.nodes[b.next];
    if CoreHelper::max_f64(a.get_y(), an.get_y()) <= CoreHelper::min_f64(b.get_y(), bn.get_y())
      || CoreHelper::min_f64(a.get_y(), an.get_y()) >= CoreHelper::max_f64(b.get_y(), bn.get_y())
      || CoreHelper::max_f64(a.get_x(), an.get_x()) <= CoreHelper::min_f64(b.get_x(), bn.get_x())
      || CoreHelper::min_f64(a.get_x(), an.get_x()) >= CoreHelper::max_f64(b.get_x(), bn.get_x())
    {
      return Ok(());
    }

    if GeoUtils::line_crosses_line(
      a.get_x(),
      a.get_y(),
      an.get_x(),
      an.get_y(),
      b.get_x(),
      b.get_y(),
      bn.get_x(),
      bn.get_y(),
    ) {
      // Line AB represented as a1x + b1y = c1.
      let a1 = an.get_y() - a.get_y();
      let b1 = a.get_x() - an.get_x();
      let c1 = a1 * a.get_x() + b1 * a.get_y();
      // Line CD represented as a2x + b2y = c2.
      let a2 = bn.get_y() - b.get_y();
      let b2 = b.get_x() - bn.get_x();
      let c2 = a2 * b.get_x() + b2 * b.get_y();
      let determinant = a1 * b2 - a2 * b1;
      debug_assert!(determinant != 0.0);
      let x = (b2 * c1 - b1 * c2) / determinant;
      let y = (a1 * c2 - a2 * c1) / determinant;
      return Err(LuceneError::illegal_argument(format!(
        "Polygon self-intersection at lat={} lon={}",
        format_java_float(y),
        format_java_float(x)
      )));
    }
    if a.is_next_edge_from_polygon
      && b.is_next_edge_from_polygon
      && GeoUtils::line_overlap_line(
        a.get_x(),
        a.get_y(),
        an.get_x(),
        an.get_y(),
        b.get_x(),
        b.get_y(),
        bn.get_x(),
        bn.get_y(),
      )
    {
      return Err(LuceneError::illegal_argument(format!(
        "Polygon ring self-intersection at lat={} lon={}",
        format_java_float(a.get_y()),
        format_java_float(a.get_x())
      )));
    }
    Ok(())
  }

  /// Finds a segment containing both endpoints and returns its boundary
  /// flag. A segment introduced as an interior diagonal has a clear flag.
  fn is_edge_from_polygon(&self, a: NodeId, b: NodeId, is_morton: bool) -> bool {
    if is_morton {
      return self.is_morton_edge_from_polygon(a, b);
    }
    let mut next = a;
    loop {
      if self.is_point_in_line(next, self.nodes[next].next, a)
        && self.is_point_in_line(next, self.nodes[next].next, b)
      {
        return self.nodes[next].is_next_edge_from_polygon;
      }
      if self.is_point_in_line(next, self.nodes[next].previous, a)
        && self.is_point_in_line(next, self.nodes[next].previous, b)
      {
        return self.nodes[self.nodes[next].previous].is_next_edge_from_polygon;
      }
      next = self.nodes[next].next;
      if next == a {
        break;
      }
    }
    false
  }

  /// Uses the Morton range to find polygon edges overlapping the edge defined by a and b.
  fn is_morton_edge_from_polygon(&self, a: NodeId, b: NodeId) -> bool {
    let av = &self.nodes[a];
    let bv = &self.nodes[b];
    // Edge bbox. Flip the sign bits so negative encoded values sort before positive ones.
    let min_tx = av.x.min(bv.x) ^ i32::MIN;
    let min_ty = av.y.min(bv.y) ^ i32::MIN;
    let max_tx = av.x.max(bv.x) ^ i32::MIN;
    let max_ty = av.y.max(bv.y) ^ i32::MIN;
    // Search the Morton range of this edge for a polygon segment containing both endpoints.
    let min_z = BitUtil::interleave(min_tx, min_ty) as u64;
    let max_z = BitUtil::interleave(max_tx, max_ty) as u64;

    // Scan candidate vertices in both directions along the Morton links.
    let mut p = av.previous_z;
    let mut n = av.next_z;
    while let Some(pi) = p
      && self.nodes[pi].morton >= min_z
      && let Some(ni) = n
      && self.nodes[ni].morton <= max_z
    {
      if self.is_point_in_line(pi, self.nodes[pi].next, a)
        && self.is_point_in_line(pi, self.nodes[pi].next, b)
      {
        return self.nodes[pi].is_next_edge_from_polygon;
      }
      if self.is_point_in_line(pi, self.nodes[pi].previous, a)
        && self.is_point_in_line(pi, self.nodes[pi].previous, b)
      {
        return self.nodes[self.nodes[pi].previous].is_next_edge_from_polygon;
      }
      p = self.nodes[pi].previous_z;
      if self.is_point_in_line(ni, self.nodes[ni].next, a)
        && self.is_point_in_line(ni, self.nodes[ni].next, b)
      {
        return self.nodes[ni].is_next_edge_from_polygon;
      }
      if self.is_point_in_line(ni, self.nodes[ni].previous, a)
        && self.is_point_in_line(ni, self.nodes[ni].previous, b)
      {
        return self.nodes[self.nodes[ni].previous].is_next_edge_from_polygon;
      }
      n = self.nodes[ni].next_z;
    }
    // First finish the decreasing z-order, then the increasing z-order.
    while let Some(pi) = p
      && self.nodes[pi].morton >= min_z
    {
      if self.is_point_in_line(pi, self.nodes[pi].next, a)
        && self.is_point_in_line(pi, self.nodes[pi].next, b)
      {
        return self.nodes[pi].is_next_edge_from_polygon;
      }
      if self.is_point_in_line(pi, self.nodes[pi].previous, a)
        && self.is_point_in_line(pi, self.nodes[pi].previous, b)
      {
        return self.nodes[self.nodes[pi].previous].is_next_edge_from_polygon;
      }
      p = self.nodes[pi].previous_z;
    }
    while let Some(ni) = n
      && self.nodes[ni].morton <= max_z
    {
      if self.is_point_in_line(ni, self.nodes[ni].next, a)
        && self.is_point_in_line(ni, self.nodes[ni].next, b)
      {
        return self.nodes[ni].is_next_edge_from_polygon;
      }
      if self.is_point_in_line(ni, self.nodes[ni].previous, a)
        && self.is_point_in_line(ni, self.nodes[ni].previous, b)
      {
        return self.nodes[self.nodes[ni].previous].is_next_edge_from_polygon;
      }
      n = self.nodes[ni].next_z;
    }
    false
  }

  /// Tests whether the given vertex lies on the segment from `a` to `b`, including its endpoints.
  fn is_point_in_line(&self, a: NodeId, b: NodeId, point: NodeId) -> bool {
    self.is_point_in_line_xy(a, b, self.nodes[point].get_x(), self.nodes[point].get_y())
  }

  /// Returns true if the lon, lat point is collinear with a and b and lies on the segment.
  fn is_point_in_line_xy(&self, a: NodeId, b: NodeId, lon: f64, lat: f64) -> bool {
    let a = &self.nodes[a];
    let b = &self.nodes[b];
    let dxc = lon - a.get_x();
    let dyc = lat - a.get_y();
    let dxl = b.get_x() - a.get_x();
    let dyl = b.get_y() - a.get_y();
    if dxc * dyl - dyc * dxl == 0.0 {
      if dxl.abs() >= dyl.abs() {
        return if dxl > 0.0 {
          a.get_x() <= lon && lon <= b.get_x()
        } else {
          b.get_x() <= lon && lon <= a.get_x()
        };
      } else {
        return if dyl > 0.0 {
          a.get_y() <= lat && lat <= b.get_y()
        } else {
          b.get_y() <= lat && lat <= a.get_y()
        };
      }
    }
    false
  }

  /// Copies both bridge endpoints and reconnects the ring links. Connecting
  /// two rings joins them, while connecting two vertices of one ring splits
  /// it into two. The new nodes retain the original vertex indices.
  fn split_polygon(&mut self, a: NodeId, b: NodeId, edge_from_polygon: bool) -> NodeId {
    let a2 = self.nodes.len();
    self.nodes.push(self.nodes[a]);
    let b2 = self.nodes.len();
    self.nodes.push(self.nodes[b]);
    let an = self.nodes[a].next;
    let bp = self.nodes[b].previous;
    self.nodes[a].next = b;
    self.nodes[a].is_next_edge_from_polygon = edge_from_polygon;
    self.nodes[a].next_z = Some(b);
    self.nodes[b].previous = a;
    self.nodes[b].previous_z = Some(a);
    self.nodes[a2].next = an;
    self.nodes[a2].next_z = Some(an);
    self.nodes[an].previous = a2;
    self.nodes[an].previous_z = Some(a2);
    self.nodes[b2].next = a2;
    self.nodes[b2].is_next_edge_from_polygon = edge_from_polygon;
    self.nodes[b2].next_z = Some(a2);
    self.nodes[a2].previous = b2;
    self.nodes[a2].previous_z = Some(b2);
    self.nodes[bp].next = b2;
    self.nodes[bp].next_z = Some(b2);
    b2
  }

  /// Determines whether a diagonal between two nodes lies within the polygon.
  fn is_valid_diagonal(&self, a: NodeId, b: NodeId) -> bool {
    let av = &self.nodes[a];
    let bv = &self.nodes[b];
    if self.nodes[av.next].idx == bv.idx
      || self.nodes[av.previous].idx == bv.idx
      // Check that the next edges are locally visible.
      || !self.is_locally_inside(av.previous, b)
      || !self.is_locally_inside(bv.next, a)
      // Check winding on both sides.
      || !self.is_cw_polygon(a, b)
      || !self.is_cw_polygon(b, a)
    {
      return false;
    }
    if self.is_vertex_equals(a, b) {
      return true;
    }
    self.is_locally_inside(a, b)
      && self.is_locally_inside(b, a)
      && self.middle_insert(a, av.get_x(), av.get_y(), bv.get_x(), bv.get_y())
      // Make sure we don't introduce collinear lines.
      && area(
        self.nodes[av.previous].get_x(),
        self.nodes[av.previous].get_y(),
        av.get_x(),
        av.get_y(),
        bv.get_x(),
        bv.get_y(),
      ) != 0.0
      && area(
        av.get_x(),
        av.get_y(),
        bv.get_x(),
        bv.get_y(),
        self.nodes[bv.next].get_x(),
        self.nodes[bv.next].get_y(),
      ) != 0.0
      && area(
        self.nodes[av.next].get_x(),
        self.nodes[av.next].get_y(),
        av.get_x(),
        av.get_y(),
        bv.get_x(),
        bv.get_y(),
      ) != 0.0
      && area(
        av.get_x(),
        av.get_y(),
        bv.get_x(),
        bv.get_y(),
        self.nodes[bv.previous].get_x(),
        self.nodes[bv.previous].get_y(),
      ) != 0.0
      // This call is expensive so do it last.
      && !self.is_intersecting_polygon(a, av.get_x(), av.get_y(), bv.get_x(), bv.get_y())
  }

  /// Determines whether the polygon from the start node to the end node runs clockwise.
  fn is_cw_polygon(&self, start: NodeId, end: NodeId) -> bool {
    // The ring must wind clockwise for this test.
    self.signed_area(start, end) < 0.0
  }

  /// Determine the signed area between node start and node end.
  fn signed_area(&self, start: NodeId, end: NodeId) -> f64 {
    let mut next = start;
    let mut winding_sum = 0.0;
    loop {
      let node = &self.nodes[next];
      // Accumulate signed triangle areas about the endpoint to determine the winding.
      winding_sum += area(
        node.get_x(),
        node.get_y(),
        self.nodes[node.next].get_x(),
        self.nodes[node.next].get_y(),
        self.nodes[end].get_x(),
        self.nodes[end].get_y(),
      );
      next = node.next;
      if self.nodes[next].next == end {
        break;
      }
    }
    winding_sum
  }

  fn is_locally_inside(&self, a: NodeId, b: NodeId) -> bool {
    let a = &self.nodes[a];
    let b = &self.nodes[b];
    let prev = &self.nodes[a.previous];
    let next = &self.nodes[a.next];
    let signed_area = area(
      prev.get_x(),
      prev.get_y(),
      a.get_x(),
      a.get_y(),
      next.get_x(),
      next.get_y(),
    );
    if signed_area == 0.0 {
      // A collinear corner fails this local visibility test.
      false
    } else if signed_area < 0.0 {
      // If a is clockwise.
      area(
        a.get_x(),
        a.get_y(),
        b.get_x(),
        b.get_y(),
        next.get_x(),
        next.get_y(),
      ) >= 0.0
        && area(
          a.get_x(),
          a.get_y(),
          prev.get_x(),
          prev.get_y(),
          b.get_x(),
          b.get_y(),
        ) >= 0.0
    } else {
      // Counterclockwise.
      area(
        a.get_x(),
        a.get_y(),
        b.get_x(),
        b.get_y(),
        prev.get_x(),
        prev.get_y(),
      ) < 0.0
        || area(
          a.get_x(),
          a.get_y(),
          next.get_x(),
          next.get_y(),
          b.get_x(),
          b.get_y(),
        ) < 0.0
    }
  }

  /// Determine whether the midpoint of a polygon diagonal is contained within the polygon.
  fn middle_insert(&self, start: NodeId, x0: f64, y0: f64, x1: f64, y1: f64) -> bool {
    let mut node = start;
    let mut is_inside = false;
    let dx = (x0 + x1) / 2.0;
    let dy = (y0 + y1) / 2.0;
    loop {
      let n = &self.nodes[node];
      let next = &self.nodes[n.next];
      if (n.get_y() > dy) != (next.get_y() > dy)
        && dx
          < (next.get_x() - n.get_x()) * (dy - n.get_y()) / (next.get_y() - n.get_y()) + n.get_x()
      {
        is_inside = !is_inside;
      }
      node = n.next;
      if node == start {
        break;
      }
    }
    is_inside
  }

  /// Determines if the diagonal of a polygon intersects any polygon elements.
  fn is_intersecting_polygon(&self, start: NodeId, x0: f64, y0: f64, x1: f64, y1: f64) -> bool {
    let mut node = start;
    loop {
      let n = &self.nodes[node];
      let next = &self.nodes[n.next];
      if !self.is_vertex_equals_xy(node, x0, y0)
        && !self.is_vertex_equals_xy(node, x1, y1)
        && Self::lines_intersect(
          n.get_x(),
          n.get_y(),
          next.get_x(),
          next.get_y(),
          x0,
          y0,
          x1,
          y1,
        )
      {
        return true;
      }
      node = n.next;
      if node == start {
        break;
      }
    }
    false
  }

  /// Checks whether the two endpoints of each segment lie on different
  /// sides of the other line using `area > 0`. Zero and negative areas
  /// fall on the same side of this test.
  #[allow(clippy::too_many_arguments)]
  pub fn lines_intersect(
    ax0: f64,
    ay0: f64,
    ax1: f64,
    ay1: f64,
    bx0: f64,
    by0: f64,
    bx1: f64,
    by1: f64,
  ) -> bool {
    (area(ax0, ay0, ax1, ay1, bx0, by0) > 0.0) != (area(ax0, ay0, ax1, ay1, bx1, by1) > 0.0)
      && (area(bx0, by0, bx1, by1, ax0, ay0) > 0.0) != (area(bx0, by0, bx1, by1, ax1, ay1) > 0.0)
  }

  /// Rebuild the Z links from the split polygon before sorting.
  fn sort_by_morton_with_reset(&mut self, start: NodeId) {
    let mut next = start;
    loop {
      let node = &mut self.nodes[next];
      node.previous_z = Some(node.previous);
      node.next_z = Some(node.next);
      next = node.next;
      if next == start {
        break;
      }
    }
    self.sort_by_morton(start);
  }

  /// Links the polygon nodes in Morton (Z-order) sequence.
  fn sort_by_morton(&mut self, start: NodeId) {
    let last = expect_invariant!(
      self.nodes[start].previous_z,
      "the unsorted Z links form a ring"
    );
    // Open the circular Z links into a list before sorting by Morton code. Leave the polygon
    // links intact.
    self.nodes[last].next_z = None;
    self.nodes[start].previous_z = None;
    self.tatham_sort(Some(start));
  }

  /// Simon Tatham's doubly-linked list O(n log n) mergesort.
  /// See <http://www.chiark.greenend.org.uk/~sgtatham/algorithms/listsort.html>.
  fn tatham_sort(&mut self, mut list: Option<NodeId>) {
    let mut in_size = 1;
    if list.is_none() {
      return;
    }
    loop {
      let mut p = list;
      list = None;
      let mut tail: Option<NodeId> = None;
      // Count the number of merges in this pass.
      let mut num_merges = 0;
      while p.is_some() {
        num_merges += 1;
        // Step in_size places along from p.
        let mut q = p;
        let mut p_size = 0;
        while p_size < in_size
          && let Some(qi) = q
        {
          p_size += 1;
          q = self.nodes[qi].next_z;
        }
        // If q hasn't fallen off the end, we have two lists to merge.
        let mut q_size = in_size;
        while p_size > 0 || (q_size > 0 && q.is_some()) {
          let p_head = || expect_invariant!(p, "a nonempty first run has a head");
          let e;
          if p_size != 0
            && (q_size == 0
              || q.is_none_or(|qi| self.nodes[p_head()].morton <= self.nodes[qi].morton))
          {
            e = p_head();
            p = self.nodes[e].next_z;
            p_size -= 1;
          } else {
            e = expect_invariant!(q, "the second run is nonempty when the first is exhausted");
            q = self.nodes[e].next_z;
            q_size -= 1;
          }
          if let Some(t) = tail {
            self.nodes[t].next_z = Some(e);
          } else {
            list = Some(e);
          }
          // Maintain reverse pointers.
          self.nodes[e].previous_z = tail;
          tail = Some(e);
        }
        // Both runs have advanced by up to in_size nodes. Start the next merge at q.
        p = q;
      }
      let last = expect_invariant!(tail, "a nonempty ring produces at least one merge");
      self.nodes[last].next_z = None;
      in_size *= 2;
      if num_merges <= 1 {
        break;
      }
    }
  }

  /// Eliminate collinear or duplicate points from the doubly linked list.
  fn filter_points(&mut self, start: NodeId, end: Option<NodeId>) -> NodeId {
    let mut end = end.unwrap_or(start);
    let mut node = start;
    loop {
      let next_node = self.nodes[node].next;
      let prev_node = self.nodes[node].previous;
      let prev = &self.nodes[prev_node];
      let curr = &self.nodes[node];
      let next = &self.nodes[next_node];
      // Filter duplicates, edges that return to their start, and collinear edges
      // with equal boundary flags or whose second edge returns over the first.
      if self.is_vertex_equals(node, next_node)
        || self.is_vertex_equals(prev_node, next_node)
        || ((prev.is_next_edge_from_polygon == curr.is_next_edge_from_polygon
          || self.is_point_in_line_xy(prev_node, node, next.get_x(), next.get_y()))
          && area(
            prev.get_x(),
            prev.get_y(),
            curr.get_x(),
            curr.get_y(),
            next.get_x(),
            next.get_y(),
          ) == 0.0)
      {
        // Remove the redundant node and retain the preceding edge's boundary flag.
        self.remove_node(node, prev.is_next_edge_from_polygon);
        end = prev_node;
        node = end;
        if node == next_node {
          break;
        }
        continue;
      }
      node = next_node;
      if node == end {
        break;
      }
    }
    end
  }

  /// Creates a node and optionally links it with a previous node in a circular doubly-linked list.
  fn insert_node(
    &mut self,
    x: &[f64],
    y: &[f64],
    index: usize,
    vertex_index: usize,
    last_node: Option<NodeId>,
    is_geo: bool,
  ) -> Result<NodeId> {
    let node = self.nodes.len();
    let mut value = Node::new(x, y, index, vertex_index, is_geo, node)?;
    match last_node {
      None => {
        // The first node already links to itself in the ring. Initialize its Z-order links too.
        value.previous_z = Some(node);
        value.next_z = Some(node);
      },
      Some(last) => {
        let next = self.nodes[last].next;
        value.next = next;
        value.next_z = Some(next);
        value.previous = last;
        value.previous_z = Some(last);
        self.nodes[next].previous = node;
        let next_z = expect_invariant!(
          self.nodes[last].next_z,
          "Z links are circular while building a ring"
        );
        self.nodes[next_z].previous_z = Some(node);
        self.nodes[last].next = node;
        self.nodes[last].next_z = Some(node);
      },
    }
    self.nodes.push(value);
    Ok(node)
  }

  /// Bypasses the node in polygon and Morton order. Assigns the replacement
  /// edge flag to the predecessor. The removed node retains its own links.
  fn remove_node(&mut self, node: NodeId, edge_from_polygon: bool) {
    let n = self.nodes[node];
    self.nodes[n.next].previous = n.previous;
    self.nodes[n.previous].next = n.next;
    self.nodes[n.previous].is_next_edge_from_polygon = edge_from_polygon;
    if let Some(prev_z) = n.previous_z {
      self.nodes[prev_z].next_z = n.next_z;
    }
    if let Some(next_z) = n.next_z {
      self.nodes[next_z].previous_z = n.previous_z;
    }
  }

  /// Tests for exact equality of the two vertices' X and Y coordinates.
  fn is_vertex_equals(&self, a: NodeId, b: NodeId) -> bool {
    self.is_vertex_equals_xy(a, self.nodes[b].get_x(), self.nodes[b].get_y())
  }

  fn is_vertex_equals_xy(&self, a: NodeId, x: f64, y: f64) -> bool {
    self.nodes[a].get_x() == x && self.nodes[a].get_y() == y
  }
}

/// Returns the negated two-dimensional cross product. For an ear candidate
/// a negative value denotes a convex corner, zero a collinear corner and
/// a positive value a reflex corner.
fn area(a_x: f64, a_y: f64, b_x: f64, b_y: f64, c_x: f64, c_y: f64) -> f64 {
  (b_y - a_y) * (c_x - b_x) - (b_x - a_x) * (c_y - b_y)
}

/// Tests all three half-planes of a candidate ear, including its edges.
#[allow(clippy::too_many_arguments)]
fn point_in_ear(x: f64, y: f64, ax: f64, ay: f64, bx: f64, by: f64, cx: f64, cy: f64) -> bool {
  (cx - x) * (ay - y) - (ax - x) * (cy - y) >= 0.0
    && (ax - x) * (by - y) - (bx - x) * (ay - y) >= 0.0
    && (bx - x) * (cy - y) - (cx - x) * (by - y) >= 0.0
}

pub const MONITOR_FAILED: &str = "FAILED";
pub const MONITOR_COMPLETED: &str = "COMPLETED";

/// Implementations of this trait will receive calls with internal data at each
/// step of the triangulation algorithm.
///
/// This is useful for debugging complex cases, as well as gaining insight into
/// the way the algorithm works. Data provided includes a status string
/// containing the current mode, list of points representing the current
/// linked-list of internal nodes used for triangulation, and a list of triangles
/// so far created by the algorithm. The slices are borrowed for the duration of each
/// callback. Copy their contents to retain a snapshot.
pub trait Monitor {
  /// Receives the current ring and accumulated triangles before an ear
  /// test. Completion and empty-result failure notifications omit the ring.
  fn current_state(&mut self, status: &str, points: Option<&[Point]>, tessellation: &[Triangle]);

  /// Receives both filtered rings before recursive triangulation begins.
  fn start_split(&mut self, status: &str, left_polygon: &[Point], right_polygon: &[Point]);

  /// Called after both subrings have been triangulated successfully.
  fn end_split(&mut self, status: &str);
}

// Supplies the concrete type for None in the two unmonitored entry points.
struct NoMonitor;

impl Monitor for NoMonitor {
  fn current_state(&mut self, _: &str, _: Option<&[Point]>, _: &[Triangle]) {}

  fn start_split(&mut self, _: &str, _: &[Point], _: &[Point]) {}

  fn end_split(&mut self, _: &str) {}
}

impl Tessellator {
  fn get_points(&self, start: NodeId) -> Result<Vec<Point>> {
    let mut node = start;
    let mut points = Vec::new();
    loop {
      points.push(Point::new(
        self.nodes[node].get_y(),
        self.nodes[node].get_x(),
      )?);
      node = self.nodes[node].next;
      if node == start {
        break;
      }
    }
    Ok(points)
  }

  fn notify_monitor_split<M: Monitor>(
    &self,
    depth: usize,
    monitor: &mut Option<&mut M>,
    search_node: NodeId,
    diagonal_node: NodeId,
  ) -> Result<()> {
    if let Some(monitor) = monitor {
      monitor.start_split(
        &format!("SPLIT[{depth}]"),
        &self.get_points(search_node)?,
        &self.get_points(diagonal_node)?,
      );
    }
    Ok(())
  }

  fn notify_monitor_split_end<M: Monitor>(depth: usize, monitor: &mut Option<&mut M>) {
    if let Some(monitor) = monitor {
      monitor.end_split(&format!("SPLIT[{depth}]"));
    }
  }

  fn notify_monitor<M: Monitor>(
    &self,
    state: State,
    depth: usize,
    monitor: &mut Option<&mut M>,
    start: NodeId,
    tessellation: &[Triangle],
  ) -> Result<()> {
    if monitor.is_some() {
      let name = state.as_str();
      let status = if depth == 0 {
        name
      } else {
        &format!("{name}[{depth}]")
      };
      self.notify_monitor_status(status, monitor, Some(start), tessellation)?;
    }
    Ok(())
  }

  fn notify_monitor_status<M: Monitor>(
    &self,
    status: &str,
    monitor: &mut Option<&mut M>,
    start: Option<NodeId>,
    tessellation: &[Triangle],
  ) -> Result<()> {
    if let Some(monitor) = monitor {
      match start {
        None => monitor.current_state(status, None, tessellation),
        Some(start) => monitor.current_state(status, Some(&self.get_points(start)?), tessellation),
      }
    }
    Ok(())
  }
}

/// A node in the circular doubly linked list of polygon coordinates.
#[derive(Clone, Copy)]
struct Node {
  // Copies made by split_polygon retain the original vertex's index.
  idx: usize,
  // Preserve the original coordinates for geometric tests.
  raw_x: f64,
  raw_y: f64,
  // Encoded coordinates supply the interleaved bits for Morton ordering.
  x: i32,
  y: i32,
  morton: u64,
  // Previous and next nodes in polygon order.
  previous: NodeId,
  next: NodeId,
  // These links follow Morton order independently of the polygon ring.
  previous_z: Option<NodeId>,
  next_z: Option<NodeId>,
  // Distinguish a boundary edge from a diagonal introduced during triangulation.
  is_next_edge_from_polygon: bool,
}

impl Node {
  fn new(
    x: &[f64],
    y: &[f64],
    index: usize,
    vertex_index: usize,
    is_geo: bool,
    id: NodeId,
  ) -> Result<Self> {
    // Copy the two coordinates so nodes need not borrow temporary XY conversion buffers.
    let raw_y = y[vertex_index];
    // Casting to float is safe as non-geo values were originally represented as floats.
    let y = if is_geo {
      GeoEncodingUtils::encode_latitude(raw_y)?
    } else {
      XYEncodingUtils::encode(raw_y as f32)?
    };
    let raw_x = x[vertex_index];
    let x = if is_geo {
      GeoEncodingUtils::encode_longitude(raw_x)?
    } else {
      XYEncodingUtils::encode(raw_x as f32)?
    };
    let morton = BitUtil::interleave(x ^ i32::MIN, y ^ i32::MIN) as u64;
    Ok(Self {
      idx: index,
      raw_x,
      raw_y,
      x,
      y,
      morton,
      previous: id,
      next: id,
      previous_z: None,
      next_z: None,
      is_next_edge_from_polygon: true,
    })
  }
  fn get_x(&self) -> f64 {
    self.raw_x
  }
  fn get_y(&self) -> f64 {
    self.raw_y
  }

  // Resolve both neighboring node IDs to their original vertex indices for diagnostics.
  fn format_links(&self, nodes: &[Node]) -> String {
    format!(
      "{} <- {} -> {}",
      nodes[self.previous].idx, self.idx, nodes[self.next].idx
    )
  }
}

// The output mesh owns only vertex data. Its lifetime is independent of the node links.
#[derive(Debug, Clone, Copy)]
struct Vertex {
  x: i32,
  y: i32,
  raw_x: f64,
  raw_y: f64,
}

impl From<&Node> for Vertex {
  fn from(node: &Node) -> Self {
    Self {
      x: node.x,
      y: node.y,
      raw_x: node.get_x(),
      raw_y: node.get_y(),
    }
  }
}

/// Triangle in the tessellated mesh.
#[derive(Debug, Clone)]
pub struct Triangle {
  vertex: [Vertex; 3],
  edge_from_polygon: [bool; 3],
}

impl Triangle {
  fn new(
    a: &Node,
    is_ab_from_polygon: bool,
    b: &Node,
    is_bc_from_polygon: bool,
    c: &Node,
    is_ca_from_polygon: bool,
  ) -> Self {
    Self {
      vertex: [a.into(), b.into(), c.into()],
      edge_from_polygon: [is_ab_from_polygon, is_bc_from_polygon, is_ca_from_polygon],
    }
  }

  /// Returns the encoded x coordinate for vertex 0, 1 or 2.
  pub fn get_encoded_x(&self, vertex: usize) -> i32 {
    self.vertex[vertex].x
  }

  /// Returns the encoded y coordinate for vertex 0, 1 or 2.
  pub fn get_encoded_y(&self, vertex: usize) -> i32 {
    self.vertex[vertex].y
  }

  /// Returns the original y coordinate for vertex 0, 1 or 2.
  pub fn get_y(&self, vertex: usize) -> f64 {
    self.vertex[vertex].raw_y
  }

  /// Returns the original x coordinate for vertex 0, 1 or 2.
  pub fn get_x(&self, vertex: usize) -> f64 {
    self.vertex[vertex].raw_x
  }

  /// Returns whether the edge starting at vertex 0, 1 or 2 belongs to the
  /// original polygon. The corresponding edges are AB, BC and CA.
  pub fn is_edge_from_polygon(&self, start_vertex: usize) -> bool {
    self.edge_from_polygon[start_vertex]
  }
}

impl std::fmt::Display for Triangle {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "{}, {} [{}] {}, {} [{}] {}, {} [{}]",
      self.vertex[0].x,
      self.vertex[0].y,
      self.edge_from_polygon[0],
      self.vertex[1].x,
      self.vertex[1].y,
      self.edge_from_polygon[1],
      self.vertex[2].x,
      self.vertex[2].y,
      self.edge_from_polygon[2]
    )
  }
}
