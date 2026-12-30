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
use crate::core::geo::geo_utils::GeoUtils;
use crate::core::geo::geometry::Geometry;
use crate::core::geo::lat_lon_geometry::LatLonGeometry;
use crate::core::geo::polygon::Polygon;
use crate::core::geo::rectangle2d::{Rectangle2DType, create_from_rectangle};
use crate::core::util::SloppyMath;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::format_java_float;
use std::fmt;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};

/// Represents a lat/lon rectangle.
#[derive(Clone, Debug)]
pub struct Rectangle {
  /// minimum latitude value (in degrees)
  pub min_lat: f64,

  /// minimum longitude value (in degrees)
  pub min_lon: f64,

  /// maximum latitude value (in degrees)
  pub max_lat: f64,

  /// maximum longitude value (in degrees)
  pub max_lon: f64,
}

impl Rectangle {
  /// Maximum error in degrees of [`Self::axis_lat`]. Allow for this error
  /// when comparing the returned latitude to a boundary.
  pub const AXISLAT_ERROR: f64 =
    (0.1f64 / GeoUtils::EARTH_MEAN_RADIUS_METERS) * 180.0 / std::f64::consts::PI;
  /// Validates all coordinates in decimal degrees. The caller must supply
  /// `min_lat <= max_lat`, checked by a debug assertion. Reversed longitudes
  /// represent a box that crosses the dateline.
  pub fn new(min_lat: f64, max_lat: f64, min_lon: f64, max_lon: f64) -> Result<Self> {
    GeoUtils::check_latitude(min_lat)?;
    GeoUtils::check_latitude(max_lat)?;
    GeoUtils::check_longitude(min_lon)?;
    GeoUtils::check_longitude(max_lon)?;

    debug_assert!(max_lat >= min_lat);

    // NOTE: cannot assert max_lon >= min_lon since this rect could cross the dateline
    Ok(Self {
      min_lon,
      max_lon,
      min_lat,
      max_lat,
    })
  }
  /// Returns true if the longitude interval crosses the dateline.
  pub fn crosses_dateline(&self) -> bool {
    self.max_lon < self.min_lon
  }
  /// Tests inclusive bounds for a single nonwrapping box. Split a longitude
  /// range crossing the dateline before calling this helper.
  pub fn contains_point(
    lat: f64,
    lon: f64,
    min_lat: f64,
    max_lat: f64,
    min_lon: f64,
    max_lon: f64,
  ) -> bool {
    lat >= min_lat && lat <= max_lat && lon >= min_lon && lon <= max_lon
  }
  /// Computes a spherical bounding box using the mean Earth radius. The
  /// center is in degrees and the radius in meters. A circle reaching a
  /// pole spans all longitudes.
  pub fn from_point_distance(center_lat: f64, center_lon: f64, radius_meters: f64) -> Result<Self> {
    GeoUtils::check_latitude(center_lat)?;
    GeoUtils::check_longitude(center_lon)?;

    let rad_lat = center_lat.to_radians();
    let rad_lon = center_lon.to_radians();

    // Pad the radius by seven centimeters before converting to radians (LUCENE-7143).
    let rad_distance = (radius_meters + 7E-2) / GeoUtils::EARTH_MEAN_RADIUS_METERS;
    let mut min_lat = rad_lat - rad_distance;
    let mut max_lat = rad_lat + rad_distance;
    let min_lon;
    let max_lon;

    if min_lat > GeoUtils::MIN_LAT_RADIANS && max_lat < GeoUtils::MAX_LAT_RADIANS {
      let delta_lon =
        SloppyMath::asin(GeoUtils::sloppy_sin(rad_distance) / SloppyMath::cos(rad_lat));

      let mut min_lon_ = rad_lon - delta_lon;
      if min_lon_ < GeoUtils::MIN_LON_RADIANS {
        min_lon_ += 2.0 * std::f64::consts::PI;
      }

      let mut max_lon_ = rad_lon + delta_lon;
      if max_lon_ > GeoUtils::MAX_LON_RADIANS {
        max_lon_ -= 2.0 * std::f64::consts::PI;
      }

      min_lon = min_lon_;
      max_lon = max_lon_;
    } else {
      // a pole is within the distance
      min_lat = CoreHelper::max_f64(min_lat, GeoUtils::MIN_LAT_RADIANS);
      max_lat = CoreHelper::min_f64(max_lat, GeoUtils::MAX_LAT_RADIANS);
      min_lon = GeoUtils::MIN_LON_RADIANS;
      max_lon = GeoUtils::MAX_LON_RADIANS;
    }

    Self::new(
      min_lat.to_degrees(),
      max_lat.to_degrees(),
      min_lon.to_degrees(),
      max_lon.to_degrees(),
    )
  }
  /// Returns the latitude in degrees where the padded circle touches its
  /// bounding meridians, or the nearer pole's latitude if it reaches that
  /// pole. Pass the center latitude in degrees and radius in meters. Allow
  /// for [`Self::AXISLAT_ERROR`] when comparing the result with a boundary.
  pub fn axis_lat(center_lat: f64, radius_meters: f64) -> f64 {
    // Consider the spherical triangle formed by the nearer pole, the circle center and the point
    // where the circle touches a bounding meridian. The angular radius r meets that meridian at a
    // right angle. Let l1 and l2 denote the angular distances from the pole to the center and the
    // point of tangency.
    // The spherical law of cosines gives cos(l1) = cos(r) * cos(l2) + sin(r) * sin(l2) * cos(π/2).
    // The last term vanishes, so l2 = acos(cos(l1) / cos(r)). After the pole check, 0 < r < l1 ≤
    // π/2, so the denominator is positive and the ratio lies in [0, 1).
    let pio2 = std::f64::consts::FRAC_PI_2;
    let mut l1 = center_lat.to_radians();
    let r = (radius_meters + 7E-2) / GeoUtils::EARTH_MEAN_RADIUS_METERS;

    // if we are within radius range of a pole, the lat is the pole itself
    if l1.abs() + r >= GeoUtils::MAX_LAT_RADIANS {
      return if center_lat >= 0.0 {
        GeoUtils::MAX_LAT_INCL
      } else {
        GeoUtils::MIN_LAT_INCL
      };
    }

    // adjust l1 as distance from closest pole, to form a right triangle with bbox meridians
    // and ensure it is in the range (0, PI/2]
    l1 = if center_lat >= 0.0 {
      pio2 - l1
    } else {
      l1 + pio2
    };

    let mut l2 = (l1.cos() / r.cos()).acos();
    debug_assert!(!l2.is_nan());

    // now adjust back to range [-pi/2, pi/2], ie latitude in radians
    l2 = if center_lat >= 0.0 {
      pio2 - l2
    } else {
      l2 - pio2
    };

    l2.to_degrees()
  }
  /// Takes the coordinate extrema of all polygon shells. An empty slice
  /// leaves the extrema infinite and returns a coordinate validation error.
  pub fn from_polygon(polygons: &[Polygon]) -> Result<Rectangle> {
    let mut min_lat = f64::INFINITY;
    let mut max_lat = f64::NEG_INFINITY;
    let mut min_lon = f64::INFINITY;
    let mut max_lon = f64::NEG_INFINITY;

    for polygon in polygons {
      min_lat = CoreHelper::min_f64(polygon.min_lat, min_lat);
      max_lat = CoreHelper::max_f64(polygon.max_lat, max_lat);
      min_lon = CoreHelper::min_f64(polygon.min_lon, min_lon);
      max_lon = CoreHelper::max_f64(polygon.max_lon, max_lon);
    }

    Rectangle::new(min_lat, max_lat, min_lon, max_lon)
  }
}

