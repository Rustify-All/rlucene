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
use crate::spatial3d::geom::distance_style::DistanceStyle;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::membership::Membership;

/// Computes the internal distance to points expected to lie inside a shape.
///
/// The distance style selects a metric, which can provide an exact distance
/// or a cheaper estimate. The shape determines where measurement starts and
/// how to follow it to the point. Points outside the shape should yield
/// positive infinity.
///
/// This API is experimental.
pub trait GeoDistance: Membership {
  /// Returns the internal distance to `point` using `distance_style`.
  /// An exterior point should yield positive infinity. Implementations should explain
  /// how they measure an ambiguous route. Classification and measurement errors propagate.
  fn compute_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    self.compute_distance_xyz(distance_style, point.x, point.y, point.z)
  }

  /// Uses `distance_style` to compute the internal distance to `(x, y, z)`, the
  /// point's Cartesian coordinates in the planet model's units.
  /// Implementations should document how they measure distance when the
  /// starting point or route is ambiguous. An exterior point should yield
  /// positive infinity.
  fn compute_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64>;

  /// Returns the extra distance a traveler following the length of the
  /// shape would cover to visit `point`, measured with `distance_style`.
  /// For a path this is a detour. A circle has zero length, so the trip starts and ends at its center.
  /// An exterior point should yield positive infinity.
  fn compute_delta_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    self.compute_delta_distance_xyz(distance_style, point.x, point.y, point.z)
  }

  /// Computes the extra distance along the shape to visit `(x, y, z)` and return,
  /// using `distance_style` and the planet model's Cartesian units. For a circle
  /// the trip starts at its center. An exterior point should yield positive infinity.
  /// The default doubles the internal distance and propagates any error
  /// from that calculation. Shapes with a route can supply their own detour.
  fn compute_delta_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    // For a circle the trip out and back covers the same segment twice.
    Ok(self.compute_distance_xyz(distance_style, x, y, z)? * 2.0)
  }
}
