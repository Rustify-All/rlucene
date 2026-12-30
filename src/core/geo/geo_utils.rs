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
use crate::core::geo::rectangle::Rectangle;
use crate::core::index::point_values::Relation;
use crate::core::util::SloppyMath;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::format_java_float;
use std::f64::consts::{FRAC_PI_2, PI};

/// Basic reusable geo-spatial utility methods
pub struct GeoUtils;

impl GeoUtils {
  /// Minimum longitude value.
  pub const MIN_LON_INCL: f64 = -180.0;
  /// Maximum longitude value.
  pub const MAX_LON_INCL: f64 = 180.0;
  /// Minimum latitude value.
  pub const MIN_LAT_INCL: f64 = -90.0;
  /// Maximum latitude value.
  pub const MAX_LAT_INCL: f64 = 90.0;

  /// Minimum longitude value in radians.
  pub const MIN_LON_RADIANS: f64 = Self::MIN_LON_INCL * PI / 180.0;
  /// Minimum latitude value in radians.
  pub const MIN_LAT_RADIANS: f64 = Self::MIN_LAT_INCL * PI / 180.0;
  /// Maximum longitude value in radians.
  pub const MAX_LON_RADIANS: f64 = Self::MAX_LON_INCL * PI / 180.0;
  /// Maximum latitude value in radians.
  pub const MAX_LAT_RADIANS: f64 = Self::MAX_LAT_INCL * PI / 180.0;

  // The WGS84 mean radius comes from NGA Technical Report 8350.2.
  /// Mean Earth radius in meters (WGS84).
  pub const EARTH_MEAN_RADIUS_METERS: f64 = 6_371_008.771_4;

  const PIO2: f64 = FRAC_PI_2;

  /// Validates latitude value is within standard +/-90 coordinate bounds.
  pub fn check_latitude(latitude: f64) -> Result<()> {
    if latitude.is_nan() || !(Self::MIN_LAT_INCL..=Self::MAX_LAT_INCL).contains(&latitude) {
      return Err(LuceneError::illegal_argument(format!(
        "invalid latitude {}; must be between {} and {}",
        format_java_float(latitude),
        format_java_float(Self::MIN_LAT_INCL),
        format_java_float(Self::MAX_LAT_INCL)
      )));
    }

    Ok(())
  }

  /// Validates longitude value is within standard +/-180 coordinate bounds.
  pub fn check_longitude(longitude: f64) -> Result<()> {
    if longitude.is_nan() || !(Self::MIN_LON_INCL..=Self::MAX_LON_INCL).contains(&longitude) {
      return Err(LuceneError::illegal_argument(format!(
        "invalid longitude {}; must be between {} and {}",
        format_java_float(longitude),
        format_java_float(Self::MIN_LON_INCL),
        format_java_float(Self::MAX_LON_INCL)
      )));
    }

    Ok(())
  }

  /// Returns the trigonometric sine of an angle converted as a cosine operation.
  ///
  /// This intentionally mirrors Lucene's `sloppySin`, including its approximation
  /// behavior.
  pub fn sloppy_sin(a: f64) -> f64 {
    // TODO: Revisit the approximate sine and remove it if the performance benefit does not
    // justify the approximation.
    SloppyMath::cos(a - Self::PIO2)
  }

  /// Returns an inclusive haversine sort-key threshold for a radius in meters.
  /// Search the nonnegative finite `f64` bit patterns for a key converting to
  /// that radius. If no exact key exists, use the first one above it. For a
  /// radius covering the globe, return a threshold exceeding all point keys.
  pub fn distance_query_sort_key(radius: f64) -> f64 {
    let max_sort_key = f64::MAX;
    let max_haversin = SloppyMath::haversin_meters_from_sort_key(max_sort_key);

    // A radius this large covers every distance the haversine calculation can produce.
    if radius >= max_haversin {
      return max_haversin;
    }

    // Nonnegative finite floats have the same ordering as their unsigned bit patterns.
    let mut lo: u64 = 0;
    let mut hi: u64 = f64::MAX.to_bits();

    while lo <= hi {
      let mid = lo + ((hi - lo) >> 1);
      let sort_key = f64::from_bits(mid);
      let mid_radius = SloppyMath::haversin_meters_from_sort_key(sort_key);

      if mid_radius == radius {
        return sort_key;
      } else if mid_radius > radius {
        if mid == 0 {
          break;
        }
        hi = mid - 1;
      } else {
        lo = mid + 1;
      }
    }

    // An arbitrary radius need not have an exact key. Use the first key above it so rounding
    // never excludes a point on the boundary.
    let ceil = f64::from_bits(lo);
    debug_assert!(SloppyMath::haversin_meters_from_sort_key(ceil) > radius);
    ceil
  }

