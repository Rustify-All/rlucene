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
use crate::spatial3d::geom::geo_s2_shape::GeoS2Shape;
use crate::spatial3d::geom::planet_model::PlanetModel;
use std::sync::Arc;

/// Constructs a polygon from the four corners of a Google S2 cell.
///
/// This API is experimental.
pub struct GeoS2ShapeFactory;

impl GeoS2ShapeFactory {
  /// Creates a convex polygon bounded by four planes on the given planet.
  /// Supply `point1`, `point2`, `point3` and `point4` in counterclockwise order on
  /// `planet_model`. For speed this assumes the corners already define a convex cell.
  pub fn make_geo_s2_shape(
    planet_model: Arc<PlanetModel>,
    point1: GeoPoint,
    point2: GeoPoint,
    point3: GeoPoint,
    point4: GeoPoint,
  ) -> Result<GeoS2Shape> {
    GeoS2Shape::new(planet_model, point1, point2, point3, point4)
  }
}
