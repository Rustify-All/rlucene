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
use crate::core::util::error::lucene_error::Result;
use crate::spatial3d::geom::distance_style::DistanceStyle;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::PlanetModel;
use std::sync::LazyLock;

/// Measures the angle in radians between two position vectors.
///
/// The point-to-point calculation uses each point's own magnitude. For a bounded plane,
/// [`Plane::arc_distance`] compares the angular distances to the eligible
/// intersections on the planet. The distance itself is both the minimum
/// and the maximum arc distance for reverse mapping.
///
/// This API is experimental.
#[derive(Clone, Copy, Debug, Default)]
pub struct ArcDistance;

impl ArcDistance {
  /// The built-in calculator for angular distance.
  pub const INSTANCE: Self = Self::new();

  /// Creates a stateless calculator for angular distance.
  pub const fn new() -> Self {
    Self
  }
}

impl HasIdentity for ArcDistance {
  fn identity(&self) -> &Identity {
    static IDENTITY: LazyLock<Identity> = LazyLock::new(Identity::new);
    &IDENTITY
  }
}

impl DistanceStyle for ArcDistance {
  fn compute_distance(&self, point1: &GeoPoint, point2: &GeoPoint) -> f64 {
    // Keep point2 intact so its cached magnitude participates in the angle.
    point1.arc_distance(point2)
  }

  fn compute_distance_xyz(&self, point1: &GeoPoint, x2: f64, y2: f64, z2: f64) -> f64 {
    point1.arc_distance_xyz(x2, y2, z2)
  }

  fn compute_plane_distance<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    plane: &Plane,
    point: &GeoPoint,
    bounds: &[&M],
  ) -> Result<f64> {
    plane.arc_distance(planet_model, point, bounds)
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
    plane.arc_distance_xyz(planet_model, x, y, z, bounds)
  }

  fn find_distance_points<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    distance_value: f64,
    start_point: &GeoPoint,
    plane: &Plane,
    bounds: &[&M],
  ) -> Result<Vec<GeoPoint>> {
    plane.find_arc_distance_points(planet_model, distance_value, start_point, bounds)
  }

  fn find_minimum_arc_distance(
    &self,
    _planet_model: &PlanetModel,
    distance_value: f64,
  ) -> Result<f64> {
    Ok(distance_value)
  }

  fn find_maximum_arc_distance(
    &self,
    _planet_model: &PlanetModel,
    distance_value: f64,
  ) -> Result<f64> {
    Ok(distance_value)
  }
}
