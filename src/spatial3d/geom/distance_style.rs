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
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::Result;
use crate::spatial3d::geom::arc_distance::ArcDistance;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::linear_distance::LinearDistance;
use crate::spatial3d::geom::linear_squared_distance::LinearSquaredDistance;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::normal_distance::NormalDistance;
use crate::spatial3d::geom::normal_squared_distance::NormalSquaredDistance;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::PlanetModel;

// Built-in distance styles.

/// Angular separation in radians, measured at the planet's center.
pub const ARC: ArcDistance = ArcDistance::INSTANCE;

/// Straight-line distance in the units of the Cartesian coordinates.
pub const LINEAR: LinearDistance = LinearDistance::INSTANCE;

/// Squared straight-line distance.
pub const LINEAR_SQUARED: LinearSquaredDistance = LinearSquaredDistance::INSTANCE;

/// Distance computed by perpendicular projection.
pub const NORMAL: NormalDistance = NormalDistance::INSTANCE;

/// Squared distance computed by perpendicular projection.
pub const NORMAL_SQUARED: NormalSquaredDistance = NormalSquaredDistance::INSTANCE;

/// Measures distances between points and from points to bounded planes.
///
/// A style also defines how to combine distances along a path. The sum of squared
/// segment lengths, for example, generally differs from the square of their sum.
/// Convert each segment to aggregation form, add the converted values, then convert
/// the total back to the style's units.
///
/// Of the built-in styles, only [`ARC`] maps distances back to points and angular bounds.
///
/// Path segments use the identity of the style to cache distances. Each built-in
/// style is stateless and shares one identity across all its instances. Custom
/// styles should keep a stable identity and use a new one when their metric changes.
///
/// This API is experimental.
pub trait DistanceStyle: HasIdentity {
  /// Measures the distance from `point1` to `point2`.
  ///
  /// The default uses the Cartesian coordinates of `point2`. A style can override
  /// this method to use information cached by the point.
  fn compute_distance(&self, point1: &GeoPoint, point2: &GeoPoint) -> f64 {
    self.compute_distance_xyz(point1, point2.x, point2.y, point2.z)
  }

  /// Measures the distance from `point1` to the position `(x2, y2, z2)`.
  fn compute_distance_xyz(&self, point1: &GeoPoint, x2: f64, y2: f64, z2: f64) -> f64;

  /// Measures the distance from `plane` to `point` on `planet_model`,
  /// subject to every constraint in `bounds`.
  ///
  /// Pass [`Plane::NO_BOUNDS`] for an unrestricted plane. The default passes the
  /// point's coordinates to [`Self::compute_plane_distance_xyz`].
  fn compute_plane_distance<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    plane: &Plane,
    point: &GeoPoint,
    bounds: &[&M],
  ) -> Result<f64> {
    self.compute_plane_distance_xyz(planet_model, plane, point.x, point.y, point.z, bounds)
  }

  /// Measures the distance from `plane` to `(x, y, z)` on the given planet model.
  ///
  /// The built-in styles return positive infinity if no candidate on the plane
  /// satisfies `bounds`. Errors from membership checks propagate to the caller.
  fn compute_plane_distance_xyz<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    plane: &Plane,
    x: f64,
    y: f64,
    z: f64,
    bounds: &[&M],
  ) -> Result<f64>;

  /// Converts a measured `distance` to the units used by [`Self::aggregate_distances`].
  /// Convert each measurement before aggregation and use [`Self::from_aggregation_form`]
  /// on the final sum.
  /// The default leaves it unchanged. Squared styles take its square root.
  fn to_aggregation_form(&self, distance: f64) -> f64 {
    distance
  }

  /// Adds distances already converted by [`Self::to_aggregation_form`], in slice order.
  ///
  /// The result stays in aggregation form so that it can be combined with other
  /// partial sums. An empty slice gives zero.
  fn aggregate_distances(&self, distances: &[f64]) -> f64 {
    let mut rval = 0.0;
    for &distance in distances {
      rval += distance;
    }
    rval
  }

  /// Converts `aggregate_distance`, the sum returned by [`Self::aggregate_distances`],
  /// back to this style's units.
  /// The default returns the total unchanged. Squared styles square the total.
  #[allow(clippy::wrong_self_convention)]
  fn from_aggregation_form(&self, aggregate_distance: f64) -> f64 {
    aggregate_distance
  }

  // Reverse mapping turns a measured distance into constraints for a shape.

  /// Finds points on `plane` at `distance_value` from `start_point` on the planet.
  /// Returns zero, one or two points satisfying all of `bounds`.
  ///
  /// # Errors
  ///
  /// Returns `IllegalState` for a built-in style without reverse mapping.
  /// [`ARC`] requires a plane through the origin and a starting point on that plane.
  /// It propagates errors from [`Plane::find_arc_distance_points`].
  fn find_distance_points<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    distance_value: f64,
    start_point: &GeoPoint,
    plane: &Plane,
    bounds: &[&M],
  ) -> Result<Vec<GeoPoint>>;

  /// Returns the least angular separation in radians that `distance_value` can
  /// represent on `planet_model`. Built-in styles other than [`ARC`] return `IllegalState`.
  fn find_minimum_arc_distance(
    &self,
    planet_model: &PlanetModel,
    distance_value: f64,
  ) -> Result<f64>;

  /// Returns the greatest angular separation in radians that `distance_value` can
  /// represent on `planet_model`. Built-in styles other than [`ARC`] return `IllegalState`.
  fn find_maximum_arc_distance(
    &self,
    planet_model: &PlanetModel,
    distance_value: f64,
  ) -> Result<f64>;
}
