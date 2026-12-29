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
use crate::spatial3d::geom::geo_circle::GeoCircleEnum;
use crate::spatial3d::geom::geo_degenerate_point::GeoDegeneratePoint;
use crate::spatial3d::geom::geo_exact_circle::GeoExactCircle;
use crate::spatial3d::geom::geo_standard_circle::GeoStandardCircle;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::vector::Vector;
use std::sync::Arc;

/// Constructs circles on a planet model.
///
/// This API is experimental.
pub struct GeoCircleFactory;
impl GeoCircleFactory {
  /// Returns the circle on `planet_model` centered at `latitude`, `longitude` with
  /// angular radius `cutoff_angle`. All three angles are in radians.
  ///
  /// This is the most efficient representation on a sphere, where the boundary
  /// is a circle. On an ellipsoid the boundary is generally an ellipse.
  /// A cutoff below the angular resolution yields just the center point.
  pub fn make_geo_circle(
    planet_model: Arc<PlanetModel>,
    latitude: f64,
    longitude: f64,
    cutoff_angle: f64,
  ) -> Result<GeoCircleEnum> {
    if cutoff_angle < Vector::MINIMUM_ANGULAR_RESOLUTION {
      return Ok(GeoDegeneratePoint::new(planet_model, latitude, longitude)?.into());
    }
    Ok(GeoStandardCircle::new(planet_model, latitude, longitude, cutoff_angle)?.into())
  }

  /// Returns the most accurate circle representation for a non-spherical `planet_model`.
  /// The center is at `latitude`, `longitude` in radians. The `radius` is the surface
  /// distance from that center.
  ///
  /// `accuracy` limits the linear distance from the surface circle computed
  /// by the Vincenty formula to its approximating planes. On WGS84, with a
  /// mean Earth radius of about 6,371,000 meters, a tolerance of 1e-6
  /// corresponds to about 6.3 meters and 1.6e-7 to about one meter.
  /// The finest supported accuracy is 1e-12.
  ///
  /// A radius below the angular resolution yields the center point.
  ///
  /// # Errors
  ///
  /// Returns an error for invalid coordinates or if the circle cannot be
  /// represented by a plane approximation on the given planet.
  pub fn make_exact_geo_circle(
    planet_model: Arc<PlanetModel>,
    latitude: f64,
    longitude: f64,
    radius: f64,
    accuracy: f64,
  ) -> Result<GeoCircleEnum> {
    if radius < Vector::MINIMUM_ANGULAR_RESOLUTION {
      return Ok(GeoDegeneratePoint::new(planet_model, latitude, longitude)?.into());
    }
    Ok(GeoExactCircle::new(planet_model, latitude, longitude, radius, accuracy)?.into())
  }
}
