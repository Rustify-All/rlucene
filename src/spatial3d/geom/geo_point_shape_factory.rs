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
use crate::spatial3d::geom::geo_degenerate_point::GeoDegeneratePoint;
use crate::spatial3d::geom::planet_model::PlanetModel;
use std::sync::Arc;

/// Constructs a point shape from a latitude and longitude in radians.
pub struct GeoPointShapeFactory;

impl GeoPointShapeFactory {
  /// Returns a point shape at latitude `lat` and longitude `lon` on `planet_model`.
  pub fn make_geo_point_shape(
    planet_model: Arc<PlanetModel>,
    lat: f64,
    lon: f64,
  ) -> Result<GeoDegeneratePoint> {
    GeoDegeneratePoint::new(planet_model, lat, lon)
  }
}
