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
use crate::core::index::index_reader::Identity;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::spatial3d::geom::distance_style::DistanceStyle;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::PlanetModel;
use std::sync::LazyLock;

/// Measures squared straight-line distance in Cartesian coordinates.
///
/// Point comparisons use the squared length of the chord directly. For a
/// bounded plane, [`Plane::linear_distance_squared`] squares the minimum
/// straight-line distance. To combine segments, sum their lengths and square
/// the total. Reverse mapping is unsupported.
///
/// This API is experimental.
#[derive(Clone, Copy, Debug, Default)]
pub struct LinearSquaredDistance;

impl LinearSquaredDistance {
  /// The built-in calculator for squared straight-line distance.
  pub const INSTANCE: Self = Self::new();

  /// Creates a stateless calculator for squared straight-line distance.
  pub const fn new() -> Self {
    Self
  }
}

impl HasIdentity for LinearSquaredDistance {
  fn identity(&self) -> &Identity {
    static IDENTITY: LazyLock<Identity> = LazyLock::new(Identity::new);
    &IDENTITY
  }
}

impl DistanceStyle for LinearSquaredDistance {
  fn compute_distance(&self, point1: &GeoPoint, point2: &GeoPoint) -> f64 {
    point1.linear_distance_squared(point2)
  }

  fn compute_distance_xyz(&self, point1: &GeoPoint, x2: f64, y2: f64, z2: f64) -> f64 {
    point1.linear_distance_squared_xyz(x2, y2, z2)
  }

  fn compute_plane_distance<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    plane: &Plane,
    point: &GeoPoint,
    bounds: &[&M],
  ) -> Result<f64> {
    plane.linear_distance_squared(planet_model, point, bounds)
  }

  fn compute_plane_distance_xyz<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    plane: &Plane,
    x: f64,
    y: f64,
    z: f64,
    bounds: &[&M],
  ) -> Result<f64> {
    plane.linear_distance_squared_xyz(planet_model, x, y, z, bounds)
  }

  fn to_aggregation_form(&self, distance: f64) -> f64 {
    distance.sqrt()
  }

  fn from_aggregation_form(&self, aggregate_distance: f64) -> f64 {
    aggregate_distance * aggregate_distance
  }

  fn find_distance_points<M: Membership + ?Sized>(
    &self,
    _planet_model: &PlanetModel,
    _distance_value: f64,
    _start_point: &GeoPoint,
    _plane: &Plane,
    _bounds: &[&M],
  ) -> Result<Vec<GeoPoint>> {
    Err(LuceneError::illegal_state(
      "Reverse mapping not implemented for this distance metric",
    ))
  }

  fn find_minimum_arc_distance(
    &self,
    _planet_model: &PlanetModel,
    _distance_value: f64,
  ) -> Result<f64> {
    Err(LuceneError::illegal_state(
      "Reverse mapping not implemented for this distance metric",
    ))
  }

  fn find_maximum_arc_distance(
    &self,
    _planet_model: &PlanetModel,
    _distance_value: f64,
  ) -> Result<f64> {
    Err(LuceneError::illegal_state(
      "Reverse mapping not implemented for this distance metric",
    ))
  }
}
