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
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::membership::Membership;

// Relationship codes returned by GeoArea::get_relationship.

/// The supplied shape contains the entire area.
pub const CONTAINS: i32 = 0;
/// The supplied shape lies entirely within the area.
pub const WITHIN: i32 = 1;
/// The supplied shape overlaps the area, possibly at a single boundary point.
pub const OVERLAPS: i32 = 2;
/// The supplied shape and the area have no point in common.
pub const DISJOINT: i32 = 3;

/// A two-dimensional region of the planet's surface used to compute geohashes.
///
/// An area may have latitude limits alone, both latitude and longitude limits,
/// or no limits at all. Each implementation applies its own constraints and
/// can use the edge samples and intersection tests supplied by [`GeoShape`]
/// to determine how a shape relates to the area.
///
/// This API is experimental.
pub trait GeoArea: Membership {
  /// Returns the relationship of `shape` to this area, from the shape's perspective.
  ///
  /// If `shape` encloses this area, the result is [`CONTAINS`]. If this area
  /// encloses `shape`, the result is [`WITHIN`]. Shapes that cross the area's
  /// boundary yield [`OVERLAPS`], and shapes with no contact yield [`DISJOINT`].
  ///
  /// Two cases allow a conservative [`OVERLAPS`] result.
  ///
  /// * Even a single point of contact with the area's boundary is enough.
  ///   For a circle inscribed in a rectangle, the only valid results are
  ///   [`WITHIN`] and [`OVERLAPS`].
  /// * A composite shape may contain the whole area while one of its overlapping
  ///   components covers only part of it. In that case the only valid results
  ///   are [`CONTAINS`] and [`OVERLAPS`].
  ///
  /// # Errors
  ///
  /// Propagates errors from membership and intersection tests. Implementations
  /// that compare planet models reject shapes defined on a different model.
  fn get_relationship<S: GeoShape>(&self, shape: &S) -> Result<i32>;
}
