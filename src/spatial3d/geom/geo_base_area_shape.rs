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
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_area_shape::GeoAreaShape;
use crate::spatial3d::geom::geo_base_membership_shape::GeoBaseMembershipShape;
use crate::spatial3d::geom::geo_shape::GeoShape;

/// An area that uses point membership, outside distance and edge tests to
/// determine its relationship with other shapes.
///
/// The shared [relationship test](get_relationship) checks edge samples
/// in both directions before looking for crossings.
///
/// This is an internal implementation detail of Geo3D.
pub trait GeoBaseAreaShape: GeoBaseMembershipShape + GeoAreaShape {}

/// All edge samples are inside the other shape.
pub const ALL_INSIDE: i32 = 0;
/// There are samples on both sides of the other shape's boundary.
pub const SOME_INSIDE: i32 = 1;
/// No samples are inside, including the case of an empty sample set.
pub const NONE_INSIDE: i32 = 2;

/// Classifies the edge points of `geo_shape` by membership in `area`.
///
/// Returns [`SOME_INSIDE`] as soon as both an inside and an outside point
/// have been found. An empty set yields [`NONE_INSIDE`]. A membership error
/// stops the scan and is returned to the caller.
pub fn is_shape_inside_geo_area_shape<T: GeoBaseAreaShape + ?Sized, S: GeoShape>(
  area: &T,
  geo_shape: &S,
) -> Result<i32> {
  let mut found_outside = false;
  let mut found_inside = false;
  for p in geo_shape.get_edge_points().iter() {
    if area.is_within_vector(p)? {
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

/// Classifies the edge points of `area` by membership in `geo_shape`.
///
/// An area without edge points yields [`NONE_INSIDE`]. The scan stops at
/// the first membership error or as soon as it establishes [`SOME_INSIDE`].
pub fn is_geo_area_shape_inside_shape<T: GeoBaseAreaShape + ?Sized, S: GeoShape>(
  area: &T,
  geo_shape: &S,
) -> Result<i32> {
  let mut found_outside = false;
  let mut found_inside = false;
  for p in area.get_edge_points().iter() {
    if geo_shape.is_within_vector(p)? {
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

/// Returns the relationship of `geo_shape` to `area` from the shape's perspective.
///
/// Mixed edge samples in either direction or mutual inclusion of all
/// samples establish [`OVERLAPS`]. Otherwise an edge intersection can still
/// establish overlap before either containment result is considered.
///
/// # Errors
///
/// Rejects different planet models before inspecting either boundary.
/// Propagates errors from membership and intersection tests.
pub fn get_relationship<T: GeoBaseAreaShape + ?Sized, S: GeoShape>(
  area: &T,
  geo_shape: &S,
) -> Result<i32> {
  if geo_shape.get_planet_model() != area.get_planet_model() {
    return Err(LuceneError::illegal_argument(
      "Cannot relate shapes with different planet models.",
    ));
  }
  let inside_geo_area_shape = is_shape_inside_geo_area_shape(area, geo_shape)?;
  if inside_geo_area_shape == SOME_INSIDE {
    return Ok(OVERLAPS);
  }
  let inside_shape = is_geo_area_shape_inside_shape(area, geo_shape)?;
  if inside_shape == SOME_INSIDE {
    return Ok(OVERLAPS);
  }
  if inside_geo_area_shape == ALL_INSIDE && inside_shape == ALL_INSIDE {
    return Ok(OVERLAPS);
  }
  if area.intersects_shape(geo_shape)? {
    return Ok(OVERLAPS);
  }
  if inside_geo_area_shape == ALL_INSIDE {
    return Ok(WITHIN);
  }
  if inside_shape == ALL_INSIDE {
    return Ok(CONTAINS);
  }
  Ok(DISJOINT)
}
