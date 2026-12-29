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
use crate::core::util::number::format_java_float;
use crate::spatial3d::geom::bounds::Bounds;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::PlanetModel;
use std::f64::consts::PI;
use std::fmt;

/// Accumulates a shape's latitude and longitude limits in radians.
///
/// An empty accumulator can still acquire bounds in every direction. A shape can also
/// explicitly rule out a bound, for example when it contains a pole. In either case the
/// corresponding getter returns `None`. The `check_no_*` methods distinguish the two cases.
/// Once a limit has been ruled out, further points cannot restore it.
///
/// This API is experimental.
#[derive(Clone, Debug, Default)]
pub struct LatLonBounds {
  /// Set when the shape can no longer be confined to a longitude interval.
  no_longitude_bound: bool,
  /// Set when no upper latitude limit can be stated.
  no_top_latitude_bound: bool,
  /// Set when no lower latitude limit can be stated.
  no_bottom_latitude_bound: bool,
  /// Southernmost latitude recorded while the lower limit is in effect.
  min_latitude: Option<f64>,
  /// Northernmost latitude recorded while the upper limit is in effect.
  max_latitude: Option<f64>,

  // Longitude wraps around the globe. For an edge spanning less than π in longitude,
  // the shorter interval between its endpoints identifies a left and a right bound.
  // Comparing two left bounds is harder. On a circle there is no natural leftmost point.
  //
  // Choosing the shortest interval containing every sample can miss part of a shape.
  // A spiral that winds all the way around the globe can leave a gap between sampled
  // longitudes even though the shape itself covers every longitude.
  //
  // Walking connected edges in order gives more information. An interior point can
  // help identify which side of the boundary belongs to the shape. Describing each
  // edge by a plane and membership constraints also tells us which endpoints are
  // connected. A path, for example, can be built from alternating rectangles and
  // circles, each described by its own sequence of planes and adjoining the previous
  // piece. Even this connectivity leaves the direction of travel in doubt.
  //
  // Consider an edge from longitude −0.5 to π − 0.1. Going east changes longitude
  // by π + 0.4, while going west changes it by π − 0.4. A short arc inclined toward
  // a pole can take the longer route in longitude. Its endpoints alone cannot
  // distinguish those routes.
  //
  // Most shapes occupy a small fraction of a full turn. As each point arrives,
  // extend whichever side of the current interval costs less in longitude.
  // At half a turn the choice becomes ambiguous, so drop the longitude bound.
  /// The left and right longitudes delimit an eastward interval. Both endpoints are
  /// present or absent together. A left value greater than the right value denotes an
  /// interval that crosses the date line.
  longitude: Option<(f64, f64)>,
}

impl LatLonBounds {
  /// Starts with no recorded coordinates and all three directions open to updates.
  pub fn new() -> Self {
    Self::default()
  }

  /// Returns the northernmost latitude in radians, or `None` if no value has been
  /// recorded or the upper bound has been removed.
  pub fn get_max_latitude(&self) -> Option<f64> {
    self.max_latitude
  }

  /// Returns the southernmost latitude in radians, or `None` if no value has been
  /// recorded or the lower bound has been removed.
  pub fn get_min_latitude(&self) -> Option<f64> {
    self.min_latitude
  }

  /// Returns the left longitude in radians, or `None` if the interval is empty or
  /// unbounded. Across the date line this can be the larger of the two values.
  pub fn get_left_longitude(&self) -> Option<f64> {
    self.longitude.map(|(left, _)| left)
  }

  /// Returns the right longitude in radians, or `None` if the interval is empty or
  /// unbounded. Across the date line this can be the smaller of the two values.
  pub fn get_right_longitude(&self) -> Option<f64> {
    self.longitude.map(|(_, right)| right)
  }

  /// Returns `true` once longitude updates have been disabled, including when the
  /// accumulated span reaches π radians.
  pub fn check_no_longitude_bound(&self) -> bool {
    self.no_longitude_bound
  }

  /// Returns `true` if further points cannot establish an upper latitude bound.
  pub fn check_no_top_latitude_bound(&self) -> bool {
    self.no_top_latitude_bound
  }

  /// Returns `true` if further points cannot establish a lower latitude bound.
  pub fn check_no_bottom_latitude_bound(&self) -> bool {
    self.no_bottom_latitude_bound
  }
}