impl Geometry for Rectangle {
  type Component2D = Rectangle2DType;

  fn to_component2d(&self) -> Result<Self::Component2D> {
    create_from_rectangle(self)
  }
}

impl LatLonGeometry for Rectangle {}
impl Display for Rectangle {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "Rectangle(lat={} TO {} lon={} TO {}",
      format_java_float(self.min_lat),
      format_java_float(self.max_lat),
      format_java_float(self.min_lon),
      format_java_float(self.max_lon)
    )?;
    if self.max_lon < self.min_lon {
      write!(f, " [crosses dateline!]")?;
    }
    write!(f, ")")
  }
}
impl PartialEq for Rectangle {
  fn eq(&self, other: &Self) -> bool {
    CoreHelper::compare_f64(self.min_lat, other.min_lat).is_eq()
      && CoreHelper::compare_f64(self.min_lon, other.min_lon).is_eq()
      && CoreHelper::compare_f64(self.max_lat, other.max_lat).is_eq()
      && CoreHelper::compare_f64(self.max_lon, other.max_lon).is_eq()
  }
}

impl Eq for Rectangle {}

impl Hash for Rectangle {
  fn hash<H: Hasher>(&self, state: &mut H) {
    (BitUtil::double_to_long_bits(self.min_lat) as u64).hash(state);
    (BitUtil::double_to_long_bits(self.min_lon) as u64).hash(state);
    (BitUtil::double_to_long_bits(self.max_lat) as u64).hash(state);
    (BitUtil::double_to_long_bits(self.max_lon) as u64).hash(state);
  }
}
