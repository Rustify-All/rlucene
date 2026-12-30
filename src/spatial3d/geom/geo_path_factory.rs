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
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::spatial3d::geom::geo_degenerate_path::GeoDegeneratePath;
use crate::spatial3d::geom::geo_path::GeoPathEnum;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_standard_path::GeoStandardPath;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::vector::Vector;
use std::sync::Arc;

/// Constructs paths, including paths of negligible width.
pub struct GeoPathFactory;

impl GeoPathFactory {
  /// Constructs a path on `planet_model` with the specified angular width in
  /// radians. A half-width below the angular resolution selects the center line alone.
  /// Both representations keep the last vertex of each run of nearly identical points.
  ///
  /// # Errors
  ///
  /// An empty point array has no last element to retain. Both representations
  /// require valid segments. The standard path also checks the angular width.
  pub fn make_geo_path(
    planet_model: Arc<PlanetModel>,
    max_cutoff_angle: f64,
    path_points: Vec<GeoPoint>,
  ) -> Result<GeoPathEnum> {
    if max_cutoff_angle < Vector::MINIMUM_ANGULAR_RESOLUTION {
      return Ok(GeoDegeneratePath::new(planet_model, Self::filter_points(path_points)?)?.into());
    }
    Ok(
      GeoStandardPath::new(
        planet_model,
        max_cutoff_angle,
        Self::filter_points(path_points)?,
      )?
      .into(),
    )
  }

  // Compare each original pair before moving the earlier point into the
  // retained prefix. This keeps the last point of each run, even when
  // numerical identity does not hold between the first and last points.
  fn filter_points(mut path_points: Vec<GeoPoint>) -> Result<Vec<GeoPoint>> {
    let last = path_points.len().checked_sub(1).ok_or_else(|| {
      LuceneError::array_index_out_of_bounds("Index -1 out of bounds for length 0")
    })?;
    let mut count = 0;
    for i in 0..last {
      if !path_points[i].is_numerically_identical(&path_points[i + 1]) {
        path_points.swap(count, i);
        count += 1;
      }
    }
    path_points.swap(count, last);
    path_points.truncate(count + 1);
    Ok(path_points)
  }
}
