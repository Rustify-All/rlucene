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
use crate::core::geo::circle::Circle;
use crate::core::geo::geo_utils::GeoUtils;
use crate::core::geo::line::Line;
use crate::core::geo::point::Point;
use crate::core::geo::polygon::Polygon;
use crate::core::geo::rectangle::Rectangle;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::number::format_java_float;
use crate::core::util::numeric_utils::NumericUtils;
use crate::core::util::{CoreHelper, SloppyMath};
use crate::test_framework::core::util::test_util::TestUtil;
use flate2::read::MultiGzDecoder;
use rand::{Rng, RngExt};
use std::fmt::Write;
use std::fs::File;
use std::io;
use std::path::Path;

/// Geometry and grouping variants accepted by [`GeoTestUtil::to_svg`] for debugging.
#[derive(Clone, Copy)]
#[allow(dead_code)]
pub enum SvgObject<'a> {
  /// A polygon with optional holes.
  Polygon(&'a Polygon),
  /// An array of polygons, expanded in place.
  Polygons(&'a [Polygon]),
  /// A box.
  Rectangle(&'a Rectangle),
  /// A point in latitude, longitude order.
  Point([f64; 2]),
}

/// Generates random coordinates and geometries for spatial tests.
pub struct GeoTestUtil;
impl GeoTestUtil {
  /// Samples across the full latitude range, including both poles.
  pub fn next_latitude<R>(random: &mut R) -> f64
  where
    R: Rng + ?Sized,
  {
    Self::next_double_internal(random, GeoUtils::MIN_LAT_INCL, GeoUtils::MAX_LAT_INCL)
  }

  /// Samples across the full longitude range, including both date line endpoints.
  pub fn next_longitude<R>(random: &mut R) -> f64
  where
    R: Rng + ?Sized,
  {
    Self::next_double_internal(random, GeoUtils::MIN_LON_INCL, GeoUtils::MAX_LON_INCL)
  }

  /// Draws a base value from an ordered interval with finite endpoints in the
  /// `i32` range. Equal endpoints return that value. For a nonempty span,
  /// two adjustment cases step from 0 or 1 in `f32` precision, so the final
  /// result can fall outside the interval.
  pub fn next_double_internal<R>(random: &mut R, low: f64, high: f64) -> f64
  where
    R: Rng + ?Sized,
  {
    assert!(low >= i32::MIN as f64);
    assert!(high <= i32::MAX as f64);
    assert!(low.is_finite());
    assert!(high.is_finite());
    assert!(high >= low, "low={low} high={high}");

    // A singleton interval has no alternative sample.
    if low == high {
      return low;
    }

    // Mix boundary cases and special values into the base distribution before perturbing it.
    let surprise_me = random.random_range(0..17);
    let base_value = if surprise_me == 0 {
      // Sample representable bit patterns so tiny intervals and extreme exponents get coverage.
      let low_bits = NumericUtils::double_to_sortable_long(low);
      let high_bits = NumericUtils::double_to_sortable_long(high);
      NumericUtils::sortable_long_to_double(TestUtil::next_long(random, low_bits, high_bits))
    } else if surprise_me == 1 {
      low
    } else if surprise_me == 2 {
      high
    } else if surprise_me == 3 && low <= 0.0 && high >= 0.0 {
      // Exercise divisions by zero in geometric predicates.
      0.0
    } else if surprise_me == 4 {
      // Pick a boundary on a grid of 360 equal intervals.
      let delta = (high - low) / 360.0;
      let block = random.random_range(0..360) as f64;
      low + delta * block
    } else {
      // Otherwise sample roughly uniformly in coordinate space.
      low + (high - low) * random.random::<f64>()
    };

    assert!(base_value >= low);
    assert!(base_value <= high);

    // As in the original nextAfter call, the first argument is the random
    // selector converted to f32. The base value has already been range-checked.
    let adjust_me = random.random_range(0..17);
    // On draws 0 and 1 step from the selector toward the upper and lower
    // bounds respectively. The other 15 draws keep the base value.
    if adjust_me == 0 {
      f64::from(Self::next_after(adjust_me as f32, high))
    } else if adjust_me == 1 {
      f64::from(Self::next_after(adjust_me as f32, low))
    } else {
      base_value
    }
  }
  fn next_after(start: f32, direction: f64) -> f32 {
    if direction > f64::from(start) {
      start.next_up()
    } else if direction < f64::from(start) {
      start.next_down()
    } else {
      direction as f32
    }
  }
  /// Usually samples near `other_latitude`. The unrestricted branch and the
  /// final floating-point adjustment can produce more distant values.
  pub fn next_latitude_near<R>(random: &mut R, other_latitude: f64, mut delta: f64) -> Result<f64>
  where
    R: Rng + ?Sized,
  {
    delta = delta.abs();
    GeoUtils::check_latitude(other_latitude)?;
    let surprise_me = random.random_range(0..97);
    // Occasionally ignore the target. Otherwise sample above or below it separately so the
    // shared endpoint is a candidate on either side.
    if surprise_me == 0 {
      Ok(GeoTestUtil::next_latitude(random))
    } else if surprise_me < 49 {
      Ok(GeoTestUtil::next_double_internal(
        random,
        other_latitude,
        CoreHelper::min_f64(90.0, other_latitude + delta),
      ))
    } else {
      Ok(GeoTestUtil::next_double_internal(
        random,
        CoreHelper::max_f64(-90.0, other_latitude - delta),
        other_latitude,
      ))
    }
  }
  /// Usually samples near `other_longitude`. The unrestricted branch and the
  /// final floating-point adjustment can produce more distant values.
  pub fn next_longitude_near<R>(random: &mut R, other_longitude: f64, mut delta: f64) -> Result<f64>
  where
    R: Rng + ?Sized,
  {
    delta = delta.abs();
    GeoUtils::check_longitude(other_longitude)?;
    let surprise_me = random.random_range(0..97);
    // Mix unrestricted longitudes with samples from either side of the target, clipping each
    // side at the dateline.
    if surprise_me == 0 {
      Ok(GeoTestUtil::next_longitude(random))
    } else if surprise_me < 49 {
      Ok(GeoTestUtil::next_double_internal(
        random,
        other_longitude,
        CoreHelper::min_f64(180.0, other_longitude + delta),
      ))
    } else {
      Ok(GeoTestUtil::next_double_internal(
        random,
        CoreHelper::max_f64(-180.0, other_longitude - delta),
        other_longitude,
      ))
    }
  }
  /// Returns a pseudorandom latitude near `min_latitude..=max_latitude`.
  /// Occasionally returns a value outside those bounds to exercise line edge cases.
  pub fn next_latitude_between<R>(
    random: &mut R,
    min_latitude: f64,
    max_latitude: f64,
  ) -> Result<f64>
  where
    R: Rng + ?Sized,
  {
    assert!(max_latitude >= min_latitude);
    GeoUtils::check_latitude(min_latitude)?;
    GeoUtils::check_latitude(max_latitude)?;
    if random.random_range(0..47) == 0 {
      // Occasionally sample the entire latitude range.
      Ok(GeoTestUtil::next_latitude(random))
    } else {
      // Extend both ends by one percent to exercise near misses as well as hits.
      let difference = (max_latitude - min_latitude) / 100.0;
      let lower = CoreHelper::max_f64(-90.0, min_latitude - difference);
      let upper = CoreHelper::min_f64(90.0, max_latitude + difference);
      Ok(GeoTestUtil::next_double_internal(random, lower, upper))
    }
  }
  /// Returns a pseudorandom longitude near `min_longitude..=max_longitude`.
  /// Occasionally returns a value outside those bounds to exercise line edge cases.
  pub fn next_longitude_between<R>(
    random: &mut R,
    min_longitude: f64,
    max_longitude: f64,
  ) -> Result<f64>
  where
    R: Rng + ?Sized,
  {
    assert!(max_longitude >= min_longitude);
    GeoUtils::check_longitude(min_longitude)?;
    GeoUtils::check_longitude(max_longitude)?;
    if random.random_range(0..47) == 0 {
      // Occasionally sample anywhere on the globe.
      Ok(GeoTestUtil::next_longitude(random))
    } else {
      // Extend both ends by one percent without crossing the dateline.
      let difference = (max_longitude - min_longitude) / 100.0;
      let lower = CoreHelper::max_f64(-180.0, min_longitude - difference);
      let upper = CoreHelper::min_f64(180.0, max_longitude + difference);
      Ok(GeoTestUtil::next_double_internal(random, lower, upper))
    }
  }
  /// Samples a latitude/longitude pair around a line segment. For horizontal
  /// or vertical lines, vary the fixed coordinate slightly. Otherwise pick a
  /// longitude and perturb the corresponding latitude on the line.
  pub fn next_point_around_line<R>(
    random: &mut R,
    lat1: f64,
    lon1: f64,
    lat2: f64,
    lon2: f64,
  ) -> Result<[f64; 2]>
  where
    R: Rng + ?Sized,
  {
    let x1 = lon1;
    let x2 = lon2;
    let y1 = lat1;
    let y2 = lat2;
    let min_x = CoreHelper::min_f64(x1, x2);
    let max_x = CoreHelper::max_f64(x1, x2);
    let min_y = CoreHelper::min_f64(y1, y2);
    let max_y = CoreHelper::max_f64(y1, y2);

    if min_x == max_x {
      Ok([
        Self::next_latitude_between(random, min_y, max_y)?,
        Self::next_longitude_near(random, min_x, 0.01 * (max_y - min_y))?,
      ])
    } else if min_y == max_y {
      Ok([
        Self::next_latitude_near(random, min_y, 0.01 * (max_x - min_x))?,
        Self::next_longitude_between(random, min_x, max_x)?,
      ])
    } else {
      let x = Self::next_longitude_between(random, min_x, max_x)?;
      let mut y = (y1 - y2) / (x1 - x2) * (x - x1) + y1;
      // If the slope calculation produces a non-finite latitude, use the
      // pole selected by the sign of the first longitude.
      if !y.is_finite() {
        y = 90.0f64.copysign(x1);
      }
      let delta = (max_y - min_y) * 0.01;
      // Rounding in the line equation can put the target beyond a pole.
      y = CoreHelper::min_f64(90.0, y);
      y = CoreHelper::max_f64(-90.0, y);
      Ok([Self::next_latitude_near(random, y, delta)?, x])
    }
  }
  /// Generates a latitude and longitude near the rectangle, handling both sides of the date line.
  pub fn next_point_near<R>(random: &mut R, rectangle: &Rectangle) -> Result<[f64; 2]>
  where
    R: Rng + ?Sized,
  {
    if rectangle.crosses_dateline() {
      // A dateline-crossing rectangle represents two longitude intervals. Pick one of them.
      if random.random_bool(0.5) {
        Self::next_point_near(
          random,
          &Rectangle::new(
            rectangle.min_lat,
            rectangle.max_lat,
            -180.0,
            rectangle.max_lon,
          )?,
        )
      } else {
        Self::next_point_near(
          random,
          &Rectangle::new(
            rectangle.min_lat,
            rectangle.max_lat,
            rectangle.min_lon,
            180.0,
          )?,
        )
      }
    } else {
      Self::next_point_near_polygon(random, &Self::box_polygon(rectangle)?)
    }
  }
  pub fn next_point_near_polygon<R>(random: &mut R, polygon: &Polygon) -> Result<[f64; 2]>
  where
    R: Rng + ?Sized,
  {
    // For related point sampling strategies see
    // http://www-ma2.upc.es/geoc/Schirra-pointPolygon.pdf.
    let poly_lats = polygon.get_poly_lats();
    let poly_lons = polygon.get_poly_lons();
    let holes = polygon.get_holes();

    // Target holes explicitly since uniform sampling rarely lands in a small hole.
    if !holes.is_empty() && random.random_range(0..3) == 0 {
      let idx = random.random_range(0..holes.len());
      return Self::next_point_near_polygon(random, &holes[idx]);
    }

    let surprise_me = random.random_range(0..97);
    if surprise_me == 0 {
      // Include unconstrained points as controls.
      Ok([Self::next_latitude(random), Self::next_longitude(random)])
    } else if surprise_me < 5 {
      // Sample around the full bounding box, which can include points outside the polygon.
      Ok([
        Self::next_latitude_between(random, polygon.min_lat, polygon.max_lat)?,
        Self::next_longitude_between(random, polygon.min_lon, polygon.max_lon)?,
      ])
    } else if surprise_me < 20 {
      // Probe the neighborhood of a vertex.
      let vertex = random.random_range(0..poly_lats.len() - 1);
      Ok([
        Self::next_latitude_near(
          random,
          poly_lats[vertex],
          poly_lats[vertex + 1] - poly_lats[vertex],
        )?,
        Self::next_longitude_near(
          random,
          poly_lons[vertex],
          poly_lons[vertex + 1] - poly_lons[vertex],
        )?,
      ])
    } else if surprise_me < 30 {
      // Exercise points close to the bounding box edges.
      let container = Self::box_polygon(&Rectangle::new(
        polygon.min_lat,
        polygon.max_lat,
        polygon.min_lon,
        polygon.max_lon,
      )?)?;
      let container_lats = container.get_poly_lats();
      let container_lons = container.get_poly_lons();
      let start_vertex = random.random_range(0..container_lats.len() - 1);
      Self::next_point_around_line(
        random,
        container_lats[start_vertex],
        container_lons[start_vertex],
        container_lats[start_vertex + 1],
        container_lons[start_vertex + 1],
      )
    } else {
      // Half the time choose the next vertex. Otherwise choose any non-closing
      // vertex, including the start itself, so the segment may be a diagonal or a point.
      let start_vertex = random.random_range(0..poly_lats.len() - 1);
      let end_vertex = if random.random_bool(0.5) {
        start_vertex + 1
      } else {
        random.random_range(0..poly_lats.len() - 1)
      };
      Self::next_point_around_line(
        random,
        poly_lats[start_vertex],
        poly_lons[start_vertex],
        poly_lats[end_vertex],
        poly_lons[end_vertex],
      )
    }
  }
  /// Generates a non-wrapping rectangle near a polygon or one of its holes.
  pub fn next_box_near<R>(random: &mut R, polygon: &Polygon) -> Result<Rectangle>
  where
    R: Rng + ?Sized,
  {
    let point1: [f64; 2];
    let point2: [f64; 2];

    let holes = polygon.get_holes();
    // Aim some boxes at holes so small interior rings are exercised too.
    if !holes.is_empty() && random.random_range(0..3) == 0 {
      let idx = random.random_range(0..holes.len());
      return Self::next_box_near(random, &holes[idx]);
    }

    let surprise_me = random.random_range(0..97);
    if surprise_me == 0 {
      // Use two independently chosen points near the polygon as opposite corners.
      point1 = Self::next_point_near_polygon(random, polygon)?;
      point2 = Self::next_point_near_polygon(random, polygon)?;
    } else {
      // Anchor one corner near the polygon and use a random edge length as a rough scale for
      // the displacement of the other.
      point1 = Self::next_point_near_polygon(random, polygon)?;
      let poly_lats = polygon.get_poly_lats();
      let poly_lons = polygon.get_poly_lons();
      let vertex = random.random_range(0..poly_lats.len() - 1);
      let delta_x = poly_lons[vertex + 1] - poly_lons[vertex];
      let delta_y = poly_lats[vertex + 1] - poly_lats[vertex];
      let edge_length = (delta_x * delta_x + delta_y * delta_y).sqrt();
      point2 = [
        Self::next_latitude_near(random, point1[0], edge_length)?,
        Self::next_longitude_near(random, point1[1], edge_length)?,
      ];
    }

    // Order the corners independently along each axis.
    let min_lat = CoreHelper::min_f64(point1[0], point2[0]);
    let max_lat = CoreHelper::max_f64(point1[0], point2[0]);
    let min_lon = CoreHelper::min_f64(point1[1], point2[1]);
    let max_lon = CoreHelper::max_f64(point1[1], point2[1]);
    Rectangle::new(min_lat, max_lat, min_lon, max_lon)
  }
  /// Draws a rectangle whose longitude interval may cross the date line.
  pub fn next_box<R>(random: &mut R) -> Result<Rectangle>
  where
    R: Rng + ?Sized,
  {
    Self::next_box_internal(random, true)
  }

  /// Draws a rectangle with the longitude endpoints in increasing order.
  pub fn next_box_not_crossing_dateline<R>(random: &mut R) -> Result<Rectangle>
  where
    R: Rng + ?Sized,
  {
    Self::next_box_internal(random, false)
  }

  /// Creates a polygon with `gons` vertices approximately `radius_meters`
  /// from the given center. The polygon must not cross the dateline or a pole.
  pub fn create_regular_polygon(
    center_lat: f64,
    center_lon: f64,
    radius_meters: f64,
    gons: usize,
  ) -> Result<Polygon> {
    let mut result = [vec![0f64; gons + 1], vec![0f64; gons + 1]];
    #[allow(clippy::needless_range_loop)]
    for i in 0..gons {
      let angle = 360.0 - i as f64 * (360.0 / gons as f64);
      let x = angle.to_radians().cos();
      let y = angle.to_radians().sin();
      let mut factor = 2.0f64;
      let mut step = 1.0f64;
      let mut last = 0i32;

      loop {
        // Reject a trial that would wrap across a pole or the dateline.
        // TODO: Can we wrap coordinates across a pole instead of rejecting the polygon?
        let lat = center_lat + y * factor;
        GeoUtils::check_latitude(lat)?;
        let lon = center_lon + x * factor;
        GeoUtils::check_longitude(lon)?;
        let distance_meters = SloppyMath::haversin_meters(center_lat, center_lon, lat, lon);

        // Accept a vertex within ten centimeters of the requested radius.
        if (distance_meters - radius_meters).abs() < 0.1 {
          result[0][i] = lat;
          result[1][i] = lon;
          break;
        }

        // Move inward on overshoot and outward on undershoot. On a reversal,
        // halve the step for the next adjustment.
        if distance_meters > radius_meters {
          factor -= step;
          if last == 1 {
            step /= 2.0;
          }
          last = -1;
        } else if distance_meters < radius_meters {
          factor += step;
          if last == -1 {
            step /= 2.0;
          }
          last = 1;
        }
      }
    }

    // Repeat the first vertex to close the ring.
    result[0][gons] = result[0][0];
    result[1][gons] = result[1][0];

    let [lats, lons] = result;
    Polygon::new(lats, lons, vec![])
  }

  pub fn next_point<R>(random: &mut R) -> Result<Point>
  where
    R: Rng + ?Sized,
  {
    let lat = Self::next_latitude(random);
    let lon = Self::next_longitude(random);
    Point::new(lat, lon)
  }

  pub fn next_line<R>(random: &mut R) -> Result<Line>
  where
    R: Rng + ?Sized,
  {
    let p = Self::next_polygon(random)?;
    let mut lats = vec![0f64; p.num_points() - 1];
    let mut lons = vec![0f64; lats.len()];
    for i in 0..lats.len() {
      lats[i] = p.get_poly_lat(i);
      lons[i] = p.get_poly_lon(i);
    }
    Line::new(lats, lons)
  }

  pub fn next_circle<R>(random: &mut R) -> Result<Circle>
  where
    R: Rng + ?Sized,
  {
    let lat = Self::next_latitude(random);
    let lon = Self::next_longitude(random);
    let radius_meters =
      random.random::<f64>() * GeoUtils::EARTH_MEAN_RADIUS_METERS * std::f64::consts::PI / 2.0
        + 1.0;
    Circle::new(lat, lon, radius_meters)
  }

  /// Generates an irregular polygon, a regular polygon, or a box or triangle
  /// from a rectangle whose longitude interval does not wrap.
  pub fn next_polygon<R>(random: &mut R) -> Result<Polygon>
  where
    R: Rng + ?Sized,
  {
    if random.random_bool(0.5) {
      return Self::surprise_me_polygon(random);
    } else if random.random_range(0..10) == 1 {
      // Try the expensive regular polygon in one of ten draws after the
      // irregular-polygon branch is skipped.
      loop {
        let gons = TestUtil::next_usize(random, 4, 500);
        // Limit the radius to roughly a quarter circumference so the cap covers at most about a
        // hemisphere.
        let radius_meters =
          random.random::<f64>() * GeoUtils::EARTH_MEAN_RADIUS_METERS * std::f64::consts::PI / 2.0
            + 1.0;
        match Self::create_regular_polygon(
          Self::next_latitude(random),
          Self::next_longitude(random),
          radius_meters,
          gons,
        ) {
          Ok(polygon) => return Ok(polygon),
          // Retry on invalid input, including a trial vertex beyond a pole or the date line.
          Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => {},
          Err(err) => return Err(err),
        }
      }
    }

    // Derive either a box or a triangle from a non-wrapping rectangle.
    let box_ = Self::next_box_internal(random, false)?;
    if random.random_bool(0.5) {
      Self::box_polygon(&box_)
    } else {
      Self::triangle_polygon(&box_)
    }
  }

  fn next_box_internal<R>(random: &mut R, can_cross_date_line: bool) -> Result<Rectangle>
  where
    R: Rng + ?Sized,
  {
    // Require two distinct values on each axis to avoid collapsing the box into a line.
    let mut lat0 = Self::next_latitude(random);
    let mut lat1 = Self::next_latitude(random);
    while lat0 == lat1 {
      lat1 = Self::next_latitude(random);
    }

    let mut lon0 = Self::next_longitude(random);
    let mut lon1 = Self::next_longitude(random);
    while lon0 == lon1 {
      lon1 = Self::next_longitude(random);
    }

    if lat1 < lat0 {
      std::mem::swap(&mut lat0, &mut lat1);
    }

    if !can_cross_date_line && lon1 < lon0 {
      std::mem::swap(&mut lon0, &mut lon1);
    }

    Rectangle::new(lat0, lat1, lon0, lon1)
  }

  fn box_polygon(box_: &Rectangle) -> Result<Polygon> {
    assert!(!box_.crosses_dateline());
    let poly_lats = vec![
      box_.min_lat,
      box_.max_lat,
      box_.max_lat,
      box_.min_lat,
      box_.min_lat,
    ];
    let poly_lons = vec![
      box_.min_lon,
      box_.min_lon,
      box_.max_lon,
      box_.max_lon,
      box_.min_lon,
    ];
    Polygon::new(poly_lats, poly_lons, vec![])
  }

  fn triangle_polygon(box_: &Rectangle) -> Result<Polygon> {
    assert!(!box_.crosses_dateline());
    let poly_lats = vec![box_.min_lat, box_.max_lat, box_.max_lat, box_.min_lat];
    let poly_lons = vec![box_.min_lon, box_.min_lon, box_.max_lon, box_.min_lon];
    Polygon::new(poly_lats, poly_lons, vec![])
  }
  fn surprise_me_polygon<R>(random: &mut R) -> Result<Polygon>
  where
    R: Rng + ?Sized,
  {
    // Restart the whole ring if a longitude reaches or passes the date line
    // or a latitude falls outside the inclusive pole limits.
    'new_poly: loop {
      let center_lat = Self::next_latitude(random);
      let center_lon = Self::next_longitude(random);
      let radius = 0.1 + 20.0 * random.random::<f64>();
      let radius_delta = random.random::<f64>();

      let mut lats = Vec::new();
      let mut lons = Vec::new();
      let mut angle = 0.0f64;
      loop {
        angle += random.random::<f64>() * 40.0;
        if angle > 360.0 {
          break;
        }
        let len = radius * (1.0 - radius_delta + radius_delta * random.random::<f64>());
        let lat = center_lat + len * angle.to_radians().cos();
        let lon = center_lon + len * angle.to_radians().sin();
        if lon <= GeoUtils::MIN_LON_INCL
          || lon >= GeoUtils::MAX_LON_INCL
          || lat > 90.0
          || lat < -90.0
        {
          continue 'new_poly;
        }
        lats.push(lat);
        lons.push(lon);
      }

      // Close the ring with an exact copy of the first vertex.
      lats.push(lats[0]);
      lons.push(lons[0]);

      return Polygon::new(lats, lons, vec![]);
    }
  }

  /// Renders polygons, polygon slices, rectangles and points as SVG for debugging.
  /// At least one polygon is required. Only the polygons determine the view box,
  /// so a point or rectangle beyond the padded bounds may be clipped.
  #[allow(dead_code)]
  pub fn to_svg(objects: &[SvgObject<'_>]) -> Result<String> {
    let mut flattened = Vec::with_capacity(objects.len());
    for &object in objects {
      if let SvgObject::Polygons(polygons) = object {
        flattened.extend(polygons.iter().map(SvgObject::Polygon));
      } else {
        flattened.push(object);
      }
    }

    // First compute the bounding area of all the polygons.
    let mut min_lat = f64::INFINITY;
    let mut max_lat = f64::NEG_INFINITY;
    let mut min_lon = f64::INFINITY;
    let mut max_lon = f64::NEG_INFINITY;
    for &object in &flattened {
      if let SvgObject::Polygon(polygon) = object {
        let r = Rectangle::from_polygon(std::slice::from_ref(polygon))?;
        min_lat = CoreHelper::min_f64(min_lat, r.min_lat);
        max_lat = CoreHelper::max_f64(max_lat, r.max_lat);
        min_lon = CoreHelper::min_f64(min_lon, r.min_lon);
        max_lon = CoreHelper::max_f64(max_lon, r.max_lon);
      }
    }
    if !min_lat.is_finite() || !max_lat.is_finite() || !min_lon.is_finite() || !max_lon.is_finite()
    {
      return Err(LuceneError::illegal_argument(
        "you must pass at least one polygon",
      ));
    }

    // Pad each side by one sixty-fourth of the corresponding span.
    let xpadding = (max_lon - min_lon) / 64.0;
    let ypadding = (max_lat - min_lat) / 64.0;
    // Draw a point as a small box with half-extents equal to one tenth of the padding.
    let point_x = xpadding * 0.1;
    let point_y = ypadding * 0.1;
    let mut sb = String::new();
    writeln!(
      sb,
      r#"<svg xmlns="http://www.w3.org/2000/svg" height="640" width="480" viewBox="{} {} {} {}">"#,
      format_java_float(min_lon - xpadding),
      format_java_float(90.0 - max_lat - ypadding),
      format_java_float(max_lon - min_lon + 2.0 * xpadding),
      format_java_float(max_lat - min_lat + 2.0 * ypadding)
    )?;

    // Render the flattened shapes in order.
    for object in flattened {
      let box_polygon;
      let (gon, style, opacity) = match object {
        SvgObject::Rectangle(rectangle) => {
          writeln!(sb, "<!-- Rectangle: \n{rectangle}\n-->")?;
          box_polygon = Self::box_polygon(rectangle)?;
          (
            &box_polygon,
            "fill:lightskyblue;stroke:black;stroke-width:0.2%;stroke-dasharray:0.5%,1%;",
            "0.3",
          )
        },
        SvgObject::Point([lat, lon]) => {
          writeln!(
            sb,
            "<!-- point: {},{} -->",
            format_java_float(lat),
            format_java_float(lon)
          )?;
          box_polygon = Self::box_polygon(&Rectangle::new(
            CoreHelper::max_f64(-90.0, lat - point_y),
            CoreHelper::min_f64(90.0, lat + point_y),
            CoreHelper::max_f64(-180.0, lon - point_x),
            CoreHelper::min_f64(180.0, lon + point_x),
          )?)?;
          (
            &box_polygon,
            "fill:red;stroke:red;stroke-width:0.1%;",
            "0.7",
          )
        },
        SvgObject::Polygon(polygon) => {
          writeln!(sb, "<!-- Polygon: \n{polygon}\n-->")?;
          (
            polygon,
            "fill:lawngreen;stroke:black;stroke-width:0.3%;",
            "0.5",
          )
        },
        SvgObject::Polygons(_) => unreachable!("polygon arrays have already been flattened"),
      };

      // Project longitude onto x and colatitude onto y, then paint any holes separately.
      let poly_lats = gon.get_poly_lats();
      let poly_lons = gon.get_poly_lons();
      write!(sb, "<polygon fill-opacity=\"{opacity}\" points=\"")?;
      for (i, (&lat, &lon)) in poly_lats.iter().zip(poly_lons).enumerate() {
        if i > 0 {
          sb.push(' ');
        }
        write!(
          sb,
          "{},{}",
          format_java_float(lon),
          format_java_float(90.0 - lat)
        )?;
      }
      writeln!(sb, "\" style=\"{style}\"/>")?;
      for hole in gon.get_holes() {
        let hole_lats = hole.get_poly_lats();
        let hole_lons = hole.get_poly_lons();
        sb.push_str("<polygon points=\"");
        for (i, (&lat, &lon)) in hole_lats.iter().zip(hole_lons).enumerate() {
          if i > 0 {
            sb.push(' ');
          }
          write!(
            sb,
            "{},{}",
            format_java_float(lon),
            format_java_float(90.0 - lat)
          )?;
        }
        sb.push_str("\" style=\"fill:lightgray\"/>\n");
      }
    }
    sb.push_str("</svg>\n");
    Ok(sb)
  }

  /// Reference point-in-polygon check using the crossing rule, with boundary
  /// points included. Panics if the polygon contains holes.
  // direct port of PNPOLY C code (https://www.ecse.rpi.edu/~wrf/Research/Short_Notes/pnpoly.html)
  // this allows us to improve the code yet still ensure we have its properties
  // it is under the BSD license
  // (https://www.ecse.rpi.edu/~wrf/Research/Short_Notes/pnpoly.html#License%20to%20Use)
  //
  // Copyright (c) 1970-2003, Wm. Randolph Franklin
  //
  // Permission is hereby granted, free of charge, to any person obtaining a copy of this software
  // and associated
  // documentation files (the "Software"), to deal in the Software without restriction, including
  // without limitation
  // the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
  // the Software, and
  // to permit persons to whom the Software is furnished to do so, subject to the following
  // conditions:
  //
  // 1. Redistributions of source code must retain the above copyright
  //    notice, this list of conditions and the following disclaimers.
  // 2. Redistributions in binary form must reproduce the above copyright
  //    notice in the documentation and/or other materials provided with
  //    the distribution.
  // 3. The name of W. Randolph Franklin may not be used to endorse or
  //    promote products derived from this Software without specific
  //    prior written permission.
  //
  // THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING
  // BUT NOT LIMITED
  // TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
  // NO EVENT SHALL
  // THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
  // IN AN ACTION OF
  // CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE
  // OR OTHER DEALINGS
  // IN THE SOFTWARE.
  pub fn contains_slowly(polygon: &Polygon, latitude: f64, longitude: f64) -> bool {
    if !polygon.get_holes().is_empty() {
      panic!("this testing method does not support holes");
    }
    let poly_lats = polygon.get_poly_lats();
    let poly_lons = polygon.get_poly_lons();
    // Reject points outside the bounding box before rounding in the crossing test can
    // misclassify them.
    if latitude < polygon.min_lat
      || latitude > polygon.max_lat
      || longitude < polygon.min_lon
      || longitude > polygon.max_lon
    {
      return false;
    }

    let mut c = false;
    let nvert = poly_lats.len();
    let verty = &poly_lats;
    let vertx = &poly_lons;
    let testy = latitude;
    let testx = longitude;
    let mut i = 0usize;
    let mut j = 1usize;
    while j < nvert {
      if (testy == verty[j] && testy == verty[i])
        || ((testy <= verty[j] && testy >= verty[i]) != (testy >= verty[j] && testy <= verty[i]))
      {
        if (testx == vertx[j] && testx == vertx[i])
          || ((testx <= vertx[j] && testx >= vertx[i]) != (testx >= vertx[j] && testx <= vertx[i])
            && GeoUtils::orient(vertx[i], verty[i], vertx[j], verty[j], testx, testy) == 0)
        {
          // The polygon includes its boundary.
          return true;
        } else if ((verty[i] > testy) != (verty[j] > testy))
          && (testx < (vertx[j] - vertx[i]) * (testy - verty[i]) / (verty[j] - verty[i]) + vertx[i])
        {
          c = !c;
        }
      }
      i += 1;
      j += 1;
    }
    c
  }

  /// Reads UTF-8 text under `resources/geo`, decompressing `.gz` files and
  /// removing carriage returns and line feeds.
  pub fn read_shape(name: &str) -> Result<String> {
    Loader::read_shape(name)
  }
}

struct Loader;

impl Loader {
  fn read_shape(name: &str) -> Result<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
      .join("resources/geo")
      .join(name);
    let file = File::open(path).map_err(|err| {
      if err.kind() == io::ErrorKind::NotFound {
        io::Error::new(err.kind(), format!("classpath resource not found: {name}"))
      } else {
        err
      }
    })?;
    let mut shape = if name.ends_with(".gz") {
      io::read_to_string(MultiGzDecoder::new(file))?
    } else {
      io::read_to_string(file)?
    };
    // Remove CR and LF from the entire string, matching concatenation of the original lines.
    shape.retain(|c| c != '\n' && c != '\r');
    Ok(shape)
  }
}
