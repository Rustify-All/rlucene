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
use crate::spatial3d::geom::geo_distance_shape::GeoDistanceShape;
use crate::spatial3d::geom::geo_point::GeoPoint;
pub use crate::spatial3d::geom::standard_objects::GeoPathEnum;
use std::ops::Deref;

/// A path on a planet's surface. Distances along the path and distances
/// from its center line can be measured even for points outside the path.
///
/// This API is experimental.
pub trait GeoPath: GeoDistanceShape {
  // Distances along the path exclude the perpendicular distance to an exterior point.
  /// Returns the distance in `distance_style` along the path from its start to the point
  /// on the path nearest to `point`. The perpendicular distance from the
  /// path to `point` is excluded.
  fn compute_nearest_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    self.compute_nearest_distance_xyz(distance_style, point.x, point.y, point.z)
  }

  /// Locates the nearest path point to `(x, y, z)` in the planet model's Cartesian
  /// coordinates. Uses `distance_style` to measure only the
  /// distance traveled along the path to reach it. Propagates errors
  /// encountered while locating or measuring that point.
  fn compute_nearest_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64>;

  // Distances from the center line measure how closely the path approaches the point.
  /// Returns the shortest distance from the center line to `point` using `distance_style`.
  /// Compare this value across paths to find the one that passes closest.
  fn compute_path_center_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    self.compute_path_center_distance_xyz(distance_style, point.x, point.y, point.z)
  }

  /// Measures the shortest distance from `(x, y, z)` to the center line
  /// using `distance_style`. The coordinates are in the planet model's Cartesian
  /// units. Compare the result across paths to find the closest one. Propagates
  /// failures in the distance calculation.
  fn compute_path_center_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64>;
}

/// Borrows a component together with the vertices of its path. Adjacent
/// segments and their common endpoint see the same point and cached angles.
pub(super) struct PathComponentRef<'a, T> {
  pub(super) component: &'a T,
  pub(super) points: &'a [GeoPoint],
}

impl<'a, T> PathComponentRef<'a, T> {
  pub(super) fn new(component: &'a T, points: &'a [GeoPoint]) -> Self {
    Self { component, points }
  }

  /// Follow a child or predecessor within the same path.
  pub(super) fn with_component<'b, U>(&'b self, component: &'b U) -> PathComponentRef<'b, U> {
    PathComponentRef::new(component, self.points)
  }
}

impl<T> Deref for PathComponentRef<'_, T> {
  type Target = T;

  fn deref(&self) -> &Self::Target {
    self.component
  }
}
