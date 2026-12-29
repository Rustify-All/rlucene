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
use crate::core::util::number::format_java_float;
use crate::spatial3d::geom::bounds::Bounds;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::vector::Vector;
use std::fmt;

/// Accumulates an axis-aligned Cartesian box around a shape on a planet.
///
/// Each axis can acquire its limits independently. A single point supplies all three
/// coordinates, while an extremum along one axis can be recorded on its own. The box
/// must enclose the boundary of the shape even when computing an extremum introduces
/// rounding error. Coordinates therefore contribute a small margin on both sides.
///
/// This API is experimental.
#[derive(Clone, Debug, Default)]
pub struct XYZBounds {
  /// Lower X limit, including any margin applied when adding coordinates.
  min_x: Option<f64>,
  /// Upper X limit, including any margin applied when adding coordinates.
  max_x: Option<f64>,
  /// Lower Y limit, including any margin applied when adding coordinates.
  min_y: Option<f64>,
  /// Upper Y limit, including any margin applied when adding coordinates.
  max_y: Option<f64>,
  /// Lower Z limit, including any margin applied when adding coordinates.
  min_z: Option<f64>,
  /// Upper Z limit, including any margin applied when adding coordinates.
  max_z: Option<f64>,
}

impl XYZBounds {
  /// Margin subtracted from each minimum and added to each maximum.
  ///
  /// A small error in a computed point can grow into a much larger error in a bound.
  /// An inward error could exclude part of the shape. Expanding the box by a thousand
  /// resolution units lets the rest of the geometry retain its finer resolution.
  /// LUCENE-7290 describes how the geometry can magnify this error.
  const FUDGE_FACTOR: f64 = Vector::MINIMUM_RESOLUTION * 1e3;

  /// Creates an empty box. All six limits are initially absent.
  pub fn new() -> Self {
    Self::default()
  }

  /// Returns the lower X limit, or `None` if X has no recorded minimum.
  pub fn get_minimum_x(&self) -> Option<f64> {
    self.min_x
  }

  /// Returns the upper X limit, or `None` if X has no recorded maximum.
  pub fn get_maximum_x(&self) -> Option<f64> {
    self.max_x
  }

  /// Returns the lower Y limit, or `None` if Y has no recorded minimum.
  pub fn get_minimum_y(&self) -> Option<f64> {
    self.min_y
  }

  /// Returns the upper Y limit, or `None` if Y has no recorded maximum.
  pub fn get_maximum_y(&self) -> Option<f64> {
    self.max_y
  }

  /// Returns the lower Z limit, or `None` if Z has no recorded minimum.
  pub fn get_minimum_z(&self) -> Option<f64> {
    self.min_z
  }

  /// Returns the upper Z limit, or `None` if Z has no recorded maximum.
  pub fn get_maximum_z(&self) -> Option<f64> {
    self.max_z
  }

  /// Returns whether the lower X limit reaches the planet's minimum to within one
  /// resolution unit. An unset limit returns `false`.
  pub fn is_smallest_min_x(&self, planet_model: &PlanetModel) -> bool {
    let Some(min_x) = self.min_x else {
      return false;
    };
    // Padding can push a limit past the planet, so the difference is one-sided.
    min_x - planet_model.get_minimum_x_value() < Vector::MINIMUM_RESOLUTION
  }

  /// Returns whether the upper X limit reaches the planet's maximum to within one
  /// resolution unit. An unset limit returns `false`.
  pub fn is_largest_max_x(&self, planet_model: &PlanetModel) -> bool {
    let Some(max_x) = self.max_x else {
      return false;
    };
    planet_model.get_maximum_x_value() - max_x < Vector::MINIMUM_RESOLUTION
  }

  /// Returns whether the lower Y limit reaches the planet's minimum to within one
  /// resolution unit. An unset limit returns `false`.
  pub fn is_smallest_min_y(&self, planet_model: &PlanetModel) -> bool {
    let Some(min_y) = self.min_y else {
      return false;
    };
    min_y - planet_model.get_minimum_y_value() < Vector::MINIMUM_RESOLUTION
  }

  /// Returns whether the upper Y limit reaches the planet's maximum to within one
  /// resolution unit. An unset limit returns `false`.
  pub fn is_largest_max_y(&self, planet_model: &PlanetModel) -> bool {
    let Some(max_y) = self.max_y else {
      return false;
    };
    planet_model.get_maximum_y_value() - max_y < Vector::MINIMUM_RESOLUTION
  }

