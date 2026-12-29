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
use crate::spatial3d::geom::d_x_d_y_d_z_solid::dXdYdZSolid;
use crate::spatial3d::geom::d_x_d_yz_solid::dXdYZSolid;
use crate::spatial3d::geom::d_xy_d_z_solid::dXYdZSolid;
use crate::spatial3d::geom::d_xyz_solid::dXYZSolid;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::standard_xyz_solid::StandardXYZSolid;
use crate::spatial3d::geom::vector::Vector;
use crate::spatial3d::geom::x_d_y_d_z_solid::XdYdZSolid;
use crate::spatial3d::geom::x_d_yz_solid::XdYZSolid;
use crate::spatial3d::geom::xy_d_z_solid::XYdZSolid;
use crate::spatial3d::geom::xyz_bounds::XYZBounds;
use crate::spatial3d::geom::xyz_solid::XYZSolidEnum;
use std::sync::Arc;

/// Constructs Cartesian solids from three pairs of coordinate limits.
///
/// This API is experimental.
pub struct XYZSolidFactory;

impl XYZSolidFactory {
  /// Returns the solid on `planet_model` bounded by `min_x` and `max_x`, `min_y` and
  /// `max_y`, and `min_z` and `max_z`. Its type depends on which axes span less than
  /// [`Vector::MINIMUM_RESOLUTION`]. A collapsed axis can reduce the solid
  /// to a plane, a line or a single point.
  pub fn make_xyz_solid(
    planet_model: Arc<PlanetModel>,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    min_z: f64,
    max_z: f64,
  ) -> Result<XYZSolidEnum> {
    if (max_x - min_x).abs() < Vector::MINIMUM_RESOLUTION {
      if (max_y - min_y).abs() < Vector::MINIMUM_RESOLUTION {
        if (max_z - min_z).abs() < Vector::MINIMUM_RESOLUTION {
          // The point case uses the lower Z limit and the X and Y midpoints.
          return Ok(
            dXdYdZSolid::new(
              planet_model,
              (min_x + max_x) * 0.5,
              (min_y + max_y) * 0.5,
              min_z,
            )
            .into(),
          );
        } else {
          return Ok(
            dXdYZSolid::new(
              planet_model,
              (min_x + max_x) * 0.5,
              (min_y + max_y) * 0.5,
              min_z,
              max_z,
            )?
            .into(),
          );
        }
      } else if (max_z - min_z).abs() < Vector::MINIMUM_RESOLUTION {
        return Ok(
          dXYdZSolid::new(
            planet_model,
            (min_x + max_x) * 0.5,
            min_y,
            max_y,
            (min_z + max_z) * 0.5,
          )?
          .into(),
        );
      } else {
        return Ok(
          dXYZSolid::new(
            planet_model,
            (min_x + max_x) * 0.5,
            min_y,
            max_y,
            min_z,
            max_z,
          )?
          .into(),
        );
      }
    }
    if (max_y - min_y).abs() < Vector::MINIMUM_RESOLUTION {
      if (max_z - min_z).abs() < Vector::MINIMUM_RESOLUTION {
        return Ok(
          XdYdZSolid::new(
            planet_model,
            min_x,
            max_x,
            (min_y + max_y) * 0.5,
            (min_z + max_z) * 0.5,
          )?
          .into(),
        );
      }
      return Ok(
        XdYZSolid::new(
          planet_model,
          min_x,
          max_x,
          (min_y + max_y) * 0.5,
          min_z,
          max_z,
        )?
        .into(),
      );
    }
    if (max_z - min_z).abs() < Vector::MINIMUM_RESOLUTION {
      return Ok(
        XYdZSolid::new(
          planet_model,
          min_x,
          max_x,
          min_y,
          max_y,
          (min_z + max_z) * 0.5,
        )?
        .into(),
      );
    }
    Ok(StandardXYZSolid::new(planet_model, min_x, max_x, min_y, max_y, min_z, max_z)?.into())
  }

  /// Returns a solid on `planet_model` from the six limits in the supplied [`XYZBounds`].
  /// Read the limits in X, Y, Z order, stopping at the first missing value.
  pub fn make_xyz_solid_from_bounds(
    planet_model: Arc<PlanetModel>,
    bounds: &XYZBounds,
  ) -> Result<XYZSolidEnum> {
    Self::make_xyz_solid(
      planet_model,
      bounds
        .get_minimum_x()
        .ok_or_else(|| LuceneError::illegal_state("Missing min_x in XYZBounds"))?,
      bounds
        .get_maximum_x()
        .ok_or_else(|| LuceneError::illegal_state("Missing max_x in XYZBounds"))?,
      bounds
        .get_minimum_y()
        .ok_or_else(|| LuceneError::illegal_state("Missing min_y in XYZBounds"))?,
      bounds
        .get_maximum_y()
        .ok_or_else(|| LuceneError::illegal_state("Missing max_y in XYZBounds"))?,
      bounds
        .get_minimum_z()
        .ok_or_else(|| LuceneError::illegal_state("Missing min_z in XYZBounds"))?,
      bounds
        .get_maximum_z()
        .ok_or_else(|| LuceneError::illegal_state("Missing max_z in XYZBounds"))?,
    )
  }
}
