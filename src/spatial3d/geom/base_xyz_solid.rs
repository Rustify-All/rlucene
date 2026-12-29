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
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::vector::Vector;
use crate::spatial3d::geom::xyz_solid::XYZSolid;

/// Unit vector in the positive X direction.
pub const X_UNIT_VECTOR: Vector = Vector::new(1.0, 0.0, 0.0);
/// Unit vector in the positive Y direction.
pub const Y_UNIT_VECTOR: Vector = Vector::new(0.0, 1.0, 0.0);
/// Unit vector in the positive Z direction.
pub const Z_UNIT_VECTOR: Vector = Vector::new(0.0, 0.0, 1.0);
/// Vertical plane through the origin and the X axis, with normal `(0, 1, 0)`.
pub const X_VERTICAL_PLANE: Plane = Plane::new(0.0, 1.0, 0.0, 0.0);
/// Vertical plane through the origin and the Y axis, with normal `(1, 0, 0)`.
pub const Y_VERTICAL_PLANE: Plane = Plane::new(1.0, 0.0, 0.0, 0.0);
/// Empty sample set for a boundary with no points to report.
pub const EMPTY_POINTS: &[GeoPoint] = &[];

/// Joins the point arrays in order, retaining repeated points. The solid
/// takes ownership of the points so adjacent faces can borrow the same samples.
pub fn glue_together<const N: usize>(point_arrays: [Vec<GeoPoint>; N]) -> Vec<GeoPoint> {
  let count = point_arrays.iter().map(Vec::len).sum();
  let mut points = Vec::with_capacity(count);
  for array in point_arrays {
    points.extend(array);
  }
  points
}

// Classifications used by the two edge membership tests.

/// All edge points are inside the other shape.
pub const ALL_INSIDE: i32 = 0;
/// At least one edge point is inside and another is outside.
pub const SOME_INSIDE: i32 = 1;
/// Edge points were present, but none was inside the other shape.
pub const NONE_INSIDE: i32 = 2;
/// The shape has no edges, as when it covers the whole planet.
pub const NO_EDGEPOINTS: i32 = 3;

/// A rectangular solid bounded by six X, Y and Z limits on its planet model.
/// Implementations supply boundary samples for the two edge tests.
///
/// [`is_shape_inside_area`] tests the other shape's points against the solid.
/// [`is_area_inside_shape`] tests the solid's points against the other shape.
///
/// This is an internal implementation detail of Geo3D.
pub trait BaseXYZSolid: XYZSolid {
  /// Returns boundary samples for the portion of the planet inside the solid.
  fn get_edge_points(&self) -> &[GeoPoint];
}

/// Classifies the edge points of `path` by membership in this solid.
/// Returns [`NO_EDGEPOINTS`] if `path` has no boundary samples. Stops at
/// the first membership error or as soon as both inside and outside points
/// have been found.
pub fn is_shape_inside_area<T: BaseXYZSolid + ?Sized, S: GeoShape>(
  solid: &T,
  path: &S,
) -> Result<i32> {
  let path_points = path.get_edge_points();
  if path_points.is_empty() {
    return Ok(NO_EDGEPOINTS);
  }
  let mut found_outside = false;
  let mut found_inside = false;
  for p in path_points.iter() {
    if solid.is_within_vector(p)? {
      found_inside = true;
    } else {
      found_outside = true;
    }
    if found_inside && found_outside {
      return Ok(SOME_INSIDE);
    }
  }
  if !found_inside && !found_outside {
    return Ok(NONE_INSIDE);
  }
  if found_inside && !found_outside {
    return Ok(ALL_INSIDE);
  }
  if found_outside && !found_inside {
    return Ok(NONE_INSIDE);
  }
  Ok(SOME_INSIDE)
}

/// Classifies this solid's edge points by membership in `path`.
/// A solid without edge points yields [`NO_EDGEPOINTS`]. Stops at the first
/// membership error or as soon as the samples establish [`SOME_INSIDE`].
pub fn is_area_inside_shape<T: BaseXYZSolid + ?Sized, S: GeoShape>(
  solid: &T,
  path: &S,
) -> Result<i32> {
  let edge_points = solid.get_edge_points();
  if edge_points.is_empty() {
    return Ok(NO_EDGEPOINTS);
  }
  let mut found_outside = false;
  let mut found_inside = false;
  for p in edge_points {
    if path.is_within_vector(p)? {
      found_inside = true;
    } else {
      found_outside = true;
    }
    if found_inside && found_outside {
      return Ok(SOME_INSIDE);
    }
  }
  if !found_inside && !found_outside {
    return Ok(NONE_INSIDE);
  }
  if found_inside && !found_outside {
    return Ok(ALL_INSIDE);
  }
  if found_outside && !found_inside {
    return Ok(NONE_INSIDE);
  }
  Ok(SOME_INSIDE)
}

/// Compares the planet models shared by two solids. Concrete solids also
/// compare their defining limits.
pub fn equals<T: BaseXYZSolid + ?Sized, S: BaseXYZSolid + ?Sized>(solid: &T, other: &S) -> bool {
  solid.get_planet_model() == other.get_planet_model()
}

/// Returns the model's contribution to the solid's hash code.
pub fn hash_code<T: BaseXYZSolid + ?Sized>(solid: &T) -> i32 {
  solid.get_planet_model().hash_code()
}