  /// Returns whether the lower Z limit reaches the planet's minimum to within one
  /// resolution unit. An unset limit returns `false`.
  pub fn is_smallest_min_z(&self, planet_model: &PlanetModel) -> bool {
    let Some(min_z) = self.min_z else {
      return false;
    };
    min_z - planet_model.get_minimum_z_value() < Vector::MINIMUM_RESOLUTION
  }

  /// Returns whether the upper Z limit reaches the planet's maximum to within one
  /// resolution unit. An unset limit returns `false`.
  pub fn is_largest_max_z(&self, planet_model: &PlanetModel) -> bool {
    let Some(max_z) = self.max_z else {
      return false;
    };
    planet_model.get_maximum_z_value() - max_z < Vector::MINIMUM_RESOLUTION
  }

  /// Returns `true` if either box has a corner inside or on the boundary of the other.
  ///
  /// Both boxes need all six limits. Two long, thin boxes can cross in the middle
  /// without either containing a corner of the other. This test returns `false` for
  /// that configuration.
  pub fn overlaps(&self, bounds: &XYZBounds) -> bool {
    // If the first test misses, the other box may still lie entirely inside this one.
    Self::is_corner_inside(self, bounds) || Self::is_corner_inside(bounds, self)
  }

  /// Tests corners of `one` against `other`, stopping at the first enclosed corner.
  fn is_corner_inside(one: &XYZBounds, other: &XYZBounds) -> bool {
    // A missing limit in either box leaves at least one axis undefined.
    let Some(min_x) = one.min_x else {
      return false;
    };
    let Some(max_x) = one.max_x else {
      return false;
    };
    let Some(min_y) = one.min_y else {
      return false;
    };
    let Some(max_y) = one.max_y else {
      return false;
    };
    let Some(min_z) = one.min_z else {
      return false;
    };
    let Some(max_z) = one.max_z else {
      return false;
    };
    let Some(other_min_x) = other.min_x else {
      return false;
    };
    let Some(other_max_x) = other.max_x else {
      return false;
    };
    let Some(other_min_y) = other.min_y else {
      return false;
    };
    let Some(other_max_y) = other.max_y else {
      return false;
    };
    let Some(other_min_z) = other.min_z else {
      return false;
    };
    let Some(other_max_z) = other.max_z else {
      return false;
    };

    // Keep the opposite corners of the target box together. All eight comparisons
    // can now use its six coordinates without checking for missing values again.
    let other = &(
      Vector::new(other_min_x, other_min_y, other_min_z),
      Vector::new(other_max_x, other_max_y, other_max_z),
    );
    // Visit the four corners at minimum Z first, alternating X before changing Y.
    Self::is_point_inside(other, min_x, min_y, min_z)
      || Self::is_point_inside(other, max_x, min_y, min_z)
      || Self::is_point_inside(other, min_x, max_y, min_z)
      || Self::is_point_inside(other, max_x, max_y, min_z)
      || Self::is_point_inside(other, min_x, min_y, max_z)
      || Self::is_point_inside(other, max_x, min_y, max_z)
      || Self::is_point_inside(other, min_x, max_y, max_z)
      || Self::is_point_inside(other, max_x, max_y, max_z)
  }

  /// Tests the three inclusive intervals defined by opposite corners of a complete box.
  fn is_point_inside((min, max): &(Vector, Vector), x: f64, y: f64, z: f64) -> bool {
    min.x <= x && max.x >= x && min.y <= y && max.y >= y && min.z <= z && max.z >= z
  }

