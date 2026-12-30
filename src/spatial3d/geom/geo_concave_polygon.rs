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
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::spatial3d::geom::base_planet_object::BasePlanetObject;
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::bounds::Bounds;
use crate::spatial3d::geom::distance_style::DistanceStyle;
use crate::spatial3d::geom::geo_area::GeoArea;
use crate::spatial3d::geom::geo_area_shape::GeoAreaShape;
use crate::spatial3d::geom::geo_base_area_shape::{self, GeoBaseAreaShape};
use crate::spatial3d::geom::geo_base_bounds::GeoBaseBounds;
use crate::spatial3d::geom::geo_base_composite_shape::CompositeMember;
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
  SerializableObject, read_bit_set, read_point_array, read_polygon_array, write_bit_set,
  write_point_array, write_polygon_array,
};
use crate::spatial3d::geom::sided_plane::SidedPlane;
use crate::spatial3d::geom::standard_objects::GeoPolygonEnum;
use crate::spatial3d::geom::vector::Vector;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::sync::Arc;

/// A concave polygon, possibly containing holes.
#[derive(Clone, Debug)]
pub struct GeoConcavePolygon {
  base: BasePlanetObject,
  /// Points on the outer ring in traversal order.
  points: Vec<GeoPoint>,
  /// Hidden edges between adjacent tiles, indexed by their starting vertex.
  is_internal_edges: Vec<bool>,
  /// All tiles of a ring can share the same holes. Each one accepts the
  /// part of the surface outside its excluded region.
  holes: Option<Arc<[GeoPolygonEnum]>>,
  /// Oriented planes through each edge and the center of the planet.
  edges: Vec<SidedPlane>,
  /// Planes cutting off each arc at its starting vertex.
  start_bounds: Vec<SidedPlane>,
  /// Planes cutting off each arc at its ending vertex.
  end_bounds: Vec<SidedPlane>,
  /// Reversed planes bounding the complementary convex region.
  inverted_edges: Vec<SidedPlane>,
  /// Outer and hole samples, or None when the first outer vertex suffices.
  edge_points: Option<Box<[GeoPoint]>>,
  /// Previous non-coplanar edge for each bounding plane.
  prev_brother_map: HashMap<[i64; 5], usize>,
  /// Next non-coplanar edge for each bounding plane.
  next_brother_map: HashMap<[i64; 5], usize>,
}

/// Collects the outer ring until [`GeoConcavePolygonBuilder::done`] closes it.
#[derive(Debug)]
pub struct GeoConcavePolygonBuilder {
  base: BasePlanetObject,
  points: Vec<GeoPoint>,
  is_internal_edges: Vec<bool>,
  holes: Option<Arc<[GeoPolygonEnum]>>,
}

impl GeoConcavePolygon {
  /// Constructs a complete polygon through the vertices in order, closing the last edge automatically.
  pub fn new(planet_model: Arc<PlanetModel>, point_list: Vec<GeoPoint>) -> Result<Self> {
    Self::with_holes(planet_model, point_list, None)
  }

  /// Constructs a polygon with optional holes. Each hole must exclude its interior.
  pub fn with_holes(
    planet_model: Arc<PlanetModel>,
    point_list: Vec<GeoPoint>,
    holes: Option<Vec<GeoPolygonEnum>>,
  ) -> Result<Self> {
    Self::with_holes_and_internal_edges(planet_model, point_list, holes, Vec::new(), false)
  }

  /// Marks edges shared with other tiles, including the closing edge when requested.
  pub fn with_internal_edges(
    planet_model: Arc<PlanetModel>,
    point_list: Vec<GeoPoint>,
    internal_edges: Vec<bool>,
    return_edge_internal: bool,
  ) -> Result<Self> {
    Self::with_holes_and_internal_edges(
      planet_model,
      point_list,
      None,
      internal_edges,
      return_edge_internal,
    )
  }

  /// Builds a tile with holes and flags for the edges internal to the tiled polygon.
  pub fn with_holes_and_internal_edges(
    planet_model: Arc<PlanetModel>,
    point_list: Vec<GeoPoint>,
    holes: Option<Vec<GeoPolygonEnum>>,
    internal_edges: Vec<bool>,
    return_edge_internal: bool,
  ) -> Result<Self> {
    Self::with_shared_holes_and_internal_edges(
      planet_model,
      point_list,
      holes.filter(|h| !h.is_empty()).map(Arc::from),
      internal_edges,
      return_edge_internal,
    )
  }

