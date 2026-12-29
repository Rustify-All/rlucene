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
use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::format_java_float;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::PlanetModel;
use std::f64::consts::PI;
use std::fmt;
use std::hash::{Hash, Hasher};

/// A Cartesian vector in three dimensions.
///
/// Equality compares the three coordinates exactly. Use
/// [`is_numerically_identical`](Self::is_numerically_identical) to allow for rounding error.
///
/// This API is experimental.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vector {
  /// The x component, along the equator at longitude 0° in planet coordinates.
  pub x: f64,
  /// The y component, along the equator at longitude 90° east in planet coordinates.
  pub y: f64,
  /// The z component, along the polar axis toward the north pole.
  pub z: f64,
}

impl Vector {
  /// A magnitude below this threshold is effectively zero.
  pub const MINIMUM_RESOLUTION: f64 = 1.0e-12;
  /// Angular resolution in radians, equal to π times [`Self::MINIMUM_RESOLUTION`].
  pub const MINIMUM_ANGULAR_RESOLUTION: f64 = PI * Self::MINIMUM_RESOLUTION;
  /// Squared resolution for comparisons that avoid taking a square root.
  pub const MINIMUM_RESOLUTION_SQUARED: f64 = Self::MINIMUM_RESOLUTION * Self::MINIMUM_RESOLUTION;
  /// Cubed resolution for quantities that scale with the cube of a length.
  pub const MINIMUM_RESOLUTION_CUBED: f64 =
    Self::MINIMUM_RESOLUTION_SQUARED * Self::MINIMUM_RESOLUTION;

  /// Use half the plane tolerance so subsequent calculations can absorb rounding error.
  const MINIMUM_GRAM_SCHMIDT_ENVELOPE: f64 = Self::MINIMUM_RESOLUTION * 0.5;

  /// Creates a vector from Cartesian coordinates without normalizing it.
  pub const fn new(x: f64, y: f64, z: f64) -> Self {
    Self { x, y, z }
  }

  /// Returns the unit normal in the direction of `a × (bx, by, bz)`.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the cross product has zero magnitude or refinement fails.
  pub fn from_cross_product_with_xyz(a: &Vector, bx: f64, by: f64, bz: f64) -> Result<Self> {
    Self::from_cross_product_xyz(a.x, a.y, a.z, bx, by, bz)
  }

  /// Computes a unit normal to the plane through the origin and the two given points.
  ///
  /// The cross product of `(ax, ay, az)` and `(bx, by, bz)` fixes the orientation.
  /// Gram-Schmidt refinement makes the normal perpendicular to both inputs within
  /// half of [`Self::MINIMUM_RESOLUTION`].
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the cross product has zero magnitude, as with
  /// parallel or zero vectors, or if refinement fails to converge.
  pub fn from_cross_product_xyz(
    ax: f64,
    ay: f64,
    az: f64,
    bx: f64,
    by: f64,
    bz: f64,
  ) -> Result<Self> {
    // Start with the cross product. For nearly parallel inputs, cancellation can
    // leave a normal whose plane misses one of the two points.
    // For a × b, use (ay*bz - az*by, az*bx - ax*bz, ax*by - ay*bx).
    // Refine the result with https://en.wikipedia.org/wiki/Gram%E2%80%93Schmidt_process
    let this_x = ay * bz - az * by;
    let this_y = az * bx - ax * bz;
    let this_z = ax * by - ay * bx;
    let magnitude = Self::magnitude_xyz(this_x, this_y, this_z);
    if magnitude == 0.0 {
      return Err(LuceneError::illegal_argument(
        "Degenerate/parallel vector constructed",
      ));
    }
    let inverse_magnitude = 1.0 / magnitude;
    let mut normalize_x = this_x * inverse_magnitude;
    let mut normalize_y = this_y * inverse_magnitude;
    let mut normalize_z = this_z * inverse_magnitude;

    // Check both dot products because correcting one can change the other.
    let mut i = 0;
    loop {
      let current_dot_prod_a = ax * normalize_x + ay * normalize_y + az * normalize_z;
      let current_dot_prod_b = bx * normalize_x + by * normalize_y + bz * normalize_z;
      if current_dot_prod_a.abs() < Self::MINIMUM_GRAM_SCHMIDT_ENVELOPE
        && current_dot_prod_b.abs() < Self::MINIMUM_GRAM_SCHMIDT_ENVELOPE
      {
        break;
      }
      // Correct the larger absolute error first, choosing the second input on a tie.
      let (current_vector_x, current_vector_y, current_vector_z, current_dot_prod) =
        if current_dot_prod_a.abs() > current_dot_prod_b.abs() {
          (ax, ay, az, current_dot_prod_a)
        } else {
          (bx, by, bz, current_dot_prod_b)
        };
      // Update the normal by `n -= (n · v) v` and restore unit length.
      normalize_x -= current_dot_prod * current_vector_x;
      normalize_y -= current_dot_prod * current_vector_y;
      normalize_z -= current_dot_prod * current_vector_z;
      let corrected_magnitude = Self::magnitude_xyz(normalize_x, normalize_y, normalize_z);
      let inverse_corrected_magnitude = 1.0 / corrected_magnitude;
      normalize_x *= inverse_corrected_magnitude;
      normalize_y *= inverse_corrected_magnitude;
      normalize_z *= inverse_corrected_magnitude;
      // Bound the work if rounding prevents convergence.
      if i > 10 {
        return Err(LuceneError::illegal_argument(
          "Plane could not be constructed! Could not find a normal vector.",
        ));
      }
      i += 1;
    }
    Ok(Self {
      x: normalize_x,
      y: normalize_y,
      z: normalize_z,
    })
  }

