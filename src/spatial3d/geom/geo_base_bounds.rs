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
use crate::spatial3d::geom::bounds::Bounds;
use crate::spatial3d::geom::geo_bounds::GeoBounds;

/// Common bounds behavior for shapes defined on a planet.
///
/// Implementations can call [`get_bounds`] to include the planet's axis
/// extrema before adding bounds for their own edges.
///
/// This is an internal implementation detail of Geo3D.
pub trait GeoBaseBounds: GeoBounds {}

/// Adds each of the planet's six axis extrema that lies within `shape`.
///
/// A shape can reach a coordinate extremum in its interior. Include those
/// points in `bounds` along with the extrema found on the shape's edges.
/// Reaching either geographic pole removes all longitude limits and the
/// latitude limit on that side.
///
/// # Errors
///
/// Returns the first membership error. Updates for earlier extrema remain
/// in `bounds`.
pub fn get_bounds<T: GeoBaseBounds + ?Sized, B: Bounds>(shape: &T, bounds: &mut B) -> Result<()> {
  let planet_model = shape.get_planet_model();
  if shape.is_within_vector(&planet_model.north_pole)? {
    bounds
      .no_top_latitude_bound()
      .no_longitude_bound()
      .add_point(&planet_model.north_pole);
  }
  if shape.is_within_vector(&planet_model.south_pole)? {
    bounds
      .no_bottom_latitude_bound()
      .no_longitude_bound()
      .add_point(&planet_model.south_pole);
  }
  if shape.is_within_vector(&planet_model.min_x_pole)? {
    bounds.add_point(&planet_model.min_x_pole);
  }
  if shape.is_within_vector(&planet_model.max_x_pole)? {
    bounds.add_point(&planet_model.max_x_pole);
  }
  if shape.is_within_vector(&planet_model.min_y_pole)? {
    bounds.add_point(&planet_model.min_y_pole);
  }
  if shape.is_within_vector(&planet_model.max_y_pole)? {
    bounds.add_point(&planet_model.max_y_pole);
  }
  Ok(())
}