  /// The tiler shares the same ring of holes across all the pieces it constructs.
  pub(super) fn with_shared_holes_and_internal_edges(
    planet_model: Arc<PlanetModel>,
    point_list: Vec<GeoPoint>,
    holes: Option<Arc<[GeoPolygonEnum]>>,
    internal_edges: Vec<bool>,
    return_edge_internal: bool,
  ) -> Result<Self> {
    GeoConcavePolygonBuilder {
      base: BasePlanetObject::new(planet_model),
      points: point_list,
      holes: holes.filter(|h| !h.is_empty()),
      is_internal_edges: internal_edges,
    }
    .done(return_edge_internal)
  }

  /// Begins a ring at the given latitude and longitude, in radians.
  pub fn from_start(
    planet_model: Arc<PlanetModel>,
    start_latitude: f64,
    start_longitude: f64,
  ) -> Result<GeoConcavePolygonBuilder> {
    Self::from_start_with_holes(planet_model, start_latitude, start_longitude, None)
  }

  /// Begins a ring with holes. Append vertices with [`GeoConcavePolygonBuilder::add_point`]
  /// and finish with [`GeoConcavePolygonBuilder::done`].
  pub fn from_start_with_holes(
    planet_model: Arc<PlanetModel>,
    start_latitude: f64,
    start_longitude: f64,
    holes: Option<Vec<GeoPolygonEnum>>,
  ) -> Result<GeoConcavePolygonBuilder> {
    let mut builder = GeoConcavePolygonBuilder {
      base: BasePlanetObject::new(planet_model),
      points: Vec::new(),
      is_internal_edges: Vec::new(),
      holes: holes.filter(|h| !h.is_empty()).map(Arc::from),
    };
    builder.points.push(GeoPoint::new(
      &builder.base.planet_model,
      start_latitude,
      start_longitude,
    )?);
    Ok(builder)
  }
}

impl GeoConcavePolygonBuilder {
  /// Appends a vertex in radians. The flag applies to the edge leading to this new point.
  pub fn add_point(&mut self, latitude: f64, longitude: f64, is_internal_edge: bool) -> Result<()> {
    if is_internal_edge {
      self.is_internal_edges.resize(self.points.len(), false);
      self.is_internal_edges[self.points.len() - 1] = true;
    }
    self
      .points
      .push(GeoPoint::new(&self.base.planet_model, latitude, longitude)?);
    Ok(())
  }

