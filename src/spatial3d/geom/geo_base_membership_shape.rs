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
use crate::spatial3d::geom::geo_base_shape::GeoBaseShape;
use crate::spatial3d::geom::geo_membership_shape::GeoMembershipShape;
use crate::spatial3d::geom::geo_point::GeoPoint;

/// Shared outside distance calculation for shapes that support geohashing
/// and point membership.
///
/// Implementations of [`GeoOutsideDistance`](super::geo_outside_distance::GeoOutsideDistance)
/// can delegate to [`compute_outside_distance`] and [`compute_outside_distance_xyz`].
///
/// This API is experimental.
pub trait GeoBaseMembershipShape: GeoBaseShape + GeoMembershipShape {
  /// Measures the distance to the nearest edge once the point has been
  /// found to lie outside the shape.
  fn outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64>;
}

/// Computes the outside distance using the shape's Cartesian coordinate method.
pub fn compute_outside_distance<T: GeoBaseMembershipShape + ?Sized, D: DistanceStyle>(
  shape: &T,
  distance_style: &D,
  point: &GeoPoint,
) -> Result<f64> {
  shape.compute_outside_distance_xyz(distance_style, point.x, point.y, point.z)
}

/// Returns zero for a point in the shape. Only an exterior point requires
/// an edge distance calculation. A membership error stops the calculation.
pub fn compute_outside_distance_xyz<T: GeoBaseMembershipShape + ?Sized, D: DistanceStyle>(
  shape: &T,
  distance_style: &D,
  x: f64,
  y: f64,
  z: f64,
) -> Result<f64> {
  if shape.is_within(x, y, z)? {
    return Ok(0.0);
  }
  shape.outside_distance(distance_style, x, y, z)
}