  /// Returns the unit normal in the direction of `a × b`. Swapping the inputs
  /// reverses the normal.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the cross product has zero magnitude or refinement fails.
  pub fn from_cross_product(a: &Vector, b: &Vector) -> Result<Self> {
    Self::from_cross_product_with_xyz(a, b.x, b.y, b.z)
  }

  /// Returns the Euclidean length `sqrt(x² + y² + z²)`.
  pub fn magnitude_xyz(x: f64, y: f64, z: f64) -> f64 {
    (x * x + y * y + z * z).sqrt()
  }
}

/// Vector operations that use the magnitude supplied by the concrete type.
///
/// A point can reuse the magnitude computed when it was placed on the planet surface.
pub trait VectorBase: Sized {
  /// Borrows the Cartesian components used in vector operations.
  fn vector(&self) -> &Vector;

  /// Returns a unit vector in the same direction, or `None` if the magnitude
  /// is less than [`Vector::MINIMUM_RESOLUTION`].
  fn normalize(&self) -> Option<Vector> {
    let denom = self.magnitude();
    if denom < Vector::MINIMUM_RESOLUTION {
      return None;
    }
    let norm_factor = 1.0 / denom;
    let v = self.vector();
    Some(Vector::new(
      v.x * norm_factor,
      v.y * norm_factor,
      v.z * norm_factor,
    ))
  }

  /// Returns the length of this vector, computed from its components by default.
  fn magnitude(&self) -> f64 {
    let v = self.vector();
    Vector::magnitude_xyz(v.x, v.y, v.z)
  }
}

impl VectorBase for Vector {
  /// Borrows the vector without copying its components.
  fn vector(&self) -> &Vector {
    self
  }
}