  /// Closes the ring and builds the oriented edge planes and their endpoint bounds.
  /// Consumes the builder even if the ring has too few points or invalid edges.
  pub fn done(mut self, is_internal_return_edge: bool) -> Result<GeoConcavePolygon> {
    // If fewer than 3 points, can't do it.
    if self.points.len() < 3 {
      return Err(LuceneError::illegal_argument(
        "Polygon needs at least three points.",
      ));
    }
    if is_internal_return_edge {
      if self.is_internal_edges.len() < self.points.len() {
        self.is_internal_edges.resize(self.points.len(), false);
      }
      self.is_internal_edges[self.points.len() - 1] = true;
    }

    // Time to construct the planes. If the polygon is truly concave then any adjacent point
    // to a segment can provide an exterior measurement. Note: We build the true planes
    // here and use the logic to return what *isn't* inside all of them.
    let point_count = self.points.len();
    let mut polygon = GeoConcavePolygon {
      base: self.base,
      points: self.points,
      is_internal_edges: self.is_internal_edges,
      holes: self.holes,
      edges: Vec::with_capacity(point_count),
      start_bounds: Vec::with_capacity(point_count),
      end_bounds: Vec::with_capacity(point_count),
      inverted_edges: Vec::with_capacity(point_count),
      edge_points: None,
      prev_brother_map: HashMap::new(),
      next_brother_map: HashMap::new(),
    };
    for i in 0..point_count {
      let start = &polygon.points[i];
      let end = &polygon.points[polygon.legal_index(i as isize + 1)];
      // We have to find the next point that is not on the plane between start and end.
      // If there is no such point, it's an error.
      let plane_to_find = Plane::from_points(start, end)?;
      let mut end_point_index = None;
      for j in 0..point_count {
        let index = polygon.legal_index((j + i + 2) as isize);
        if !plane_to_find.evaluate_is_zero(&polygon.points[index]) {
          end_point_index = Some(index);
          break;
        }
      }
      let Some(end_point_index) = end_point_index else {
        return Err(LuceneError::illegal_argument(
          "Polygon points are all coplanar",
        ));
      };
      let check = &polygon.points[end_point_index];
      let sp = SidedPlane::with_side(check, false, start, end)?;
      polygon.edges.push(sp);
      polygon
        .start_bounds
        .push(SidedPlane::construct_sided_plane_from_one_point(
          end, &sp, start,
        )?);
      polygon
        .end_bounds
        .push(SidedPlane::construct_sided_plane_from_one_point(
          start, &sp, end,
        )?);
      polygon
        .inverted_edges
        .push(SidedPlane::reversed(&polygon.edges[i]));
    }

    // Bound each inverted edge by its nearest distinct neighbors. Skip coplanar
    // runs in both directions and reject a ring with no distinct plane.
    polygon.prev_brother_map.reserve(polygon.edges.len());
    polygon.next_brother_map.reserve(polygon.edges.len());
    for edge_index in 0..polygon.edges.len() {
      let inverted_edge = &polygon.inverted_edges[edge_index];
      let mut bound1_index = polygon.legal_index(edge_index as isize + 1);
      while polygon.inverted_edges[bound1_index].is_numerically_identical(inverted_edge) {
        if bound1_index == edge_index {
          return Err(LuceneError::illegal_argument(format!(
            "Constructed planes are all coplanar: {}",
            PointList(&polygon.points)
          )));
        }
        bound1_index = polygon.legal_index(bound1_index as isize + 1);
      }
      // Walk backward to locate the other bounding plane.
      let mut bound2_index = polygon.legal_index(edge_index as isize - 1);
      while polygon.inverted_edges[bound2_index].is_numerically_identical(inverted_edge) {
        if bound2_index == edge_index {
          return Err(LuceneError::illegal_argument(format!(
            "Constructed planes are all coplanar: {}",
            PointList(&polygon.points)
          )));
        }
        bound2_index = polygon.legal_index(bound2_index as isize - 1);
      }

      // All intermediate vertices must lie inside both bounds. A side spanning
      // more than half a turn cannot be represented by this pair of planes.
      let mut starting_index = bound2_index;
      loop {
        starting_index = polygon.legal_index(starting_index as isize + 1);
        if starting_index == bound1_index {
          break;
        }
        let interior_point = &polygon.points[starting_index];
        if !polygon.inverted_edges[bound1_index].is_within_vector(interior_point)?
          || !polygon.inverted_edges[bound2_index].is_within_vector(interior_point)?
        {
          return Err(LuceneError::illegal_argument(
            "Concave polygon has a side that is more than 180 degrees",
          ));
        }
      }
      // Save both neighbor indices for intersection and bounds calculations.
      polygon
        .next_brother_map
        .insert(plane_key(inverted_edge), bound1_index);
      polygon
        .prev_brother_map
        .insert(plane_key(inverted_edge), bound2_index);
    }

    // The outer ring contributes its first vertex. Borrow that point directly unless
    // samples from holes must follow it in a single contiguous slice.
    if let Some(holes) = polygon.holes.as_deref() {
      let mut edge_point_count = 1;
      for hole in holes {
        edge_point_count += hole.get_edge_points().len();
      }
      if edge_point_count > 1 {
        let mut edge_points = Vec::with_capacity(edge_point_count);
        edge_points.push(polygon.points[0].clone());
        for hole in holes {
          match hole.get_edge_points() {
            Cow::Borrowed(points) => edge_points.extend_from_slice(points),
            Cow::Owned(points) => edge_points.extend(points),
          }
        }
        polygon.edge_points = Some(edge_points.into_boxed_slice());
      }
    }
    if polygon.is_within_holes(&polygon.points[0])? {
      return Err(LuceneError::illegal_argument(
        "Polygon edge intersects a polygon hole; not allowed",
      ));
    }
    Ok(polygon)
  }
}