  /// Expands `bounds` in place to contain this box, leaving `self` unchanged.
  ///
  /// The limits already include any margin applied when recording coordinates. Copying
  /// them directly avoids enlarging the box again on each merge.
  ///
  /// # Errors
  ///
  /// Returns `IllegalState` when a destination limit is present but the corresponding
  /// source limit is missing. A missing destination limit accepts the source as is,
  /// even if both are absent. Updates made before the first failed comparison remain
  /// in `bounds`.
  pub fn add_bounds(&self, bounds: &mut XYZBounds) -> Result<()> {
    // Process one limit at a time, maximum before minimum on each axis. Only an
    // existing destination limit requires a comparison with the source.
    if match bounds.max_x {
      None => true,
      Some(limit) => {
        self
          .max_x
          .ok_or_else(|| LuceneError::illegal_state("Missing max_x in XYZBounds"))?
          > limit
      },
    } {
      bounds.max_x = self.max_x;
    }
    if match bounds.min_x {
      None => true,
      Some(limit) => {
        self
          .min_x
          .ok_or_else(|| LuceneError::illegal_state("Missing min_x in XYZBounds"))?
          < limit
      },
    } {
      bounds.min_x = self.min_x;
    }
    if match bounds.max_y {
      None => true,
      Some(limit) => {
        self
          .max_y
          .ok_or_else(|| LuceneError::illegal_state("Missing max_y in XYZBounds"))?
          > limit
      },
    } {
      bounds.max_y = self.max_y;
    }
    if match bounds.min_y {
      None => true,
      Some(limit) => {
        self
          .min_y
          .ok_or_else(|| LuceneError::illegal_state("Missing min_y in XYZBounds"))?
          < limit
      },
    } {
      bounds.min_y = self.min_y;
    }
    if match bounds.max_z {
      None => true,
      Some(limit) => {
        self
          .max_z
          .ok_or_else(|| LuceneError::illegal_state("Missing max_z in XYZBounds"))?
          > limit
      },
    } {
      bounds.max_z = self.max_z;
    }
    if match bounds.min_z {
      None => true,
      Some(limit) => {
        self
          .min_z
          .ok_or_else(|| LuceneError::illegal_state("Missing min_z in XYZBounds"))?
          < limit
      },
    } {
      bounds.min_z = self.min_z;
    }
    Ok(())
  }
}

impl Bounds for XYZBounds {
  /// Allows a path node to merge its precomputed Cartesian limits.
  fn as_xyz_bounds_mut(&mut self) -> Option<&mut XYZBounds> {
    Some(self)
  }

  /// Records Cartesian extrema where `plane` cuts the planet's surface, subject to
  /// `bounds`. The plane can skip an axis once its limits span the planet.
  ///
  /// # Errors
  ///
  /// A failed membership test stops the calculation. Earlier updates are retained.
  fn add_plane<M: Membership + ?Sized>(
    &mut self,
    planet_model: &PlanetModel,
    plane: &Plane,
    bounds: &[&M],
  ) -> Result<&mut Self> {
    plane.record_xyz_bounds(planet_model, self, bounds)?;
    Ok(self)
  }

  /// Uses the constrained horizontal plane to obtain Cartesian extrema. The latitude
  /// alone does not specify how far the arc extends in X and Y.
  ///
  /// # Errors
  ///
  /// Propagates any membership error from the plane calculation.
  fn add_horizontal_plane<M: Membership + ?Sized>(
    &mut self,
    planet_model: &PlanetModel,
    _latitude: f64,
    horizontal_plane: &Plane,
    bounds: &[&M],
  ) -> Result<&mut Self> {
    self.add_plane(planet_model, horizontal_plane, bounds)
  }

  /// Uses the constrained vertical plane to obtain Cartesian extrema. The longitude
  /// alone does not specify how far the arc extends in Z.
  ///
  /// # Errors
  ///
  /// Propagates any membership error from the plane calculation.
  fn add_vertical_plane<M: Membership + ?Sized>(
    &mut self,
    planet_model: &PlanetModel,
    _longitude: f64,
    vertical_plane: &Plane,
    bounds: &[&M],
  ) -> Result<&mut Self> {
    self.add_plane(planet_model, vertical_plane, bounds)
  }

  /// Extends only the X limits using the point's X coordinate and its error margin.
  fn add_x_value(&mut self, point: &GeoPoint) -> &mut Self {
    self.add_x_value_double(point.x)
  }

  /// Extends only the Y limits using the point's Y coordinate and its error margin.
  fn add_y_value(&mut self, point: &GeoPoint) -> &mut Self {
    self.add_y_value_double(point.y)
  }

  /// Extends only the Z limits using the point's Z coordinate and its error margin.
  fn add_z_value(&mut self, point: &GeoPoint) -> &mut Self {
    self.add_z_value_double(point.z)
  }

  /// Includes intersections of the two planes with the planet, allowing for error in
  /// both plane offsets. If a candidate line misses the planet, the calculation sets
  /// all six limits to the planet's extrema.
  ///
  /// # Errors
  ///
  /// Propagates a failed membership test. Bounds from earlier lines remain in effect.
  fn add_intersection<M: Membership + ?Sized>(
    &mut self,
    planet_model: &PlanetModel,
    plane1: &Plane,
    plane2: &Plane,
    bounds: &[&M],
  ) -> Result<&mut Self> {
    plane1.record_xyz_bounds_with_plane(planet_model, self, plane2, bounds)?;
    Ok(self)
  }

  /// Adds all three coordinates in X, Y, Z order, applying the margin on each axis.
  fn add_point(&mut self, point: &GeoPoint) -> &mut Self {
    self
      .add_x_value(point)
      .add_y_value(point)
      .add_z_value(point)
  }

