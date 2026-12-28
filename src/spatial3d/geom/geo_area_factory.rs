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
use super::geo_bbox::GeoBBoxEnum;
use super::geo_bbox_factory::GeoBBoxFactory;
use super::planet_model::PlanetModel;
use super::xyz_solid::XYZSolidEnum;
use super::xyz_solid_factory::XYZSolidFactory;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;

/// Creates geographic areas from coordinate bounds.
pub struct GeoAreaFactory;

impl GeoAreaFactory {
  /// Creates an area between the specified latitudes and longitudes, in radians.
  pub fn make_geo_area(
    planet_model: Arc<PlanetModel>,
    top_lat: f64,
    bottom_lat: f64,
    left_lon: f64,
    right_lon: f64,
  ) -> Result<GeoBBoxEnum> {
    GeoBBoxFactory::make_geo_bbox(planet_model, top_lat, bottom_lat, left_lon, right_lon)
  }

  /// Creates an area from the minimum and maximum Cartesian coordinates on each axis.
  pub fn make_geo_area_xyz(
    planet_model: Arc<PlanetModel>,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    min_z: f64,
    max_z: f64,
  ) -> Result<XYZSolidEnum> {
    XYZSolidFactory::make_xyz_solid(planet_model, min_x, max_x, min_y, max_y, min_z, max_z)
  }
}