impl GeoConcavePolygon {
  /// A hole excludes this point if the corresponding polygon rejects it.
  fn is_within_holes(&self, point: &GeoPoint) -> Result<bool> {
    if let Some(holes) = self.holes.as_deref() {
      for hole in holes {
        if !hole.is_within_vector(point)? {
          return Ok(true);
        }
      }
    }
    Ok(false)
  }

  /// Wraps either end of the vertex list to traverse the ring cyclically.
  fn legal_index(&self, mut index: isize) -> usize {
    while index >= self.points.len() as isize {
      index -= self.points.len() as isize;
    }
    while index < 0 {
      index += self.points.len() as isize;
    }
    index as usize
  }

  /// Reads the outer ring, hole polygons and internal edge bits, then reconstructs the bounds.
  pub fn read<R: Read + ?Sized>(planet_model: Arc<PlanetModel>, input: &mut R) -> Result<Self> {
    let points = read_point_array(&planet_model, input)?;
    let holes = read_polygon_array(planet_model.clone(), input)?;
    let holes = if holes.is_empty() {
      None
    } else {
      Some(Arc::from(holes))
    };
    let is_internal_edges = read_bit_set(input)?;
    let last = points
      .len()
      .checked_sub(1)
      .ok_or_else(|| LuceneError::illegal_argument("bitIndex < 0: -1"))?;
    let is_internal_return_edge = is_internal_edges.get(last).copied().unwrap_or(false);
    Self::with_shared_holes_and_internal_edges(
      planet_model,
      points,
      holes,
      is_internal_edges,
      is_internal_return_edge,
    )
  }

  /// Returns the ring and edge flags so the tiler can reuse them after testing a tile without holes.
  pub(super) fn into_parts(self) -> (Vec<GeoPoint>, Vec<bool>) {
    (self.points, self.is_internal_edges)
  }
}

impl SerializableObject for GeoConcavePolygon {
  /// Writes the ring, holes and internal edge flags in construction order.
  fn write<W: Write + ?Sized>(&self, out: &mut W) -> Result<()> {
    write_point_array(out, &self.points)?;
    write_polygon_array(out, self.holes.as_deref().unwrap_or_default())?;
    write_bit_set(out, &self.is_internal_edges)
  }
}

impl PlanetObject for GeoConcavePolygon {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoBounds for GeoConcavePolygon {}
impl GeoBaseBounds for GeoConcavePolygon {}
impl GeoBaseShape for GeoConcavePolygon {}
impl GeoMembershipShape for GeoConcavePolygon {}
impl GeoBaseAreaShape for GeoConcavePolygon {}
impl GeoPolygon for GeoConcavePolygon {}
impl GeoBasePolygon for GeoConcavePolygon {}

impl Membership for GeoConcavePolygon {
  /// First test the outer ring, then require every hole to accept the point.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    if !self.local_is_within_xyz(x, y, z)? {
      return Ok(false);
    }
    if let Some(holes) = self.holes.as_deref() {
      for polygon in holes {
        if !polygon.is_within(x, y, z)? {
          return Ok(false);
        }
      }
    }
    Ok(true)
  }
}

impl GeoConcavePolygon {
  /// Tests just the outer ring, as required for bounds that must include holes.
  fn local_is_within(&self, v: &Vector) -> Result<bool> {
    self.local_is_within_xyz(v.x, v.y, v.z)
  }
  /// Any one of the oriented edge planes can accept the point.
  fn local_is_within_xyz(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    // Stop at the first accepting plane. The outer membership test checks holes separately.
    let mut is_member = false;
    for edge in &self.edges {
      if edge.is_within(x, y, z)? {
        is_member = true;
        break;
      }
    }
    Ok(is_member)
  }
}

