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
use crate::core::util::error::lucene_error::Result;
use crate::spatial3d::geom::geo_bounds::GeoBounds;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use std::borrow::Cow;

/// A shape whose boundary can be tested against areas when computing geohashes.
///
/// A [`GeoArea`](super::geo_area::GeoArea) can test the shape's edge samples
/// for membership and check whether its own boundary planes meet the shape.
///
/// This API is experimental.
pub trait GeoShape: GeoBounds {
  /// Returns samples from each distinct section of the shape's outer boundary.
  ///
  /// One point usually suffices. A shape covering the whole planet has no edges,
  /// while a latitude band can supply a point on each of its two boundary circles.
  /// Shapes can borrow stored samples or assemble an owned list from their components.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]>;

  /// Returns `true` if `plane` intersects an edge or bounding curve of this shape
  /// at a point satisfying every constraint in `bounds`. A single touch counts.
  /// Returns `false` if there is no such contact.
  ///
  /// The area supplies `bounds` to restrict the plane to the arc being tested.
  /// Its `notable_points` are intersections of that plane with the limiting
  /// boundaries. When the plane coincides with an edge plane, these points
  /// help determine whether the two bounded arcs have any point in common.
  /// A slice may contain points or references to corners shared by adjacent
  /// edges. Pass [`Plane::NO_POINTS`] for a section without samples.
  ///
  /// A composite shape may also report an intersection with an internal edge
  /// of an overlapping component. A bounding box can then report
  /// [`OVERLAPS`](super::geo_area::OVERLAPS) even when the composite contains
  /// the whole box.
  ///
  /// # Errors
  ///
  /// Propagates errors encountered while computing intersections or testing
  /// candidate points against the membership constraints.
  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    plane: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool>;
}