  /// Classifies a nonwrapping box against a distance query. A box crossing
  /// the dateline returns an error. If the corner and axis tests cannot
  /// prove separation or full containment, return `CellCrossesQuery`.
  #[allow(clippy::too_many_arguments)]
  pub fn relate(
    min_lat: f64,
    max_lat: f64,
    min_lon: f64,
    max_lon: f64,
    lat: f64,
    lon: f64,
    distance_sort_key: f64,
    axis_lat: f64,
  ) -> Result<Relation> {
    if min_lon > max_lon {
      return Err(LuceneError::illegal_argument("Box crosses the dateline"));
    }

    if (lon < min_lon || lon > max_lon)
      && (axis_lat + Rectangle::AXISLAT_ERROR < min_lat
        || axis_lat - Rectangle::AXISLAT_ERROR > max_lat)
    {
      // The center meridian misses the box and the axis latitude is outside even after accounting
      // for rounding. Check the four corners to rule out any overlap.
      if SloppyMath::haversin_sort_key(lat, lon, min_lat, min_lon) > distance_sort_key
        && SloppyMath::haversin_sort_key(lat, lon, min_lat, max_lon) > distance_sort_key
        && SloppyMath::haversin_sort_key(lat, lon, max_lat, min_lon) > distance_sort_key
        && SloppyMath::haversin_sort_key(lat, lon, max_lat, max_lon) > distance_sort_key
      {
        // no points inside
        return Ok(Relation::CellOutsideQuery);
      }
    }

    if Self::within_90_lon_degrees(lon, min_lon, max_lon)
      && SloppyMath::haversin_sort_key(lat, lon, min_lat, min_lon) <= distance_sort_key
      && SloppyMath::haversin_sort_key(lat, lon, min_lat, max_lon) <= distance_sort_key
      && SloppyMath::haversin_sort_key(lat, lon, max_lat, min_lon) <= distance_sort_key
      && SloppyMath::haversin_sort_key(lat, lon, max_lat, max_lon) <= distance_sort_key
    {
      // we are fully enclosed, collect everything within this subtree
      return Ok(Relation::CellInsideQuery);
    }

    Ok(Relation::CellCrossesQuery)
  }

  /// Tests whether the entire longitude interval lies strictly less than
  /// 90 degrees from `lon`, shifting `lon` by one revolution when needed.
  pub fn within_90_lon_degrees(mut lon: f64, min_lon: f64, max_lon: f64) -> bool {
    if max_lon <= lon - 180.0 {
      lon -= 360.0;
    } else if min_lon >= lon + 180.0 {
      lon += 360.0;
    }

    max_lon - lon < 90.0 && lon - min_lon < 90.0
  }

  /// Returns a positive value if points a, b, and c are arranged in counter-clockwise order,
  /// negative if clockwise, zero if collinear.
  pub fn orient(ax: f64, ay: f64, bx: f64, by: f64, cx: f64, cy: f64) -> i32 {
    // Compare the two products in the Orient2D determinant to distinguish left turns, right
    // turns and collinear points.
    let v1 = (bx - ax) * (cy - ay);
    let v2 = (cx - ax) * (by - ay);
    if v1 > v2 {
      1
    } else if v1 < v2 {
      -1
    } else {
      0
    }
  }

  /// Tests for a proper crossing. Each segment must have its endpoints
  /// strictly on opposite sides of the other segment's supporting line.
  /// Touching endpoints and collinear segments fail this test.
  #[allow(clippy::too_many_arguments)]
  pub fn line_crosses_line(
    a1x: f64,
    a1y: f64,
    b1x: f64,
    b1y: f64,
    a2x: f64,
    a2y: f64,
    b2x: f64,
    b2y: f64,
  ) -> bool {
    Self::orient(a2x, a2y, b2x, b2y, a1x, a1y) * Self::orient(a2x, a2y, b2x, b2y, b1x, b1y) < 0
      && Self::orient(a1x, a1y, b1x, b1y, a2x, a2y) * Self::orient(a1x, a1y, b1x, b1y, b2x, b2y) < 0
  }

  /// Checks that all four orientation tests give zero. Collinear segments
  /// can pass even when separated. Check their bounds separately when
  /// testing for actual overlap.
  #[allow(clippy::too_many_arguments)]
  pub fn line_overlap_line(
    a1x: f64,
    a1y: f64,
    b1x: f64,
    b1y: f64,
    a2x: f64,
    a2y: f64,
    b2x: f64,
    b2y: f64,
  ) -> bool {
    Self::orient(a2x, a2y, b2x, b2y, a1x, a1y) == 0
      && Self::orient(a2x, a2y, b2x, b2y, b1x, b1y) == 0
      && Self::orient(a1x, a1y, b1x, b1y, a2x, a2y) == 0
      && Self::orient(a1x, a1y, b1x, b1y, b2x, b2y) == 0
  }

  /// Uses non-strict orientation tests, counting a T junction or a shared
  /// endpoint as well as an interior crossing. Collinear segments pass
  /// even when separated, so callers must check the bounds for overlap.
  /// Use [`Self::line_crosses_line`] for strict interior crossings.
  #[allow(clippy::too_many_arguments)]
  pub fn line_crosses_line_with_boundary(
    a1x: f64,
    a1y: f64,
    b1x: f64,
    b1y: f64,
    a2x: f64,
    a2y: f64,
    b2x: f64,
    b2y: f64,
  ) -> bool {
    Self::orient(a2x, a2y, b2x, b2y, a1x, a1y) * Self::orient(a2x, a2y, b2x, b2y, b1x, b1y) <= 0
      && Self::orient(a1x, a1y, b1x, b1y, a2x, a2y) * Self::orient(a1x, a1y, b1x, b1y, b2x, b2y)
        <= 0
  }
}

/// Used to define the orientation of 3 points:
/// `-1 = Clockwise`, `0 = Collinear`, `1 = Counter-clockwise`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindingOrder {
  Cw = -1,
  Colinear = 0,
  Ccw = 1,
}

impl WindingOrder {
  pub fn sign(self) -> i32 {
    self as i32
  }

  pub fn from_sign(sign: i32) -> Result<Self> {
    match sign {
      -1 => Ok(Self::Cw),
      0 => Ok(Self::Colinear),
      1 => Ok(Self::Ccw),
      _ => Err(LuceneError::illegal_argument(format!(
        "Invalid WindingOrder sign: {}",
        sign
      ))),
    }
  }
}