impl GeoShape for GeoConcavePolygon {
  /// Returns a sample from each connected boundary.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Cow::Borrowed(
      self
        .edge_points
        .as_deref()
        .unwrap_or_else(|| &self.points[..1]),
    )
  }

  /// Tests exterior arcs and the hole boundaries against the supplied plane.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    // The bounding planes are inverted and complementary. For intersection computation, we
    // cannot use them as bounds. They are independent hemispheres.
    for edge_index in 0..self.edges.len() {
      let inverted_edge = &self.inverted_edges[edge_index];
      // The endpoints are the notable points of this edge. Borrow the
      // original vertices so adjacent arcs share their common point.
      let points = &[
        &self.points[edge_index],
        &self.points[self.legal_index(edge_index as isize + 1)],
      ];
      if !self
        .is_internal_edges
        .get(edge_index)
        .copied()
        .unwrap_or(false)
        && inverted_edge.intersects(
          &self.base.planet_model,
          p,
          notable_points,
          points,
          bounds,
          &[&self.start_bounds[edge_index], &self.end_bounds[edge_index]],
        )?
      {
        return Ok(true);
      }
    }
    if let Some(holes) = self.holes.as_deref() {
      // Each hole needs to be looked at for intersection too, since a shape can be entirely within
      // the hole.
      for hole in holes {
        if hole.intersects(p, notable_points, bounds)? {
          return Ok(true);
        }
      }
    }
    Ok(false)
  }
}

impl GeoAreaShape for GeoConcavePolygon {
  /// Tests the other shape against each non-internal arc, then each hole.
  fn intersects_shape<S: GeoShape>(&self, shape: &S) -> Result<bool> {
    for edge_index in 0..self.edges.len() {
      let edge = &self.edges[edge_index];
      // The endpoints are the notable points of this edge. Borrow the
      // original vertices so adjacent arcs share their common point.
      let points = &[
        &self.points[edge_index],
        &self.points[self.legal_index(edge_index as isize + 1)],
      ];
      if !self
        .is_internal_edges
        .get(edge_index)
        .copied()
        .unwrap_or(false)
        && shape.intersects(
          edge,
          points,
          &[&self.start_bounds[edge_index], &self.end_bounds[edge_index]],
        )?
      {
        return Ok(true);
      }
    }
    if let Some(holes) = self.holes.as_deref() {
      for hole in holes {
        if hole.intersects_shape(shape)? {
          return Ok(true);
        }
      }
    }
    Ok(false)
  }
}

impl GeoArea for GeoConcavePolygon {
  fn get_relationship<S: GeoShape>(&self, shape: &S) -> Result<i32> {
    geo_base_area_shape::get_relationship(self, shape)
  }
}

impl Bounded for GeoConcavePolygon {
  /// Bounds the outer ring, including extrema that fall inside a hole.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    // Test the outer ring alone. A hole can exclude a pole without removing
    // the need for the outer ring's full longitude or latitude bounds.
    let planet_model = &self.base.planet_model;
    if self.local_is_within(&planet_model.north_pole)? {
      bounds
        .no_top_latitude_bound()
        .no_longitude_bound()
        .add_point(&planet_model.north_pole);
    }
    if self.local_is_within(&planet_model.south_pole)? {
      bounds
        .no_bottom_latitude_bound()
        .no_longitude_bound()
        .add_point(&planet_model.south_pole);
    }
    if self.local_is_within(&planet_model.min_x_pole)? {
      bounds.add_point(&planet_model.min_x_pole);
    }
    if self.local_is_within(&planet_model.max_x_pole)? {
      bounds.add_point(&planet_model.max_x_pole);
    }
    if self.local_is_within(&planet_model.min_y_pole)? {
      bounds.add_point(&planet_model.min_y_pole);
    }
    if self.local_is_within(&planet_model.max_y_pole)? {
      bounds.add_point(&planet_model.max_y_pole);
    }
    bounds.is_wide();
    // Add all the points
    for point in &self.points {
      bounds.add_point(point);
    }
    // Add planes with membership.
    for edge_index in 0..self.edges.len() {
      let edge = &self.edges[edge_index];
      bounds.add_plane(
        planet_model,
        edge,
        &[&self.start_bounds[edge_index], &self.end_bounds[edge_index]],
      )?;
    }
    for inverted_edge in &self.inverted_edges {
      let next_edge = &self.inverted_edges[self.next_brother_map[&plane_key(inverted_edge)]];
      bounds.add_intersection(
        planet_model,
        inverted_edge,
        next_edge,
        &[
          &self.inverted_edges[self.prev_brother_map[&plane_key(inverted_edge)]],
          &self.inverted_edges[self.next_brother_map[&plane_key(next_edge)]],
        ],
      )?;
    }
    Ok(())
  }
}