impl Bounds for LatLonBounds {
  /// Adds extrema of the arc cut from the planet by `plane` and constrained by `bounds`.
  /// The search for latitude extrema can also extend the longitude interval before
  /// the plane looks for longitude extrema.
  ///
  /// # Errors
  ///
  /// A failed membership test stops the calculation. Extrema already recorded are retained.
  fn add_plane<M: Membership + ?Sized>(
    &mut self,
    planet_model: &PlanetModel,
    plane: &Plane,
    bounds: &[&M],
  ) -> Result<&mut Self> {
    plane.record_lat_lon_bounds(planet_model, self, bounds)?;
    Ok(self)
  }

  /// Applies the known latitude of a horizontal circle to whichever latitude limits
  /// remain active. This avoids intersecting the plane or evaluating its constraints.
  fn add_horizontal_plane<M: Membership + ?Sized>(
    &mut self,
    _planet_model: &PlanetModel,
    latitude: f64,
    _horizontal_plane: &Plane,
    _bounds: &[&M],
  ) -> Result<&mut Self> {
    if !self.no_top_latitude_bound || !self.no_bottom_latitude_bound {
      self.add_latitude_bound(latitude);
    }
    Ok(self)
  }

  /// Uses the supplied meridian directly while longitude remains bounded. The plane
  /// and its membership constraints need no further evaluation.
  fn add_vertical_plane<M: Membership + ?Sized>(
    &mut self,
    _planet_model: &PlanetModel,
    longitude: f64,
    _vertical_plane: &Plane,
    _bounds: &[&M],
  ) -> Result<&mut Self> {
    if !self.no_longitude_bound {
      self.add_longitude_bound(longitude);
    }
    Ok(self)
  }

  /// Marks the shape as wider than half a turn. Its longitude endpoints can no
  /// longer identify which side of the globe it covers.
  fn is_wide(&mut self) -> &mut Self {
    self.no_longitude_bound()
  }

  /// An X extremum contributes only the point's longitude. Once longitude is
  /// unconstrained, the point need not compute it.
  fn add_x_value(&mut self, point: &GeoPoint) -> &mut Self {
    if !self.no_longitude_bound {
      self.add_longitude_bound(point.get_longitude());
    }
    self
  }

  /// A Y extremum also contributes only longitude, provided the interval can still grow.
  fn add_y_value(&mut self, point: &GeoPoint) -> &mut Self {
    if !self.no_longitude_bound {
      self.add_longitude_bound(point.get_longitude());
    }
    self
  }

  /// A Z extremum contributes only latitude. Compute it once if either latitude
  /// limit remains active.
  fn add_z_value(&mut self, point: &GeoPoint) -> &mut Self {
    if !self.no_top_latitude_bound || !self.no_bottom_latitude_bound {
      let latitude = point.get_latitude();
      self.add_latitude_bound(latitude);
    }
    self
  }

  /// Accounts for the error envelope of both planes when locating their intersection
  /// on the planet. Each accepted point can extend both angular intervals.
  ///
  /// # Errors
  ///
  /// Propagates a failed membership test and retains updates from earlier intersections.
  fn add_intersection<M: Membership + ?Sized>(
    &mut self,
    planet_model: &PlanetModel,
    plane1: &Plane,
    plane2: &Plane,
    bounds: &[&M],
  ) -> Result<&mut Self> {
    plane1.record_lat_lon_bounds_with_plane(planet_model, self, plane2, bounds)?;
    Ok(self)
  }

  /// Extends longitude before latitude. Each coordinate is requested only if it can
  /// still affect a bound.
  fn add_point(&mut self, point: &GeoPoint) -> &mut Self {
    if !self.no_longitude_bound {
      self.add_longitude_bound(point.get_longitude());
    }
    if !self.no_top_latitude_bound || !self.no_bottom_latitude_bound {
      self.add_latitude_bound(point.get_latitude());
    }
    self
  }

  /// Clears both longitude endpoints permanently, leaving latitude unchanged.
  fn no_longitude_bound(&mut self) -> &mut Self {
    self.no_longitude_bound = true;
    self.longitude = None;
    self
  }

  /// Clears the northern limit. The southern limit can still change if it remains active.
  fn no_top_latitude_bound(&mut self) -> &mut Self {
    self.no_top_latitude_bound = true;
    self.max_latitude = None;
    self
  }

