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
use crate::spatial3d::geom::geo_bbox::GeoBBoxEnum;
use crate::spatial3d::geom::geo_degenerate_horizontal_line::GeoDegenerateHorizontalLine;
use crate::spatial3d::geom::geo_degenerate_latitude_zone::GeoDegenerateLatitudeZone;
use crate::spatial3d::geom::geo_degenerate_longitude_slice::GeoDegenerateLongitudeSlice;
use crate::spatial3d::geom::geo_degenerate_point::GeoDegeneratePoint;
use crate::spatial3d::geom::geo_degenerate_vertical_line::GeoDegenerateVerticalLine;
use crate::spatial3d::geom::geo_latitude_zone::GeoLatitudeZone;
use crate::spatial3d::geom::geo_longitude_slice::GeoLongitudeSlice;
use crate::spatial3d::geom::geo_north_latitude_zone::GeoNorthLatitudeZone;
use crate::spatial3d::geom::geo_north_rectangle::GeoNorthRectangle;
use crate::spatial3d::geom::geo_rectangle::GeoRectangle;
use crate::spatial3d::geom::geo_south_latitude_zone::GeoSouthLatitudeZone;
use crate::spatial3d::geom::geo_south_rectangle::GeoSouthRectangle;
use crate::spatial3d::geom::geo_wide_degenerate_horizontal_line::GeoWideDegenerateHorizontalLine;
use crate::spatial3d::geom::geo_wide_longitude_slice::GeoWideLongitudeSlice;
use crate::spatial3d::geom::geo_wide_north_rectangle::GeoWideNorthRectangle;
use crate::spatial3d::geom::geo_wide_rectangle::GeoWideRectangle;
use crate::spatial3d::geom::geo_wide_south_rectangle::GeoWideSouthRectangle;
use crate::spatial3d::geom::geo_world::GeoWorld;
use crate::spatial3d::geom::lat_lon_bounds::LatLonBounds;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::vector::Vector;
use std::f64::consts::PI;
use std::sync::Arc;

/// Factory for bounding boxes, including degenerate points, lines, and full longitude zones.
///
/// This API is experimental.
pub struct GeoBBoxFactory;

impl GeoBBoxFactory {
  /// Choose the most specific bounding box for the given latitude and longitude limits.
  /// On `planet_model`, `top_lat` and `bottom_lat` give the northern and southern limits,
  /// and `left_lon` and `right_lon` give the western and eastern limits, all in radians.
  /// A left longitude greater than the right longitude crosses the date line.
  pub fn make_geo_bbox(
    planet_model: Arc<PlanetModel>,
    mut top_lat: f64,
    mut bottom_lat: f64,
    mut left_lon: f64,
    mut right_lon: f64,
  ) -> Result<GeoBBoxEnum> {
    // eprintln!("Making rectangle in degrees: top={} bottom={} left={} right={}",
    //   top_lat.to_degrees(), bottom_lat.to_degrees(),
    //   left_lon.to_degrees(), right_lon.to_degrees());
    if top_lat > PI * 0.5 {
      top_lat = PI * 0.5;
    }
    if bottom_lat < -PI * 0.5 {
      bottom_lat = -PI * 0.5;
    }
    if left_lon < -PI {
      left_lon = -PI;
    }
    if right_lon > PI {
      right_lon = PI;
    }
    if (Self::longitudes_equals(left_lon, -PI) && Self::longitudes_equals(right_lon, PI))
      || (Self::longitudes_equals(right_lon, -PI) && Self::longitudes_equals(left_lon, PI))
    {
      if Self::is_north_pole(top_lat) && Self::is_south_pole(bottom_lat) {
        return Ok(GeoWorld::new(planet_model).into());
      }
      if Self::latitudes_equals(top_lat, bottom_lat) {
        if Self::is_north_pole(top_lat) {
          return Ok(GeoDegeneratePoint::new(planet_model, top_lat, 0.0)?.into());
        } else if Self::is_south_pole(bottom_lat) {
          return Ok(GeoDegeneratePoint::new(planet_model, bottom_lat, 0.0)?.into());
        }
        return Ok(GeoDegenerateLatitudeZone::new(planet_model, top_lat).into());
      }
      if Self::is_north_pole(top_lat) {
        return Ok(GeoNorthLatitudeZone::new(planet_model, bottom_lat)?.into());
      } else if Self::is_south_pole(bottom_lat) {
        return Ok(GeoSouthLatitudeZone::new(planet_model, top_lat)?.into());
      }
      return Ok(GeoLatitudeZone::new(planet_model, top_lat, bottom_lat)?.into());
    }
    // eprintln!("not a latitude zone");
    let mut extent = right_lon - left_lon;
    if extent < 0.0 {
      extent += PI * 2.0;
    }
    if Self::is_north_pole(top_lat) && Self::is_south_pole(bottom_lat) {
      if Self::longitudes_equals(left_lon, right_lon) {
        return Ok(GeoDegenerateLongitudeSlice::new(planet_model, left_lon)?.into());
      }
      if extent >= PI {
        return Ok(GeoWideLongitudeSlice::new(planet_model, left_lon, right_lon)?.into());
      }
      return Ok(GeoLongitudeSlice::new(planet_model, left_lon, right_lon)?.into());
    }
    // eprintln!("not a longitude slice");
    if Self::longitudes_equals(left_lon, right_lon) {
      if Self::latitudes_equals(top_lat, bottom_lat) {
        return Ok(GeoDegeneratePoint::new(planet_model, top_lat, left_lon)?.into());
      }
      return Ok(
        GeoDegenerateVerticalLine::new(planet_model, top_lat, bottom_lat, left_lon)?.into(),
      );
    }
    // eprintln!("not a vertical line");
    if extent >= GeoWideRectangle::MIN_WIDE_EXTENT {
      if Self::latitudes_equals(top_lat, bottom_lat) {
        if Self::is_north_pole(top_lat) {
          return Ok(GeoDegeneratePoint::new(planet_model, top_lat, 0.0)?.into());
        } else if Self::is_south_pole(bottom_lat) {
          return Ok(GeoDegeneratePoint::new(planet_model, bottom_lat, 0.0)?.into());
        }
        // eprintln!("wide degenerate line");
        return Ok(
          GeoWideDegenerateHorizontalLine::new(planet_model, top_lat, left_lon, right_lon)?.into(),
        );
      }
      if Self::is_north_pole(top_lat) {
        return Ok(
          GeoWideNorthRectangle::new(planet_model, bottom_lat, left_lon, right_lon)?.into(),
        );
      } else if Self::is_south_pole(bottom_lat) {
        return Ok(GeoWideSouthRectangle::new(planet_model, top_lat, left_lon, right_lon)?.into());
      }
      // eprintln!("wide rectangle");
      return Ok(
        GeoWideRectangle::new(planet_model, top_lat, bottom_lat, left_lon, right_lon)?.into(),
      );
    }
    if Self::latitudes_equals(top_lat, bottom_lat) {
      if Self::is_north_pole(top_lat) {
        return Ok(GeoDegeneratePoint::new(planet_model, top_lat, 0.0)?.into());
      } else if Self::is_south_pole(bottom_lat) {
        return Ok(GeoDegeneratePoint::new(planet_model, bottom_lat, 0.0)?.into());
      }
      // eprintln!("horizontal line");
      return Ok(
        GeoDegenerateHorizontalLine::new(planet_model, top_lat, left_lon, right_lon)?.into(),
      );
    }
    if Self::is_north_pole(top_lat) {
      return Ok(GeoNorthRectangle::new(planet_model, bottom_lat, left_lon, right_lon)?.into());
    } else if Self::is_south_pole(bottom_lat) {
      return Ok(GeoSouthRectangle::new(planet_model, top_lat, left_lon, right_lon)?.into());
    }
    // eprintln!("rectangle");
    Ok(GeoRectangle::new(planet_model, top_lat, bottom_lat, left_lon, right_lon)?.into())
  }

