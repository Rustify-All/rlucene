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
use crate::spatial3d::geom::distance_style::DistanceStyle;
use crate::spatial3d::geom::geo_base_area_shape::GeoBaseAreaShape;
use crate::spatial3d::geom::geo_distance_shape::GeoDistanceShape;
use crate::spatial3d::geom::geo_point::GeoPoint;

/// Shared distance and geohashing behavior for areas that test point membership.
///
/// Both internal distance calculations check membership first. Only points
/// in the shape reach the shape-specific distance methods.
/// Implementations of [`GeoDistance`](super::geo_distance::GeoDistance)
/// and [`GeoDistanceShape`] can delegate to the functions in this module.
///
/// This API is experimental.
pub trait GeoBaseDistanceShape: GeoBaseAreaShape + GeoDistanceShape {
  /// Measures the internal distance after `(x, y, z)` has passed the
  /// membership test.
  fn distance<D: DistanceStyle>(&self, distance_style: &D, x: f64, y: f64, z: f64) -> Result<f64>;

  /// Measures the detour through a point known to be inside the shape.
  /// By default the outward trip and the return trip have equal length.
  fn delta_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    Ok(self.distance(distance_style, x, y, z)? * 2.0)
  }

  /// Adds bounds for a distance limit other than positive infinity.
  /// Use the metric that produced `distance_value` and include at least
  /// the part of the shape within that limit.
  fn distance_bounds<B: Bounds, D: DistanceStyle>(
    &self,
    bounds: &mut B,
    distance_style: &D,
    distance_value: f64,
  ) -> Result<()>;
}

/// Computes the internal distance using the shape's Cartesian coordinate method.
pub fn compute_distance<T: GeoBaseDistanceShape + ?Sized, D: DistanceStyle>(
  shape: &T,
  distance_style: &D,
  point: &GeoPoint,
) -> Result<f64> {
  shape.compute_distance_xyz(distance_style, point.x, point.y, point.z)
}

/// Returns positive infinity for an exterior point. A failed membership
/// test propagates the error before the distance is evaluated.
pub fn compute_distance_xyz<T: GeoBaseDistanceShape + ?Sized, D: DistanceStyle>(
  shape: &T,
  distance_style: &D,
  x: f64,
  y: f64,
  z: f64,
) -> Result<f64> {
  if !shape.is_within(x, y, z)? {
    return Ok(f64::INFINITY);
  }
  shape.distance(distance_style, x, y, z)
}

/// Uses the shape's Cartesian coordinate method to compute the detour through `point`.
pub fn compute_delta_distance<T: GeoBaseDistanceShape + ?Sized, D: DistanceStyle>(
  shape: &T,
  distance_style: &D,
  point: &GeoPoint,
) -> Result<f64> {
  shape.compute_delta_distance_xyz(distance_style, point.x, point.y, point.z)
}

/// Returns positive infinity for an exterior point, even if the shape
/// uses a specialized detour calculation.
pub fn compute_delta_distance_xyz<T: GeoBaseDistanceShape + ?Sized, D: DistanceStyle>(
  shape: &T,
  distance_style: &D,
  x: f64,
  y: f64,
  z: f64,
) -> Result<f64> {
  if !shape.is_within(x, y, z)? {
    return Ok(f64::INFINITY);
  }
  shape.delta_distance(distance_style, x, y, z)
}

/// Positive infinity leaves the whole shape in range. In that case add
/// its ordinary bounds and skip the distance-specific calculation.
pub fn get_distance_bounds<T: GeoBaseDistanceShape + ?Sized, B: Bounds, D: DistanceStyle>(
  shape: &T,
  bounds: &mut B,
  distance_style: &D,
  distance_value: f64,
) -> Result<()> {
  if distance_value == f64::INFINITY {
    shape.get_bounds(bounds)?;
    return Ok(());
  }
  shape.distance_bounds(bounds, distance_style, distance_value)
}