  /// Clears the southern limit. The northern limit can still change if it remains active.
  fn no_bottom_latitude_bound(&mut self) -> &mut Self {
    self.no_bottom_latitude_bound = true;
    self.min_latitude = None;
    self
  }

  /// Allows the full globe by clearing longitude and both latitude limits. No later
  /// point can narrow the bounds.
  fn no_bound(&mut self, _planet_model: &PlanetModel) -> &mut Self {
    self
      .no_longitude_bound()
      .no_top_latitude_bound()
      .no_bottom_latitude_bound()
  }
}

impl LatLonBounds {
  /// Extends the upper and lower limits independently. Strict comparisons retain the
  /// first value when two latitudes compare equal, including signed zeros.
  fn add_latitude_bound(&mut self, latitude: f64) {
    if !self.no_top_latitude_bound && self.max_latitude.is_none_or(|max| latitude > max) {
      self.max_latitude = Some(latitude);
    }
    if !self.no_bottom_latitude_bound && self.min_latitude.is_none_or(|min| latitude < min) {
      self.min_latitude = Some(latitude);
    }
  }

  /// Extends the interval to include `longitude`, choosing the smaller angular change.
  /// Callers skip this method once longitude is unconstrained.
  fn add_longitude_bound(&mut self, mut longitude: f64) {
    // The first point sets both ends. A point inside an existing interval leaves them unchanged.
    let (left_longitude, right_longitude) = match &mut self.longitude {
      None => *self.longitude.insert((longitude, longitude)),
      Some((left_longitude, right_longitude)) => {
        // Work eastward from the left endpoint. Across the date line, add a full turn
        // to the right endpoint for comparison only.
        let mut current_left_longitude = *left_longitude;
        let mut current_right_longitude = *right_longitude;
        if current_right_longitude < current_left_longitude {
          current_right_longitude += 2.0 * PI;
        }

        // Place the candidate on the same turn as the interval.
        if longitude < current_left_longitude {
          longitude += 2.0 * PI;
        }

        if longitude < current_left_longitude || longitude > current_right_longitude {
          // Measure the extra arc in each direction. One extension can cross the date line.
          let left_extension_amt = if longitude < current_left_longitude {
            current_left_longitude - longitude
          } else {
            current_left_longitude + 2.0 * PI - longitude
          };
          let right_extension_amt = if longitude > current_right_longitude {
            longitude - current_right_longitude
          } else {
            longitude + 2.0 * PI - current_right_longitude
          };

          // A tie extends the right side. Start from the stored endpoint in either case.
          if left_extension_amt < right_extension_amt {
            current_left_longitude = *left_longitude - left_extension_amt;
            // Wrap a left endpoint at −π to +π.
            while current_left_longitude <= -PI {
              current_left_longitude += 2.0 * PI;
            }
            *left_longitude = current_left_longitude;
          } else {
            current_right_longitude = *right_longitude + right_extension_amt;
            // Keep a right endpoint at +π and wrap only values beyond it.
            while current_right_longitude > PI {
              current_right_longitude -= 2.0 * PI;
            }
            *right_longitude = current_right_longitude;
          }
        }
        (*left_longitude, *right_longitude)
      },
    };

    // Measure the span again from the stored endpoints after wrapping.
    let mut test_right_longitude = right_longitude;
    if test_right_longitude < left_longitude {
      test_right_longitude += PI * 2.0;
    }
    // At exactly π either semicircle would fit. Wider spans are also unconstrained.
    if test_right_longitude - left_longitude >= PI {
      self.no_longitude_bound = true;
      self.longitude = None;
    }
  }
}

impl fmt::Display for LatLonBounds {
  /// Prints `null` for a missing coordinate and `no bound` for a limit explicitly removed.
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let value = |unbounded: bool, v: Option<f64>| {
      if unbounded {
        "no bound".to_owned()
      } else {
        v.map_or_else(|| "null".to_owned(), format_java_float)
      }
    };
    write!(
      f,
      "LatLonBounds [minLat={}, maxLat={}, leftLon={}, rightLon={}]",
      value(self.no_bottom_latitude_bound, self.min_latitude),
      value(self.no_top_latitude_bound, self.max_latitude),
      value(self.no_longitude_bound, self.get_left_longitude()),
      value(self.no_longitude_bound, self.get_right_longitude())
    )
  }
}