  fn is_north_pole(lat: f64) -> bool {
    Self::latitudes_equals(lat, PI * 0.5)
  }

  fn is_south_pole(lat: f64) -> bool {
    Self::latitudes_equals(lat, -PI * 0.5)
  }

  fn latitudes_equals(lat1: f64, lat2: f64) -> bool {
    // It is not enough to use MINIMUM_ANGULAR_RESOLUTION. Check the sin values
    // as well in case they describe the same plane.
    (lat1 - lat2).abs() < Vector::MINIMUM_ANGULAR_RESOLUTION
      || (pxfm::f_sin(lat1) - pxfm::f_sin(lat2)).abs() < Vector::MINIMUM_RESOLUTION
  }

  fn longitudes_equals(lon1: f64, lon2: f64) -> bool {
    (lon1 - lon2).abs() < Vector::MINIMUM_ANGULAR_RESOLUTION
  }

  /// Returns the bounding box on `planet_model` corresponding to the supplied `bounds`.
  /// Unbounded coordinates extend to a pole or the date line. A bounded
  /// direction must have a recorded extremum.
  pub fn make_geo_bbox_from_bounds(
    planet_model: Arc<PlanetModel>,
    bounds: &LatLonBounds,
  ) -> Result<GeoBBoxEnum> {
    let top_lat = if bounds.check_no_top_latitude_bound() {
      PI * 0.5
    } else {
      bounds
        .get_max_latitude()
        .ok_or_else(|| LuceneError::illegal_state("Missing maximum latitude"))?
    };
    let bottom_lat = if bounds.check_no_bottom_latitude_bound() {
      -PI * 0.5
    } else {
      bounds
        .get_min_latitude()
        .ok_or_else(|| LuceneError::illegal_state("Missing minimum latitude"))?
    };
    let left_lon = if bounds.check_no_longitude_bound() {
      -PI
    } else {
      bounds
        .get_left_longitude()
        .ok_or_else(|| LuceneError::illegal_state("Missing left longitude"))?
    };
    let right_lon = if bounds.check_no_longitude_bound() {
      PI
    } else {
      bounds
        .get_right_longitude()
        .ok_or_else(|| LuceneError::illegal_state("Missing right longitude"))?
    };
    Self::make_geo_bbox(planet_model, top_lat, bottom_lat, left_lon, right_lon)
  }
}