impl GeoOutsideDistance for GeoConcavePolygon {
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

impl GeoBaseMembershipShape for GeoConcavePolygon {
  /// Compare distances to vertices, bounded arcs and finally nonzero hole distances.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    let mut minimum_distance = f64::INFINITY;
    for edge_point in &self.points {
      let new_dist = distance_style.compute_distance_xyz(edge_point, x, y, z);
      if new_dist < minimum_distance {
        minimum_distance = new_dist;
      }
    }
    for edge_index in 0..self.edges.len() {
      let edge_plane = &self.edges[edge_index];
      let new_dist = distance_style.compute_plane_distance_xyz(
        &self.base.planet_model,
        edge_plane,
        x,
        y,
        z,
        &[&self.start_bounds[edge_index], &self.end_bounds[edge_index]],
      )?;
      if new_dist < minimum_distance {
        minimum_distance = new_dist;
      }
    }
    if let Some(holes) = self.holes.as_deref() {
      for hole in holes {
        let hole_distance = hole.compute_outside_distance_xyz(distance_style, x, y, z)?;
        if hole_distance != 0.0 && hole_distance < minimum_distance {
          minimum_distance = hole_distance;
        }
      }
    }
    Ok(minimum_distance)
  }
}

impl PartialEq for GeoConcavePolygon {
  fn eq(&self, other: &Self) -> bool {
    if self.base != other.base {
      return false;
    }
    // BitSet equality ignores trailing unset bits.
    let bit_length = |bits: &[bool]| bits.iter().rposition(|bit| *bit).map_or(0, |i| i + 1);
    if other.is_internal_edges[..bit_length(&other.is_internal_edges)]
      != self.is_internal_edges[..bit_length(&self.is_internal_edges)]
    {
      return false;
    }
    if other.holes != self.holes {
      return false;
    }
    other.points == self.points
  }
}

impl GeoConcavePolygon {
  /// The base hash incorporates the outer vertices and any hole rings in order.
  pub fn hash_code(&self) -> i32 {
    let mut result = self.base.hash_code();
    let points_hash = self.points.iter().fold(1_i32, |hash, p| {
      hash.wrapping_mul(31).wrapping_add(p.hash_code())
    });
    result = result.wrapping_mul(31).wrapping_add(points_hash);
    if let Some(holes) = self.holes.as_deref() {
      let holes_hash = holes.iter().fold(1_i32, |hash, h| {
        hash.wrapping_mul(31).wrapping_add(h.hash_code())
      });
      result = result.wrapping_mul(31).wrapping_add(holes_hash);
    }
    result
  }
}

impl Hash for GeoConcavePolygon {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.points.hash(state);
    self.holes.hash(state);
  }
}

impl Display for GeoConcavePolygon {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "GeoConcavePolygon: {{planetmodel={}, points={}, internalEdges={{",
      self.base.planet_model,
      PointList(&self.points)
    )?;
    let mut first = true;
    for (i, &set) in self.is_internal_edges.iter().enumerate() {
      if set {
        if !first {
          f.write_str(", ")?;
        }
        write!(f, "{i}")?;
        first = false;
      }
    }
    f.write_str("}")?;
    if let Some(holes) = self.holes.as_deref() {
      f.write_str(", holes=[")?;
      for (i, hole) in holes.iter().enumerate() {
        if i != 0 {
          f.write_str(", ")?;
        }
        write!(f, "{hole}")?;
      }
      f.write_str("]")?;
    }
    f.write_str("}")
  }
}

// Java keys the brother maps by SidedPlane. Keep its signed-zero hash distinction.
fn plane_key(p: &SidedPlane) -> [i64; 5] {
  [p.x, p.y, p.z, p.d, p.sig_num].map(BitUtil::double_to_long_bits)
}

struct PointList<'a>(&'a [GeoPoint]);
impl Display for PointList<'_> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("[")?;
    for (i, p) in self.0.iter().enumerate() {
      if i != 0 {
        f.write_str(", ")?;
      }
      write!(f, "{p}")?;
    }
    f.write_str("]")
  }
}
