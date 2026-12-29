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
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::xyz_bounds::XYZBounds;

/// Accumulates the bounds of a shape from points and arcs on the planet's surface.
///
/// The accumulator starts empty. A shape can supply Cartesian `(x, y, z)` points,
/// individual coordinate extrema, and the planes that define its edges. Each
/// operation updates the accumulator in place and returns it for chaining.
///
/// Geographic bounds can lose their longitude interval, upper latitude limit,
/// or lower latitude limit independently. Once the shape rules out a limit,
/// adding more points cannot restore it. These signals leave Cartesian limits
/// unchanged.
///
/// This API is experimental.
pub trait Bounds {
  /// Returns the Cartesian accumulator when a path node can contribute its
  /// cached box directly. Other accumulators need the individual components.
  fn as_xyz_bounds_mut(&mut self) -> Option<&mut XYZBounds> {
    None
  }

  /// Adds the arc where `plane` cuts the surface of `planet_model`.
  ///
  /// The membership tests in `bounds` select the part of the curve that belongs
  /// to the edge. Pass [`Plane::NO_BOUNDS`] for the entire curve.
  ///
  /// # Errors
  ///
  /// Propagates errors from testing candidate extrema against `bounds`.
  fn add_plane<M: Membership + ?Sized>(
    &mut self,
    planet_model: &PlanetModel,
    plane: &Plane,
    bounds: &[&M],
  ) -> Result<&mut Self>;

  /// Adds a horizontal edge at `latitude` radians on `planet_model`.
  ///
  /// Use whichever representation is cheaper. Geographic bounds can record
  /// `latitude` directly. Cartesian bounds use `horizontal_plane` and the
  /// constraints in `bounds` to find the extrema of the arc.
  ///
  /// # Errors
  ///
  /// Propagates membership errors when computing extrema from `horizontal_plane`.
  fn add_horizontal_plane<M: Membership + ?Sized>(
    &mut self,
    planet_model: &PlanetModel,
    latitude: f64,
    horizontal_plane: &Plane,
    bounds: &[&M],
  ) -> Result<&mut Self>;

  /// Adds a vertical edge at `longitude` radians on `planet_model`.
  ///
  /// Use whichever representation is cheaper. Geographic bounds can record
  /// `longitude` directly. Cartesian bounds use `vertical_plane` and the
  /// constraints in `bounds` to find the extrema of the arc.
  ///
  /// # Errors
  ///
  /// Propagates membership errors when computing extrema from `vertical_plane`.
  fn add_vertical_plane<M: Membership + ?Sized>(
    &mut self,
    planet_model: &PlanetModel,
    longitude: f64,
    vertical_plane: &Plane,
    bounds: &[&M],
  ) -> Result<&mut Self>;

  /// Adds the intersections of `plane1` and `plane2` on the surface of
  /// `planet_model`, subject to the membership constraints in `bounds`.
  ///
  /// Prefer this method for a corner formed by two planes. It accounts for
  /// both planes' numerical error envelopes. Adding just the computed corner
  /// with [`Self::add_point`] can leave those errors outside the bounds.
  ///
  /// # Errors
  ///
  /// Propagates errors from testing candidate intersections against `bounds`.
  fn add_intersection<M: Membership + ?Sized>(
    &mut self,
    planet_model: &PlanetModel,
    plane1: &Plane,
    plane2: &Plane,
    bounds: &[&M],
  ) -> Result<&mut Self>;

  /// Expands all applicable coordinate limits to include `point`.
  fn add_point(&mut self, point: &GeoPoint) -> &mut Self;

  /// Uses `point` as an X extremum. Geographic bounds use its longitude.
  fn add_x_value(&mut self, point: &GeoPoint) -> &mut Self;

  /// Uses `point` as a Y extremum. Geographic bounds use its longitude.
  fn add_y_value(&mut self, point: &GeoPoint) -> &mut Self;

  /// Uses `point` as a Z extremum. Geographic bounds use its latitude.
  fn add_z_value(&mut self, point: &GeoPoint) -> &mut Self;

  /// Signals that the shape spans more than π radians of longitude.
  /// Geographic bounds discard the longitude interval in this case.
  fn is_wide(&mut self) -> &mut Self;

  /// Signals that no longitude interval can bound the shape. Both endpoints
  /// are discarded, even if earlier points established an interval.
  fn no_longitude_bound(&mut self) -> &mut Self;

  /// Removes the upper latitude limit, for example when the shape includes
  /// the north pole. The lower limit can still be set independently.
  fn no_top_latitude_bound(&mut self) -> &mut Self;

  /// Removes the lower latitude limit, for example when the shape includes
  /// the south pole. The upper limit can still be set independently.
  fn no_bottom_latitude_bound(&mut self) -> &mut Self;

  /// Signals that only the extent of `planet_model` limits the shape.
  /// Geographic bounds drop all angular limits. Cartesian bounds use the
  /// planet's minimum and maximum values on each axis.
  fn no_bound(&mut self, planet_model: &PlanetModel) -> &mut Self;
}