impl Vector {
  /// Tests whether `point` lies in the plane through the origin, `a`, and `b`.
  ///
  /// The absolute dot product with the unit normal must be less than
  /// [`Self::MINIMUM_RESOLUTION`]. If the computed cross product has zero magnitude,
  /// the test returns `true` for every point.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the normal cannot be refined to the required precision.
  pub fn cross_product_evaluate_is_zero(a: &Vector, b: &Vector, point: &Vector) -> Result<bool> {
    // Refine the normal inline so the test needs no intermediate vector.
    let this_x = a.y * b.z - a.z * b.y;
    let this_y = a.z * b.x - a.x * b.z;
    let this_z = a.x * b.y - a.y * b.x;
    let magnitude = Self::magnitude_xyz(this_x, this_y, this_z);
    if magnitude == 0.0 {
      // A zero cross product gives a zero dot product for every point.
      return Ok(true);
    }
    let inverse_magnitude = 1.0 / magnitude;
    let mut normalize_x = this_x * inverse_magnitude;
    let mut normalize_y = this_y * inverse_magnitude;
    let mut normalize_z = this_z * inverse_magnitude;

    // Close points may need a Gram-Schmidt correction before testing the plane.
    let mut i = 0;
    loop {
      let current_dot_prod_a = a.x * normalize_x + a.y * normalize_y + a.z * normalize_z;
      let current_dot_prod_b = b.x * normalize_x + b.y * normalize_y + b.z * normalize_z;
      if current_dot_prod_a.abs() < Self::MINIMUM_GRAM_SCHMIDT_ENVELOPE
        && current_dot_prod_b.abs() < Self::MINIMUM_GRAM_SCHMIDT_ENVELOPE
      {
        break;
      }
      // Use the input with the larger absolute dot product.
      let (current_vector_x, current_vector_y, current_vector_z, current_dot_prod) =
        if current_dot_prod_a.abs() > current_dot_prod_b.abs() {
          (a.x, a.y, a.z, current_dot_prod_a)
        } else {
          (b.x, b.y, b.z, current_dot_prod_b)
        };
      // Apply the correction and restore unit length before checking both inputs again.
      normalize_x -= current_dot_prod * current_vector_x;
      normalize_y -= current_dot_prod * current_vector_y;
      normalize_z -= current_dot_prod * current_vector_z;
      let corrected_magnitude = Self::magnitude_xyz(normalize_x, normalize_y, normalize_z);
      let inverse_corrected_magnitude = 1.0 / corrected_magnitude;
      normalize_x *= inverse_corrected_magnitude;
      normalize_y *= inverse_corrected_magnitude;
      normalize_z *= inverse_corrected_magnitude;
      // Bound the work if rounding prevents convergence.
      if i > 10 {
        return Err(LuceneError::illegal_argument(
          "Plane could not be constructed! Could not find a normal vector.",
        ));
      }
      i += 1;
    }
    // Use the full plane tolerance when testing the third point.
    Ok(
      (normalize_x * point.x + normalize_y * point.y + normalize_z * point.z).abs()
        < Self::MINIMUM_RESOLUTION,
    )
  }

  /// Returns the dot product of this vector and `v`.
  pub fn dot_product(&self, v: &Vector) -> f64 {
    self.x * v.x + self.y * v.y + self.z * v.z
  }

  /// Returns the dot product with the vector given by `(x, y, z)`.
  pub fn dot_product_xyz(&self, x: f64, y: f64, z: f64) -> f64 {
    self.x * x + self.y * y + self.z * z
  }

  /// Tests whether the point at the tip of this vector satisfies every supplied bound.
  ///
  /// Checks `bounds` before `more_bounds`, skips `None` entries, and stops at the
  /// first bound that excludes the point or returns an error.
  pub fn is_within<B: Membership + ?Sized, M: Membership + ?Sized>(
    &self,
    bounds: &[Option<&B>],
    more_bounds: &[Option<&M>],
  ) -> Result<bool> {
    // eprintln!("Checking bounds for {self:?}");
    for bound in bounds {
      if let Some(bound) = bound
        && !bound.is_within_vector(self)?
      {
        // eprintln!("Outside bound {bound:p}");
        return Ok(false);
      }
    }
    for bound in more_bounds {
      if let Some(bound) = bound
        && !bound.is_within_vector(self)?
      {
        // eprintln!("Outside additional bound {bound:p}");
        return Ok(false);
      }
    }
    // eprintln!("Within all bounds");
    Ok(true)
  }

  /// Expresses this point relative to a new origin by subtracting the three offsets.
  pub fn translate(&self, x_offset: f64, y_offset: f64, z_offset: f64) -> Self {
    Self::new(self.x - x_offset, self.y - y_offset, self.z - z_offset)
  }

  /// Rotates in the xy plane by `angle` radians. A positive angle turns +x toward +y.
  pub fn rotate_xy(&self, angle: f64) -> Self {
    self.rotate_xy_sin_cos(pxfm::f_sin(angle), pxfm::f_cos(angle))
  }

  /// Rotates in the xy plane using the sine and cosine of the angle, leaving z unchanged.
  pub fn rotate_xy_sin_cos(&self, sin_angle: f64, cos_angle: f64) -> Self {
    Self::new(
      self.x * cos_angle - self.y * sin_angle,
      self.x * sin_angle + self.y * cos_angle,
      self.z,
    )
  }

  /// Rotates in the xz plane by `angle` radians. A positive angle turns +x toward +z.
  pub fn rotate_xz(&self, angle: f64) -> Self {
    self.rotate_xz_sin_cos(pxfm::f_sin(angle), pxfm::f_cos(angle))
  }

  /// Rotates in the xz plane using the sine and cosine of the angle, leaving y unchanged.
  pub fn rotate_xz_sin_cos(&self, sin_angle: f64, cos_angle: f64) -> Self {
    Self::new(
      self.x * cos_angle - self.z * sin_angle,
      self.y,
      self.x * sin_angle + self.z * cos_angle,
    )
  }