  /// A shape can span more than π in longitude without reaching the Cartesian extrema.
  /// The box stays unchanged.
  fn is_wide(&mut self) -> &mut Self {
    self
  }

  /// Leaves the box unchanged. A full turn in longitude can occur on a small polar cap.
  fn no_longitude_bound(&mut self) -> &mut Self {
    self
  }

  /// Leaves the Cartesian limits unchanged when the upper latitude bound is removed.
  fn no_top_latitude_bound(&mut self) -> &mut Self {
    self
  }

  /// Leaves the Cartesian limits unchanged when the lower latitude bound is removed.
  fn no_bottom_latitude_bound(&mut self) -> &mut Self {
    self
  }

  /// Replaces all six limits with the planet's exact extrema. This step applies no
  /// padding, and later coordinates can still extend the box.
  fn no_bound(&mut self, planet_model: &PlanetModel) -> &mut Self {
    self.min_x = Some(planet_model.get_minimum_x_value());
    self.max_x = Some(planet_model.get_maximum_x_value());
    self.min_y = Some(planet_model.get_minimum_y_value());
    self.max_y = Some(planet_model.get_maximum_y_value());
    self.min_z = Some(planet_model.get_minimum_z_value());
    self.max_z = Some(planet_model.get_maximum_z_value());
    self
  }
}

impl XYZBounds {
  /// Includes the interval from `x - FUDGE_FACTOR` through `x + FUDGE_FACTOR` and
  /// returns the updated box. The first X value establishes both limits.
  pub fn add_x_value_double(&mut self, x: f64) -> &mut Self {
    // Check each side separately. A new sample can move just one face of the box.
    let small = x - Self::FUDGE_FACTOR;
    if self.min_x.is_none_or(|v| v > small) {
      self.min_x = Some(small);
    }
    let large = x + Self::FUDGE_FACTOR;
    if self.max_x.is_none_or(|v| v < large) {
      self.max_x = Some(large);
    }
    self
  }

  /// Includes the interval from `y - FUDGE_FACTOR` through `y + FUDGE_FACTOR` and
  /// returns the updated box. The first Y value establishes both limits.
  pub fn add_y_value_double(&mut self, y: f64) -> &mut Self {
    let small = y - Self::FUDGE_FACTOR;
    if self.min_y.is_none_or(|v| v > small) {
      self.min_y = Some(small);
    }
    let large = y + Self::FUDGE_FACTOR;
    if self.max_y.is_none_or(|v| v < large) {
      self.max_y = Some(large);
    }
    self
  }

  /// Includes the interval from `z - FUDGE_FACTOR` through `z + FUDGE_FACTOR` and
  /// returns the updated box. The first Z value establishes both limits.
  pub fn add_z_value_double(&mut self, z: f64) -> &mut Self {
    let small = z - Self::FUDGE_FACTOR;
    if self.min_z.is_none_or(|v| v > small) {
      self.min_z = Some(small);
    }
    let large = z + Self::FUDGE_FACTOR;
    if self.max_z.is_none_or(|v| v < large) {
      self.max_z = Some(large);
    }
    self
  }

  /// Returns whether the tip of `v` lies in the box, including its faces, edges and corners.
  pub fn is_within(&self, v: &Vector) -> bool {
    self.is_within_xyz(v.x, v.y, v.z)
  }

  /// Returns `true` only if every coordinate is between its two limits, inclusively.
  /// A missing limit makes the test fail, even for a point inside all known intervals.
  pub fn is_within_xyz(&self, x: f64, y: f64, z: f64) -> bool {
    self.min_x.is_some_and(|v| x >= v)
      && self.max_x.is_some_and(|v| x <= v)
      && self.min_y.is_some_and(|v| y >= v)
      && self.max_y.is_some_and(|v| y <= v)
      && self.min_z.is_some_and(|v| z >= v)
      && self.max_z.is_some_and(|v| z <= v)
  }
}

impl fmt::Display for XYZBounds {
  /// Lists each axis's minimum followed by its maximum, using `null` for missing values.
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let value = |v: Option<f64>| v.map_or_else(|| "null".to_owned(), format_java_float);
    write!(
      f,
      "XYZBounds: [xmin={} xmax={} ymin={} ymax={} zmin={} zmax={}]",
      value(self.min_x),
      value(self.max_x),
      value(self.min_y),
      value(self.max_y),
      value(self.min_z),
      value(self.max_z)
    )
  }
}
