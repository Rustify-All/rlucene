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

/// Measures the distance from a point outside the shape to the closest
/// point on its outer boundary. A point inside the shape should yield zero.
///
/// This API is experimental.
pub trait GeoOutsideDistance: Membership {
  /// Returns the distance from `point` to the nearest edge using
  /// `distance_style`, or zero for a point within the shape.
  fn compute_outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    self.compute_outside_distance_xyz(distance_style, point.x, point.y, point.z)
  }

  /// Uses `distance_style` to measure the outside distance from `(x, y, z)`,
  /// the point's Cartesian coordinates in the planet model's units.
  /// A point within the shape should yield zero. Membership and distance
  /// errors are returned to the caller.
  fn compute_outside_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64>;
}