  /// Rotates in the zy plane by `angle` radians. A positive angle turns +z toward +y.
  pub fn rotate_zy(&self, angle: f64) -> Self {
    self.rotate_zy_sin_cos(pxfm::f_sin(angle), pxfm::f_cos(angle))
  }

  /// Rotates in the zy plane using the sine and cosine of the angle, leaving x unchanged.
  pub fn rotate_zy_sin_cos(&self, sin_angle: f64, cos_angle: f64) -> Self {
    Self::new(
      self.x,
      self.z * sin_angle + self.y * cos_angle,
      self.z * cos_angle - self.y * sin_angle,
    )
  }

  /// Returns the squared straight-line distance to `v`.
  ///
  /// For points on a sphere this increases monotonically with angular separation
  /// up to π radians, so squared distances suffice for ordering points.
  pub fn linear_distance_squared(&self, v: &Vector) -> f64 {
    let delta_x = self.x - v.x;
    let delta_y = self.y - v.y;
    let delta_z = self.z - v.z;
    delta_x * delta_x + delta_y * delta_y + delta_z * delta_z
  }

  /// Returns the squared straight-line distance to the point `(x, y, z)`.
  /// On a sphere this increases monotonically with angular separation up to π.
  pub fn linear_distance_squared_xyz(&self, x: f64, y: f64, z: f64) -> f64 {
    let delta_x = self.x - x;
    let delta_y = self.y - y;
    let delta_z = self.z - z;
    delta_x * delta_x + delta_y * delta_y + delta_z * delta_z
  }

  /// Returns the straight-line distance to `v` in the units of the coordinates.
  ///
  /// On the unit sphere this is the chord length `2 sin(θ / 2)` for an angular
  /// separation of `θ` radians.
  /// It increases monotonically up to π radians.
  pub fn linear_distance(&self, v: &Vector) -> f64 {
    self.linear_distance_squared(v).sqrt()
  }

  /// Returns the straight-line distance to `(x, y, z)` in the units of the coordinates.
  /// On a sphere this increases monotonically with angular separation up to π.
  pub fn linear_distance_xyz(&self, x: f64, y: f64, z: f64) -> f64 {
    self.linear_distance_squared_xyz(x, y, z).sqrt()
  }

  /// Returns the squared length of `self * (self · v) - v`.
  ///
  /// For a unit `self`, this is the squared perpendicular distance from `v` to
  /// the line through the origin in this vector's direction.
  /// For two unit vectors this increases with angular separation up to π/2.
  pub fn normal_distance_squared(&self, v: &Vector) -> f64 {
    let t = self.dot_product(v);
    let delta_x = self.x * t - v.x;
    let delta_y = self.y * t - v.y;
    let delta_z = self.z * t - v.z;
    delta_x * delta_x + delta_y * delta_y + delta_z * delta_z
  }

  /// Computes [`Self::normal_distance_squared`] for the point `(x, y, z)`.
  /// For two unit vectors the result increases with angular separation up to π/2.
  pub fn normal_distance_squared_xyz(&self, x: f64, y: f64, z: f64) -> f64 {
    let t = self.dot_product_xyz(x, y, z);
    let delta_x = self.x * t - x;
    let delta_y = self.y * t - y;
    let delta_z = self.z * t - z;
    delta_x * delta_x + delta_y * delta_y + delta_z * delta_z
  }

  /// For a unit `self`, returns the perpendicular distance from `v` to the line
  /// through the origin along this vector.
  ///
  /// For two unit vectors separated by an angle `θ`, the result is `sin(θ)`.
  /// It increases with angular separation only up to π/2 radians.
  pub fn normal_distance(&self, v: &Vector) -> f64 {
    self.normal_distance_squared(v).sqrt()
  }

  /// Computes [`Self::normal_distance`] for the point `(x, y, z)`.
  /// For two unit vectors the result increases with angular separation up to π/2.
  pub fn normal_distance_xyz(&self, x: f64, y: f64, z: f64) -> f64 {
    self.normal_distance_squared_xyz(x, y, z).sqrt()
  }

  /// Tests whether the squared distance to `(other_x, other_y, other_z)`
  /// is less than [`Self::MINIMUM_RESOLUTION_SQUARED`].
  pub fn is_numerically_identical_xyz(&self, other_x: f64, other_y: f64, other_z: f64) -> bool {
    let delta_x = self.x - other_x;
    let delta_y = self.y - other_y;
    let delta_z = self.z - other_z;
    delta_x * delta_x + delta_y * delta_y + delta_z * delta_z < Self::MINIMUM_RESOLUTION_SQUARED
  }

  /// Tests whether the Euclidean distance to `other` is less than
  /// [`Self::MINIMUM_RESOLUTION`].
  pub fn is_numerically_identical(&self, other: &Vector) -> bool {
    let delta_x = self.x - other.x;
    let delta_y = self.y - other.y;
    let delta_z = self.z - other.z;
    delta_x * delta_x + delta_y * delta_y + delta_z * delta_z < Self::MINIMUM_RESOLUTION_SQUARED
  }

  /// Tests whether the squared magnitude of the cross product with
  /// `(other_x, other_y, other_z)` is less than [`Self::MINIMUM_RESOLUTION_SQUARED`].
  pub fn is_parallel_xyz(&self, other_x: f64, other_y: f64, other_z: f64) -> bool {
    let this_x = self.y * other_z - self.z * other_y;
    let this_y = self.z * other_x - self.x * other_z;
    let this_z = self.x * other_y - self.y * other_x;
    this_x * this_x + this_y * this_y + this_z * this_z < Self::MINIMUM_RESOLUTION_SQUARED
  }

  /// Tests whether the cross product with `other` has magnitude below
  /// [`Self::MINIMUM_RESOLUTION`]. Opposite directions and zero vectors pass this test.
  pub fn is_parallel(&self, other: &Vector) -> bool {
    let this_x = self.y * other.z - self.z * other.y;
    let this_y = self.z * other.x - self.x * other.z;
    let this_z = self.x * other.y - self.y * other.x;
    this_x * this_x + this_y * this_y + this_z * this_z < Self::MINIMUM_RESOLUTION_SQUARED
  }

  /// Returns the scale factor that places the unit vector `(x, y, z)` on the ellipsoid.
  ///
  /// With `r = planet_model.xy_scaling` and `s = planet_model.z_scaling`, the
  /// factor is `1 / sqrt((x² + y²) / r² + z² / s²)`.
  pub fn compute_desired_ellipsoid_magnitude(
    planet_model: &PlanetModel,
    x: f64,
    y: f64,
    z: f64,
  ) -> f64 {
    1.0
      / (x * x * planet_model.inverse_xy_scaling_squared
        + y * y * planet_model.inverse_xy_scaling_squared
        + z * z * planet_model.inverse_z_scaling_squared)
        .sqrt()
  }

  /// Returns the magnitude of a surface point given the z component of its unit direction.
  ///
  /// Rotational symmetry about the polar axis allows the substitution `x² + y² = 1 - z²`.
  /// For latitude `φ`, pass `sin(φ)` as `z`.
  pub fn compute_desired_ellipsoid_magnitude_z(planet_model: &PlanetModel, z: f64) -> f64 {
    1.0
      / ((1.0 - z * z) * planet_model.inverse_xy_scaling_squared
        + z * z * planet_model.inverse_z_scaling_squared)
        .sqrt()
  }

  /// Returns the 32-bit hash of the x, y, and z bit patterns in that order.
  /// It canonicalizes NaNs and preserves the sign of zero.
  pub fn hash_code(&self) -> i32 {
    let temp = BitUtil::double_to_long_bits(self.x) as u64;
    let mut result = (temp ^ (temp >> 32)) as i32;
    let temp = BitUtil::double_to_long_bits(self.y) as u64;
    result = result
      .wrapping_mul(31)
      .wrapping_add((temp ^ (temp >> 32)) as i32);
    let temp = BitUtil::double_to_long_bits(self.z) as u64;
    result
      .wrapping_mul(31)
      .wrapping_add((temp ^ (temp >> 32)) as i32)
  }
}

impl Hash for Vector {
  /// Hashes both signs of zero identically to match component-wise equality.
  fn hash<H: Hasher>(&self, state: &mut H) {
    CoreHelper::hash_bits_f64_for_primitive_eq(self.x).hash(state);
    CoreHelper::hash_bits_f64_for_primitive_eq(self.y).hash(state);
    CoreHelper::hash_bits_f64_for_primitive_eq(self.z).hash(state);
  }
}

impl fmt::Display for Vector {
  /// Formats the components as `[X=x, Y=y, Z=z]`.
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "[X={}, Y={}, Z={}]",
      format_java_float(self.x),
      format_java_float(self.y),
      format_java_float(self.z)
    )
  }
}
