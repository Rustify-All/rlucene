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
use super::bounds::Bounds;
use super::geo_point::GeoPoint;
use super::lat_lon_bounds::LatLonBounds;
use super::membership::Membership;
use super::planet_model::PlanetModel;
use super::vector::{Vector, VectorBase};
use super::xyz_bounds::XYZBounds;
use crate::core::util::CoreHelper;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::format_java_float;
use std::convert::Infallible;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;

/// A plane with equation `A*x + B*y + C*z + D = 0`.
///
/// The normal `(A, B, C)` determines the orientation. A plane through the
/// planet's center has `D = 0`. For a unit normal, evaluating the equation
/// gives the signed perpendicular distance from a point to the plane.
///
/// Three constructions are common in surface geometry. Two points and the
/// origin determine a [central plane](Self::from_points). A parallel of latitude
/// lies in a [horizontal plane](Self::horizontal) at constant Z. A meridian lies
/// in a [vertical plane](Self::vertical) containing the Z axis and an XY position.
///
/// This API is experimental.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
  /// The normal `(A, B, C)`, also accessible through the vector operations on this plane.
  pub vector: Vector,
  /// The constant `D` in the plane equation.
  pub d: f64,
}

impl Deref for Plane {
  type Target = Vector;
  fn deref(&self) -> &Vector {
    &self.vector
  }
}

impl VectorBase for Plane {
  fn vector(&self) -> &Vector {
    &self.vector
  }
}

// An empty list never evaluates a constraint. Infallible gives NO_BOUNDS a concrete
// element type even when there is no other argument from which to infer it.
impl Membership for Infallible {
  fn is_within(&self, _x: f64, _y: f64, _z: f64) -> Result<bool> {
    match *self {}
  }
}

impl Plane {
  /// An empty slice for an intersection test with no known boundary points.
  pub const NO_POINTS: &'static [GeoPoint] = &[];
  /// An empty slice that imposes no restrictions on candidate points.
  pub const NO_BOUNDS: &'static [&'static Infallible] = &[];
  /// The XZ plane, with normal along the Y axis.
  pub const NORMAL_Y_PLANE: Self = Self::new(0.0, 1.0, 0.0, 0.0);
  /// The YZ plane, with normal along the X axis.
  pub const NORMAL_X_PLANE: Self = Self::new(1.0, 0.0, 0.0, 0.0);
  /// The XY plane, with normal along the Z axis.
  pub const NORMAL_Z_PLANE: Self = Self::new(0.0, 0.0, 1.0, 0.0);

  /// Constructs a plane from its four coefficients without normalizing them.
  pub const fn new(a: f64, b: f64, c: f64, d: f64) -> Self {
    Self {
      vector: Vector::new(a, b, c),
      d,
    }
  }

  /// Constructs the plane through the origin, `a` and `(bx, by, bz)`.
  ///
  /// The unit normal points along the cross product in that order.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the cross product has zero length or its
  /// normal cannot be refined to the required precision.
  pub fn from_point_xyz(a: &Vector, bx: f64, by: f64, bz: f64) -> Result<Self> {
    Ok(Self {
      vector: Vector::from_cross_product_with_xyz(a, bx, by, bz)?,
      d: 0.0,
    })
  }

  /// Constructs the plane through the origin and the points `a` and `b`.
  ///
  /// The unit normal points along `a × b`. Reversing the arguments reverses
  /// the normal while preserving the plane.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the points and the origin are collinear or
  /// the normal cannot be refined to the required precision.
  pub fn from_points(a: &Vector, b: &Vector) -> Result<Self> {
    Ok(Self {
      vector: Vector::from_cross_product(a, b)?,
      d: 0.0,
    })
  }

  /// Constructs a horizontal plane at the latitude whose sine is `sin_lat`.
  ///
  /// The height is the sine of the latitude times the radius of `planet_model`
  /// in that direction. On the unit sphere the height is simply `sin_lat`.
  pub fn horizontal(planet_model: &PlanetModel, sin_lat: f64) -> Self {
    Self::new(
      0.0,
      0.0,
      1.0,
      -sin_lat * Vector::compute_desired_ellipsoid_magnitude_z(planet_model, sin_lat),
    )
  }

  /// Constructs the vertical plane through the Z axis and `(x, y, 0)`.
  ///
  /// The normal `(y, -x, 0)` retains the length of the XY projection.
  pub fn vertical(x: f64, y: f64) -> Self {
    Self::new(y, -x, 0.0, 0.0)
  }

  /// Uses `v` as the normal and `d` as the constant term of the plane equation.
  pub fn from_vector(v: &Vector, d: f64) -> Self {
    Self { vector: *v, d }
  }

  /// Constructs a parallel plane just far enough away to distinguish numerically.
  ///
  /// When `above` is true, increases `D` by [the minimum resolution](Vector::MINIMUM_RESOLUTION)
  /// and rounds to the next larger representable value. Otherwise decreases `D`
  /// and rounds to the next smaller value. The normal stays fixed.
  pub fn parallel(base_plane: &Plane, above: bool) -> Self {
    Self::new(
      base_plane.x,
      base_plane.y,
      base_plane.z,
      if above {
        (base_plane.d + Vector::MINIMUM_RESOLUTION).next_up()
      } else {
        (base_plane.d - Vector::MINIMUM_RESOLUTION).next_down()
      },
    )
  }

  /// Constructs a plane through the origin and `m` perpendicular to `plane`.
  ///
  /// The supplied plane must contain `m`. The new normal is perpendicular
  /// both to `m` and to the supplied normal.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the denominators cannot be ordered to
  /// select a system of equations.
  ///
  /// # Panics
  ///
  /// With debug assertions enabled, panics if `m` does not lie on `plane`.
  pub fn construct_perpendicular_center_plane_one_point(plane: &Plane, m: &Vector) -> Result<Self> {
    // The original plane contains M. Its normal is n0 = (A0, B0, C0).
    debug_assert!(plane.evaluate_is_zero(m));

    let a0 = plane.x;
    let b0 = plane.y;
    let c0 = plane.z;

    // The second plane contains the origin, so D1 is zero in exact arithmetic.
    // Its unit normal n1 = (A1, B1, C1) must satisfy both equations
    //   A1*Mx + B1*My + C1*Mz = 0
    // A unit normal also requires A1² + B1² + C1² = 1.
    //   A0*A1 + B0*B1 + C0*C1 = 0.
    //
    // Fix one component of n1 at 1 before normalizing. Choose the largest
    // absolute determinant, then use the larger coordinate for back substitution.
    let a1_denom = c0 * m.y - b0 * m.z;
    let b1_denom = c0 * m.x - a0 * m.z;
    let c1_denom = b0 * m.x - a0 * m.y;

    let a1;
    let b1;
    let c1;

    if a1_denom.abs() >= b1_denom.abs() && a1_denom.abs() >= c1_denom.abs() {
      a1 = 1.0;
      if m.y.abs() >= m.z.abs() {
        // With A1 = 1, eliminate B1 using B1*My = -Mx - C1*Mz.
        // Substitution in n0 · n1 = 0 gives
        //   C1*(C0*My - B0*Mz) = B0*Mx - A0*My.
        c1 = (b0 * m.x - a0 * m.y) / a1_denom;
        b1 = (-m.x - c1 * m.z) / m.y;
      } else {
        // Eliminate C1 instead using C1*Mz = -Mx - B1*My.
        //   B1*(C0*My - B0*Mz) = A0*Mz - C0*Mx.
        b1 = (a0 * m.z - c0 * m.x) / a1_denom;
        c1 = (-m.x - b1 * m.y) / m.z;
      }
    } else if b1_denom.abs() >= a1_denom.abs() && b1_denom.abs() >= c1_denom.abs() {
      b1 = 1.0;
      if m.x.abs() >= m.z.abs() {
        // With B1 = 1, eliminate A1 using A1*Mx = -My - C1*Mz.
        //   C1*(C0*Mx - A0*Mz) = A0*My - B0*Mx.
        c1 = (a0 * m.y - b0 * m.x) / b1_denom;
        a1 = (-m.y - c1 * m.z) / m.x;
      } else {
        // Eliminate C1 instead using C1*Mz = -My - A1*Mx.
        //   A1*(C0*Mx - A0*Mz) = B0*Mz - C0*My.
        a1 = (b0 * m.z - c0 * m.y) / b1_denom;
        c1 = (-m.y - a1 * m.x) / m.z;
      }
    } else if c1_denom.abs() >= a1_denom.abs() && c1_denom.abs() >= b1_denom.abs() {
      c1 = 1.0;
      if m.x.abs() >= m.y.abs() {
        // With C1 = 1, eliminate A1 using A1*Mx = -Mz - B1*My.
        //   B1*(B0*Mx - A0*My) = A0*Mz - C0*Mx.
        b1 = (a0 * m.z - c0 * m.x) / c1_denom;
        a1 = (-m.z - b1 * m.y) / m.x;
      } else {
        // Eliminate B1 instead using B1*My = -Mz - A1*Mx.
        //   A1*(B0*Mx - A0*My) = C0*My - B0*Mz.
        a1 = (c0 * m.y - b0 * m.z) / c1_denom;
        b1 = (-m.z - a1 * m.x) / m.y;
      }
    } else {
      return Err(LuceneError::illegal_argument(
        "Cannot find perpendicular plane as requested",
      ));
    }

    // Normalize first, then compute D1 from M to account for rounding.
    let norm_factor = 1.0 / (a1 * a1 + b1 * b1 + c1 * c1).sqrt();
    let v = Vector::new(a1 * norm_factor, b1 * norm_factor, c1 * norm_factor);
    let rval = Self::from_vector(&v, -(v.x * m.x + v.y * m.y + v.z * m.z));
    Ok(rval)
  }

  /// Constructs the plane through `m` and `n` perpendicular to the plane
  /// they form with the origin.
  ///
  /// The second plane can have a nonzero offset. This construction places a
  /// path end through both boundary points even on an ellipsoidal planet.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the central plane cannot be constructed,
  /// the points are numerically identical or no system of equations can be chosen.
  ///
  /// # Panics
  ///
  /// Debug assertions check that the resulting plane contains `n` and is
  /// perpendicular to the central plane within the minimum resolution.
  pub fn construct_perpendicular_center_plane_two_points(m: &Vector, n: &Vector) -> Result<Self> {
    let center_plane = Self::from_points(m, n)?;

    // The first plane has normal n0 = (A0, B0, C0) and passes through the origin.

    let a0 = center_plane.x;
    let b0 = center_plane.y;
    let c0 = center_plane.z;

    // For the second plane, n1 · M + D1 = n1 · N + D1 = 0.
    // Subtract the two equations to eliminate D1. Writing (dx, dy, dz) = M - N,
    // the remaining conditions on the normal n1 = (A1, B1, C1) are
    //   A1*dx + B1*dy + C1*dz = 0
    //   A0*A1 + B0*B1 + C0*C1 = 0.
    // After normalizing n1 we can recover D1 from either point.
    // Normalize the solution so A1² + B1² + C1² = 1.

    let x_diff = m.x - n.x;
    let y_diff = m.y - n.y;
    let z_diff = m.z - n.z;

    if x_diff * x_diff + y_diff * y_diff + z_diff * z_diff < Vector::MINIMUM_RESOLUTION_SQUARED {
      return Err(LuceneError::illegal_argument(
        "Chosen points are numerically identical",
      ));
    }

    let a1;
    let b1;
    let c1;
    // Choose the largest absolute determinant to decide which component to set
    // to 1. For the other two components, divide by the larger coordinate difference
    // when substituting back into the first equation.
    let a1_choice = c0 * y_diff - b0 * z_diff;
    let b1_choice = c0 * x_diff - a0 * z_diff;
    let c1_choice = b0 * x_diff - a0 * y_diff;
    if a1_choice.abs() >= b1_choice.abs() && a1_choice.abs() >= c1_choice.abs() {
      // println!("Choosing A1 = 1");
      // A1 = 1 leaves B1*dy + C1*dz = -dx and B0*B1 + C0*C1 = -A0.
      a1 = 1.0;
      if y_diff.abs() >= z_diff.abs() {
        // Eliminating B1 gives C1*(C0*dy - B0*dz) = B0*dx - A0*dy.
        c1 = (b0 * x_diff - a0 * y_diff) / a1_choice;
        b1 = (-c1 * z_diff - x_diff) / y_diff;
      } else {
        // Eliminating C1 gives B1*(C0*dy - B0*dz) = A0*dz - C0*dx.
        b1 = (a0 * z_diff - c0 * x_diff) / a1_choice;
        c1 = (-b1 * y_diff - x_diff) / z_diff;
      }
    } else if b1_choice.abs() >= a1_choice.abs() && b1_choice.abs() >= c1_choice.abs() {
      // println!("Choosing B1 = 1");
      // B1 = 1 leaves A1*dx + C1*dz = -dy and A0*A1 + C0*C1 = -B0.
      b1 = 1.0;
      if x_diff.abs() >= z_diff.abs() {
        // Eliminating A1 gives C1*(C0*dx - A0*dz) = A0*dy - B0*dx.
        c1 = (a0 * y_diff - b0 * x_diff) / b1_choice;
        a1 = (-c1 * z_diff - y_diff) / x_diff;
      } else {
        // Eliminating C1 gives A1*(C0*dx - A0*dz) = B0*dz - C0*dy.
        a1 = (b0 * z_diff - c0 * y_diff) / b1_choice;
        c1 = (-a1 * x_diff - y_diff) / z_diff;
      }
    } else if c1_choice.abs() >= a1_choice.abs() && c1_choice.abs() >= b1_choice.abs() {
      // println!("Choosing C1 = 1");
      // C1 = 1 leaves A1*dx + B1*dy = -dz and A0*A1 + B0*B1 = -C0.
      c1 = 1.0;
      if x_diff.abs() >= y_diff.abs() {
        // Eliminating A1 gives B1*(B0*dx - A0*dy) = A0*dz - C0*dx.
        b1 = (a0 * z_diff - c0 * x_diff) / c1_choice;
        a1 = (-b1 * y_diff - z_diff) / x_diff;
      } else {
        // Eliminating B1 gives A1*(B0*dx - A0*dy) = C0*dy - B0*dz.
        a1 = (c0 * y_diff - b0 * z_diff) / c1_choice;
        b1 = (-a1 * x_diff - z_diff) / y_diff;
      }
    } else {
      return Err(LuceneError::illegal_argument(
        "Equation appears to be unsolveable",
      ));
    }

    // Normalize n1 and use D1 = -n1 · M. The same plane must also contain N.
    let norm_factor = 1.0 / (a1 * a1 + b1 * b1 + c1 * c1).sqrt();
    let v = Vector::new(a1 * norm_factor, b1 * norm_factor, c1 * norm_factor);
    let rval = Self::from_vector(&v, -(v.x * m.x + v.y * m.y + v.z * m.z));
    debug_assert!(rval.evaluate_is_zero(n));
    // println!("Both points lie on the plane. Dot product = {}", rval.dot_product(&center_plane));

    debug_assert!(
      (rval.x * center_plane.x + rval.y * center_plane.y + rval.z * center_plane.z).abs()
        < Vector::MINIMUM_RESOLUTION
    );
    Ok(rval)
  }

  /// Constructs a normalized plane containing the Z axis and a point from `plane_points`.
  ///
  /// The longest XY projection gives the most precise direction. The first
  /// point wins a tie. Returns `None` if both components of that projection
  /// are smaller in magnitude than [the minimum resolution](Vector::MINIMUM_RESOLUTION).
  ///
  /// # Errors
  ///
  /// Returns `IllegalState` if no point has a positive squared XY projection,
  /// including when the input is empty.
  pub fn construct_normalized_z_plane_from_points(
    plane_points: &[&Vector],
  ) -> Result<Option<Self>> {
    // Choose the largest XY projection to normalize the plane from the best separated point.
    let mut best_distance = 0.0;
    let mut best_point = None;
    for &point in plane_points {
      let point_dist = point.x * point.x + point.y * point.y;
      if point_dist > best_distance {
        best_distance = point_dist;
        best_point = Some(point);
      }
    }
    let best_point =
      best_point.ok_or_else(|| LuceneError::illegal_state("No point with nonzero projection"))?;
    Ok(Self::construct_normalized_z_plane(
      best_point.x,
      best_point.y,
    ))
  }

  /// Constructs a normalized plane containing the Y axis and a point from `plane_points`.
  ///
  /// The longest XZ projection gives the most precise direction. The first
  /// point wins a tie. Returns `None` if both components of that projection
  /// are smaller in magnitude than [the minimum resolution](Vector::MINIMUM_RESOLUTION).
  ///
  /// # Errors
  ///
  /// Returns `IllegalState` if no point has a positive squared XZ projection,
  /// including when the input is empty.
  pub fn construct_normalized_y_plane_from_points(
    plane_points: &[&Vector],
  ) -> Result<Option<Self>> {
    // Use the point farthest from the Y axis to maximize the length of the XZ projection.
    let mut best_distance = 0.0;
    let mut best_point = None;
    for &point in plane_points {
      let point_dist = point.x * point.x + point.z * point.z;
      if point_dist > best_distance {
        best_distance = point_dist;
        best_point = Some(point);
      }
    }
    let best_point =
      best_point.ok_or_else(|| LuceneError::illegal_state("No point with nonzero projection"))?;
    Ok(Self::construct_normalized_y_plane(
      best_point.x,
      best_point.z,
      0.0,
    ))
  }

  /// Constructs a normalized plane containing the X axis and a point from `plane_points`.
  ///
  /// The longest YZ projection gives the most precise direction. The first
  /// point wins a tie. Returns `None` if both components of that projection
  /// are smaller in magnitude than [the minimum resolution](Vector::MINIMUM_RESOLUTION).
  ///
  /// # Errors
  ///
  /// Returns `IllegalState` if no point has a positive squared YZ projection,
  /// including when the input is empty.
  pub fn construct_normalized_x_plane_from_points(
    plane_points: &[&Vector],
  ) -> Result<Option<Self>> {
    // Use the point farthest from the X axis to maximize the length of the YZ projection.
    let mut best_distance = 0.0;
    let mut best_point = None;
    for &point in plane_points {
      let point_dist = point.y * point.y + point.z * point.z;
      if point_dist > best_distance {
        best_distance = point_dist;
        best_point = Some(point);
      }
    }
    let best_point =
      best_point.ok_or_else(|| LuceneError::illegal_state("No point with nonzero projection"))?;
    Ok(Self::construct_normalized_x_plane(
      best_point.y,
      best_point.z,
      0.0,
    ))
  }

  /// Constructs a plane containing the Z axis and `(x, y, 0)`.
  ///
  /// The unit normal points along `(y, -x, 0)`. Returns `None` if both `x`
  /// and `y` are smaller in magnitude than [the minimum resolution](Vector::MINIMUM_RESOLUTION).
  pub fn construct_normalized_z_plane(x: f64, y: f64) -> Option<Self> {
    if x.abs() < Vector::MINIMUM_RESOLUTION && y.abs() < Vector::MINIMUM_RESOLUTION {
      return None;
    }
    let denom = 1.0 / (x * x + y * y).sqrt();
    Some(Self::new(y * denom, -x * denom, 0.0, 0.0))
  }

  /// Constructs a plane parallel to the Y axis with its unit normal along
  /// `(z, 0, -x)`. When `d_value` is zero the plane contains `(x, 0, z)`.
  ///
  /// Returns `None` if both `x` and `z` are below the minimum resolution in magnitude.
  pub fn construct_normalized_y_plane(x: f64, z: f64, d_value: f64) -> Option<Self> {
    if x.abs() < Vector::MINIMUM_RESOLUTION && z.abs() < Vector::MINIMUM_RESOLUTION {
      return None;
    }
    let denom = 1.0 / (x * x + z * z).sqrt();
    Some(Self::new(z * denom, 0.0, -x * denom, d_value))
  }

  /// Constructs a plane parallel to the X axis with its unit normal along
  /// `(0, z, -y)`. When `d_value` is zero the plane contains `(0, y, z)`.
  ///
  /// Returns `None` if both `y` and `z` are below the minimum resolution in magnitude.
  pub fn construct_normalized_x_plane(y: f64, z: f64, d_value: f64) -> Option<Self> {
    if y.abs() < Vector::MINIMUM_RESOLUTION && z.abs() < Vector::MINIMUM_RESOLUTION {
      return None;
    }
    let denom = 1.0 / (y * y + z * z).sqrt();
    Some(Self::new(0.0, z * denom, -y * denom, d_value))
  }

  /// Evaluates `A*x + B*y + C*z + D` at `v`. The sign distinguishes the two
  /// sides of the plane.
  pub fn evaluate(&self, v: &Vector) -> f64 {
    self.dot_product(v) + self.d
  }

  /// Evaluates the plane equation directly at `(x, y, z)`.
  pub fn evaluate_xyz(&self, x: f64, y: f64, z: f64) -> f64 {
    self.dot_product_xyz(x, y, z) + self.d
  }

  /// Returns whether the absolute value of [the plane equation](Self::evaluate)
  /// at `v` is strictly below [the minimum resolution](Vector::MINIMUM_RESOLUTION).
  pub fn evaluate_is_zero(&self, v: &Vector) -> bool {
    self.evaluate(v).abs() < Vector::MINIMUM_RESOLUTION
  }

  /// Tests whether `(x, y, z)` lies on this plane using the same tolerance as
  /// [`Self::evaluate_is_zero`].
  pub fn evaluate_is_zero_xyz(&self, x: f64, y: f64, z: f64) -> bool {
    self.evaluate_xyz(x, y, z).abs() < Vector::MINIMUM_RESOLUTION
  }

  /// Returns a plane with a unit normal and the original constant `D`.
  ///
  /// Only the normal is scaled. When `D` is nonzero, changing the length of
  /// the normal can therefore change the plane's position. Returns `None`
  /// if the normal is too short to normalize.
  pub fn normalize(&self) -> Option<Self> {
    let norm_vect = self.vector.normalize()?;
    Some(Self::from_vector(&norm_vect, self.d))
  }

  /// Returns the shortest arc distance in radians from `v` to a point on
  /// the plane's intersection with `planet_model` that satisfies `bounds`.
  ///
  /// See [`Self::arc_distance_xyz`] for the candidate points and failure cases.
  pub fn arc_distance<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    v: &GeoPoint,
    bounds: &[&M],
  ) -> Result<f64> {
    self.arc_distance_xyz(planet_model, v.x, v.y, v.z, bounds)
  }

  /// Computes the angular distance from `(x, y, z)` to the bounded plane section.
  ///
  /// For a point on the plane, returns zero if the point satisfies `bounds`
  /// and positive infinity otherwise. For a point off the plane, measures the
  /// arcs to the surface intersections with the perpendicular plane through
  /// the point and the origin. Returns positive infinity if no candidate qualifies.
  ///
  /// # Errors
  ///
  /// Propagates membership errors. Returns `IllegalState` if the perpendicular
  /// plane is numerically identical to this plane.
  pub fn arc_distance_xyz<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    x: f64,
    y: f64,
    z: f64,
    bounds: &[&M],
  ) -> Result<f64> {
    if self.evaluate_is_zero_xyz(x, y, z) {
      if Self::meets_all_bounds_xyz(x, y, z, bounds)? {
        return Ok(0.0);
      }
      return Ok(f64::INFINITY);
    }
    // The cross product of the normal and the input vector is normal to a
    // perpendicular plane containing both the input point and the origin.
    let perp_plane = Self::new(
      self.y * z - self.z * y,
      self.z * x - self.x * z,
      self.x * y - self.y * x,
      0.0,
    );
    // The two planes cut the surface in at most two points. Find both before
    // applying the bounds so the nearer of the admissible points wins.
    let intersection_points = self
      .find_intersections(planet_model, &perp_plane, Self::NO_BOUNDS)?
      .ok_or_else(|| LuceneError::illegal_state("Degenerate perpendicular plane"))?;
    let mut min_distance = f64::INFINITY;
    for intersection_point in &intersection_points {
      if Self::meets_all_bounds(intersection_point, bounds)? {
        let the_distance = intersection_point.arc_distance_xyz(x, y, z);
        if the_distance < min_distance {
          min_distance = the_distance;
        }
      }
    }
    Ok(min_distance)
  }

  /// Computes the perpendicular distance from `v` to a plane with a unit normal.
  ///
  /// The foot of the perpendicular must satisfy `bounds`. See
  /// [`Self::normal_distance_xyz`] for the projection and return values.
  pub fn normal_distance<M: Membership + ?Sized>(&self, v: &Vector, bounds: &[&M]) -> Result<f64> {
    self.normal_distance_xyz(v.x, v.y, v.z, bounds)
  }

  /// Projects `(x, y, z)` onto this plane along its unit normal.
  ///
  /// This measures distance to the plane itself. The projected point need
  /// not lie on the planet's surface. Returns positive infinity if the
  /// projection lies outside `bounds`.
  ///
  /// # Errors
  ///
  /// Propagates errors from testing the projected point against `bounds`.
  pub fn normal_distance_xyz<M: Membership + ?Sized>(
    &self,
    x: f64,
    y: f64,
    z: f64,
    bounds: &[&M],
  ) -> Result<f64> {
    // For a unit normal n, subtracting (n · p + D) n gives the projection of p.
    let dist = self.evaluate_xyz(x, y, z);
    let perp_x = x - dist * self.x;
    let perp_y = y - dist * self.y;
    let perp_z = z - dist * self.z;
    if !Self::meets_all_bounds_xyz(perp_x, perp_y, perp_z, bounds)? {
      return Ok(f64::INFINITY);
    }
    Ok(dist.abs())
  }

  /// Returns the square of [`Self::normal_distance`], preserving positive
  /// infinity for a projection outside `bounds`.
  pub fn normal_distance_squared<M: Membership + ?Sized>(
    &self,
    v: &Vector,
    bounds: &[&M],
  ) -> Result<f64> {
    self.normal_distance_squared_xyz(v.x, v.y, v.z, bounds)
  }

  /// Returns the squared perpendicular distance from `(x, y, z)` under the
  /// same constraints as [`Self::normal_distance_xyz`].
  pub fn normal_distance_squared_xyz<M: Membership + ?Sized>(
    &self,
    x: f64,
    y: f64,
    z: f64,
    bounds: &[&M],
  ) -> Result<f64> {
    let normal = self.normal_distance_xyz(x, y, z, bounds)?;
    if normal == f64::INFINITY {
      return Ok(normal);
    }
    Ok(normal * normal)
  }

  /// Returns the shortest straight-line distance from `v` to a point on
  /// the plane's intersection with `planet_model` that satisfies `bounds`.
  ///
  /// See [`Self::linear_distance_xyz`] for the candidate points and failure cases.
  pub fn linear_distance<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    v: &GeoPoint,
    bounds: &[&M],
  ) -> Result<f64> {
    self.linear_distance_xyz(planet_model, v.x, v.y, v.z, bounds)
  }

  /// Measures the straight-line distance from `(x, y, z)` to the bounded
  /// curve where this plane cuts the planet's surface.
  ///
  /// A point on the plane contributes zero if it satisfies `bounds` and
  /// positive infinity otherwise. For a point off the plane, the candidates
  /// are the surface intersections with the perpendicular plane through
  /// the point and the origin. If none qualifies, returns positive infinity.
  ///
  /// # Errors
  ///
  /// Propagates membership errors. Returns `IllegalState` if the perpendicular
  /// plane is numerically identical to this plane.
  pub fn linear_distance_xyz<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    x: f64,
    y: f64,
    z: f64,
    bounds: &[&M],
  ) -> Result<f64> {
    if self.evaluate_is_zero_xyz(x, y, z) {
      if Self::meets_all_bounds_xyz(x, y, z, bounds)? {
        return Ok(0.0);
      }
      return Ok(f64::INFINITY);
    }
    // The cross product of the normal and the input vector is normal to a
    // perpendicular plane containing both the input point and the origin.
    let perp_plane = Self::new(
      self.y * z - self.z * y,
      self.z * x - self.x * z,
      self.x * y - self.y * x,
      0.0,
    );
    // Use the same pair of candidates as for the arc distance, measuring
    // straight-line distances between the Cartesian points this time.
    let intersection_points = self
      .find_intersections(planet_model, &perp_plane, Self::NO_BOUNDS)?
      .ok_or_else(|| LuceneError::illegal_state("Degenerate perpendicular plane"))?;
    let mut min_distance = f64::INFINITY;
    for intersection_point in &intersection_points {
      if Self::meets_all_bounds(intersection_point, bounds)? {
        let the_distance = intersection_point.linear_distance_xyz(x, y, z);
        if the_distance < min_distance {
          min_distance = the_distance;
        }
      }
    }
    Ok(min_distance)
  }

  /// Returns the square of [`Self::linear_distance`] to the nearest qualifying
  /// surface point, or positive infinity if none qualifies.
  pub fn linear_distance_squared<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    v: &GeoPoint,
    bounds: &[&M],
  ) -> Result<f64> {
    self.linear_distance_squared_xyz(planet_model, v.x, v.y, v.z, bounds)
  }

  /// Returns the squared straight-line distance from `(x, y, z)` under the
  /// same constraints as [`Self::linear_distance_xyz`].
  pub fn linear_distance_squared_xyz<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    x: f64,
    y: f64,
    z: f64,
    bounds: &[&M],
  ) -> Result<f64> {
    let linear_distance = self.linear_distance_xyz(planet_model, x, y, z, bounds)?;
    Ok(linear_distance * linear_distance)
  }

  /// Interpolates along the arc of the plane section between `start` and `end`.
  ///
  /// The endpoints must lie on the plane and their angular separation in
  /// the plane must be less than π. A plane with a nonzero offset should have
  /// a unit normal so that the translation moves the plane through the origin.
  ///
  /// Each entry in `proportions` gives a fraction of the angular separation.
  /// For example, `[0.25, 0.5, 0.75]` requests the quarter, half and three-quarter
  /// positions. Results follow the input order and are projected back onto
  /// `planet_model`.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if an endpoint has a nonzero transformed Z
  /// coordinate at the minimum resolution. The start point is checked first.
  pub fn interpolate(
    &self,
    planet_model: &PlanetModel,
    start: &GeoPoint,
    end: &GeoPoint,
    proportions: &[f64],
  ) -> Result<Vec<GeoPoint>> {
    use std::f64::consts::PI;
    let mut a = self.x;
    let mut b = self.y;
    let mut c = self.z;

    // Translate both endpoints relative to the point -D n on the normal.
    // Since translate subtracts its argument, this adds D*(A, B, C) to each
    // endpoint. Compute the offset before normalizing the rotation axes.
    // Thus (x1, y1, z1) = (x0 + D*A, y0 + D*B, z0 + D*C).
    let trans_x = -self.d * a;
    let trans_y = -self.d * b;
    let trans_z = -self.d * c;
    let (cos_ra, sin_ra, cos_ha, sin_ha);
    let magnitude = self.magnitude();
    if magnitude >= Vector::MINIMUM_RESOLUTION {
      let denom = 1.0 / magnitude;
      a *= denom;
      b *= denom;
      c *= denom;
      // Rotate in XY by ra = -atan2(B, A) to put the normal in the XZ plane.
      // Its XY projection has length r, so cos(ra) = A/r and sin(ra) = -B/r.
      // The first rotation gives x2 = x1 cos(ra) - y1 sin(ra),
      // y2 = x1 sin(ra) + y1 cos(ra) and z2 = z1.
      let xy_magnitude = (a * a + b * b).sqrt();
      if xy_magnitude >= Vector::MINIMUM_RESOLUTION {
        let xy_denom = 1.0 / xy_magnitude;
        cos_ra = a * xy_denom;
        sin_ra = -b * xy_denom;
      } else {
        // A normal along Z needs no rotation in XY.
        cos_ra = 1.0;
        sin_ra = 0.0;
      }
      // The unit normal is now (r, 0, C). The XZ rotation with sin(ha) = r
      // and cos(ha) = C carries it onto the positive Z axis.
      // For a normal of length L before normalization, ha = π/2 - asin(C/L),
      // sin(ha) = sqrt(A² + B²)/L and cos(ha) = C/L.
      // Now x3 = x2 cos(ha) - z2 sin(ha), y3 = y2 and
      // z3 = x2 sin(ha) + z2 cos(ha), which should be zero for each endpoint.
      sin_ha = xy_magnitude;
      cos_ha = c;
    } else {
      // Without a usable normal, leave both rotations at the identity.
      cos_ra = 1.0;
      sin_ra = 0.0;
      cos_ha = 1.0;
      sin_ha = 0.0;
    }
    // Apply the same transform to both endpoints. The translated section
    // should now lie in the XY plane.
    let modified_start = Self::modify(
      start, trans_x, trans_y, trans_z, sin_ra, cos_ra, sin_ha, cos_ha,
    );
    let modified_end = Self::modify(
      end, trans_x, trans_y, trans_z, sin_ra, cos_ra, sin_ha, cos_ha,
    );
    if modified_start.z.abs() >= Vector::MINIMUM_RESOLUTION {
      return Err(LuceneError::illegal_argument(format!(
        "Start point was not on plane: {}",
        format_java_float(modified_start.z)
      )));
    }
    if modified_end.z.abs() >= Vector::MINIMUM_RESOLUTION {
      return Err(LuceneError::illegal_argument(format!(
        "End point was not on plane: {}",
        format_java_float(modified_end.z)
      )));
    }
    // In the rotated plane, atan2 supplies the angles about the new origin.
    // The distance of the start point from that origin gives the arc radius.
    let start_angle = libm::atan2(modified_start.y, modified_start.x);
    let end_angle = libm::atan2(modified_end.y, modified_end.x);
    let start_magnitude =
      (modified_start.x * modified_start.x + modified_start.y * modified_start.y).sqrt();
    // Unwrap the end angle relative to the start. If the resulting span
    // exceeds π, unwrap in the opposite direction to get the shorter span.
    let mut new_end_angle = end_angle;
    while new_end_angle < start_angle {
      new_end_angle += PI * 2.0;
    }
    let delta = if new_end_angle - start_angle <= PI {
      new_end_angle - start_angle
    } else {
      let mut new_start_angle = start_angle;
      while new_start_angle < end_angle {
        new_start_angle += PI * 2.0;
      }
      new_start_angle - end_angle
    };
    // Advance from the start angle by each fraction of that span. Undo the
    // two rotations and the translation before projecting onto the planet.
    // Negate the sines for -ha and -ra, keeping both cosines. First undo XZ,
    // then XY. Subtract D*(A, B, C) to restore the original origin.
    let mut return_values = Vec::with_capacity(proportions.len());
    for proportion in proportions {
      let new_angle = start_angle + proportion * delta;
      let sin_new_angle = pxfm::f_sin(new_angle);
      let cos_new_angle = pxfm::f_cos(new_angle);
      let new_vector = Vector::new(
        cos_new_angle * start_magnitude,
        sin_new_angle * start_magnitude,
        0.0,
      );
      return_values.push(Self::reverse_modify(
        planet_model,
        &new_vector,
        trans_x,
        trans_y,
        trans_z,
        sin_ra,
        cos_ra,
        sin_ha,
        cos_ha,
      ));
    }
    Ok(return_values)
  }

  /// Translates an endpoint and rotates it first in XY, then in XZ.
  ///
  /// The sine and cosine pairs describe the ascension angle `ra` and the
  /// height angle `ha`. Both endpoints use the same translation and angles.
  #[allow(clippy::too_many_arguments)]
  fn modify(
    start: &GeoPoint,
    trans_x: f64,
    trans_y: f64,
    trans_z: f64,
    sin_ra: f64,
    cos_ra: f64,
    sin_ha: f64,
    cos_ha: f64,
  ) -> Vector {
    start
      .translate(trans_x, trans_y, trans_z)
      .rotate_xy_sin_cos(sin_ra, cos_ra)
      .rotate_xz_sin_cos(sin_ha, cos_ha)
  }

  /// Maps an interpolated point back to the planet's coordinate system.
  ///
  /// Undo the height rotation before the ascension rotation. Negating the
  /// sines reverses each rotation. Undo the translation last, then scale the
  /// result along its ray from the planet's center to the surface.
  #[allow(clippy::too_many_arguments)]
  fn reverse_modify(
    planet_model: &PlanetModel,
    point: &Vector,
    trans_x: f64,
    trans_y: f64,
    trans_z: f64,
    sin_ra: f64,
    cos_ra: f64,
    sin_ha: f64,
    cos_ha: f64,
  ) -> GeoPoint {
    let result = point
      .rotate_xz_sin_cos(-sin_ha, cos_ha)
      .rotate_xy_sin_cos(-sin_ra, cos_ra)
      .translate(-trans_x, -trans_y, -trans_z);
    planet_model.create_surface_point_xyz(result.x, result.y, result.z)
  }

  /// Finds the common points of this plane, `q` and the surface of `planet_model`.
  ///
  /// Numerically identical planes return `None` because they do not define a
  /// unique intersection line. Otherwise the result contains zero, one or two
  /// points that satisfy every constraint in `bounds`. A tangent point counts
  /// as one intersection. Pass [`Self::NO_BOUNDS`] to keep all intersections.
  ///
  /// # Errors
  ///
  /// Propagates errors from membership tests on the candidate points.
  pub fn find_intersections<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    q: &Plane,
    bounds: &[&M],
  ) -> Result<Option<Vec<GeoPoint>>> {
    if self.is_numerically_identical(q) {
      return Ok(None);
    }
    Ok(Some(self.find_intersections_with_bounds(
      planet_model,
      q,
      bounds,
      Self::NO_BOUNDS,
    )?))
  }

  /// Finds the surface points where this plane crosses `q` within `bounds`.
  ///
  /// A crossing requires two distinct intersections with the ellipsoid before
  /// filtering. If only one of the two satisfies `bounds`, that point is returned.
  /// A tangent produces an empty result. Numerically identical planes return
  /// `None`, as in [`Self::find_intersections`].
  ///
  /// # Errors
  ///
  /// Propagates errors from membership tests on the candidate points.
  pub fn find_crossings<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    q: &Plane,
    bounds: &[&M],
  ) -> Result<Option<Vec<GeoPoint>>> {
    if self.is_numerically_identical(q) {
      return Ok(None);
    }
    Ok(Some(self.find_crossings_with_bounds(
      planet_model,
      q,
      bounds,
      Self::NO_BOUNDS,
    )?))
  }

  /// Tests whether `a`, `b`, `c` and the origin lie in a common plane.
  ///
  /// Each pair in turn defines a plane through the origin. The first plane
  /// containing the remaining point within the numerical tolerance suffices.
  /// A pair with a zero cross product also satisfies the test.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if a normal cannot be refined to the required precision.
  pub fn are_points_coplanar(a: &GeoPoint, b: &GeoPoint, c: &GeoPoint) -> Result<bool> {
    Ok(
      Vector::cross_product_evaluate_is_zero(a, b, c)?
        || Vector::cross_product_evaluate_is_zero(a, c, b)?
        || Vector::cross_product_evaluate_is_zero(b, c, a)?,
    )
  }

  /// Intersects the line shared by this plane and `q` with `planet_model`.
  ///
  /// Each candidate must pass `bounds` and then `more_bounds`. A tangent gives
  /// one candidate. Two distinct roots are visited in the order of the positive
  /// and negative square-root terms. A parallel pair, including coincident
  /// planes, yields an empty vector here. [`Self::find_intersections`] handles
  /// coincidence separately.
  ///
  /// # Errors
  ///
  /// Returns the first error encountered while checking either set of bounds.
  pub fn find_intersections_with_bounds<M: Membership + ?Sized, N: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    q: &Plane,
    bounds: &[&M],
    more_bounds: &[&N],
  ) -> Result<Vec<GeoPoint>> {
    // eprintln!("Looking for intersections of {self} and {q} within bounds");
    // The cross product of the two normals gives the direction v of the
    // intersection line. Its length only sets the scale of the parameter t.
    let line_vector_x = self.y * q.z - self.z * q.y;
    let line_vector_y = self.z * q.x - self.x * q.z;
    let line_vector_z = self.x * q.y - self.y * q.x;
    if line_vector_x.abs() < Vector::MINIMUM_RESOLUTION
      && line_vector_y.abs() < Vector::MINIMUM_RESOLUTION
      && line_vector_z.abs() < Vector::MINIMUM_RESOLUTION
    {
      // Parallel normals give no unique line.
      // eprintln!("Parallel planes have no unique intersection");

      return Ok(Vec::new());
    }

    // Write the line as P(t) = P0 + t v. To find a point P0 common to both
    // planes, set one coordinate to zero and solve for the other two. Choose
    // the system with the largest absolute determinant to limit rounding error.
    //
    // For example, setting z0 = 0 for the planes
    //   0.7 x + 0.3 y + 0.1 z     = 0
    //   0.9 x - 0.1 y + 0.2 z + 4 = 0
    // leaves two equations in x0 and y0. For the general system
    //   Q0 x0 + R0 y0 = S0
    //   Q1 x0 + R1 y0 = S1
    // Cramer's rule gives
    //   det = Q0 R1 - R0 Q1
    //   x0  = (S0 R1 - R0 S1) / det
    //   y0  = (Q0 S1 - S0 Q1) / det.
    // Use the corresponding coordinate pair if x0 or y0 is zero instead.
    let denom_yz = self.y * q.z - self.z * q.y;
    let denom_xz = self.x * q.z - self.z * q.x;
    let denom_xy = self.x * q.y - self.y * q.x;
    let (x0, y0, z0) = if denom_yz.abs() >= denom_xz.abs() && denom_yz.abs() >= denom_xy.abs() {
      // Set x0 = 0 and solve for y0 and z0.
      if denom_yz.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        // eprintln!("YZ determinant too small for an intersection");
        return Ok(Vec::new());
      }
      let denom = 1.0 / denom_yz;
      (
        0.0,
        (-self.d * q.z - self.z * -q.d) * denom,
        (self.y * -q.d + self.d * q.y) * denom,
      )
    } else if denom_xz.abs() >= denom_xy.abs() && denom_xz.abs() >= denom_yz.abs() {
      // Set y0 = 0 and solve for x0 and z0.
      if denom_xz.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        // eprintln!("XZ determinant too small for an intersection");
        return Ok(Vec::new());
      }
      let denom = 1.0 / denom_xz;
      (
        (-self.d * q.z - self.z * -q.d) * denom,
        0.0,
        (self.x * -q.d + self.d * q.x) * denom,
      )
    } else {
      // Set z0 = 0 and solve for x0 and y0.
      if denom_xy.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        // eprintln!("XY determinant too small for an intersection");
        return Ok(Vec::new());
      }
      let denom = 1.0 / denom_xy;
      (
        (-self.d * q.y - self.y * -q.d) * denom,
        (self.x * -q.d + self.d * q.x) * denom,
        0.0,
      )
    };

    // Substitute P(t) = P0 + t v into the ellipsoid equation
    //   (x² + y²) / r² + z² / s² = 1,
    // where r is the equatorial radius and s is the polar radius. Collect
    // the terms in a t² + b t + c = 0 using the model's inverse squared radii.
    //   a = (vx² + vy²) / r² + vz² / s²
    //   b = 2 ((vx x0 + vy y0) / r² + vz z0 / s²)
    //   c = (x0² + y0²) / r² + z0² / s² - 1
    // The discriminant determines whether the line misses, touches or cuts the surface.
    let a = line_vector_x * line_vector_x * planet_model.inverse_xy_scaling_squared
      + line_vector_y * line_vector_y * planet_model.inverse_xy_scaling_squared
      + line_vector_z * line_vector_z * planet_model.inverse_z_scaling_squared;
    let b = 2.0
      * (line_vector_x * x0 * planet_model.inverse_xy_scaling_squared
        + line_vector_y * y0 * planet_model.inverse_xy_scaling_squared
        + line_vector_z * z0 * planet_model.inverse_z_scaling_squared);
    let c = x0 * x0 * planet_model.inverse_xy_scaling_squared
      + y0 * y0 * planet_model.inverse_xy_scaling_squared
      + z0 * z0 * planet_model.inverse_z_scaling_squared
      - 1.0;

    let b_squared_minus = b * b - 4.0 * a * c;
    if b_squared_minus.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
      let inverse_2a = 1.0 / (2.0 * a);
      // A discriminant within the tolerance of zero gives one tangent point.
      // eprintln!("One point of intersection");
      let t = -b * inverse_2a;
      // Test the coordinates before allocating the result or constructing a point.
      let point_x = line_vector_x * t + x0;
      let point_y = line_vector_y * t + y0;
      let point_z = line_vector_z * t + z0;
      for bound in bounds {
        if !bound.is_within(point_x, point_y, point_z)? {
          return Ok(Vec::new());
        }
      }
      for bound in more_bounds {
        if !bound.is_within(point_x, point_y, point_z)? {
          return Ok(Vec::new());
        }
      }
      Ok(vec![GeoPoint::from_xyz(point_x, point_y, point_z)])
    } else if b_squared_minus > 0.0 {
      let inverse_2a = 1.0 / (2.0 * a);
      // Visit the root with the positive square-root term first.
      // eprintln!("Two points of intersection");
      let sqrt_term = b_squared_minus.sqrt();
      let t1 = (-b + sqrt_term) * inverse_2a;
      let t2 = (-b - sqrt_term) * inverse_2a;
      // Check each candidate against both sets of bounds before building the
      // result. Construct GeoPoint values only for the candidates that qualify.
      let point1_x = line_vector_x * t1 + x0;
      let point1_y = line_vector_y * t1 + y0;
      let point1_z = line_vector_z * t1 + z0;
      let point2_x = line_vector_x * t2 + x0;
      let point2_y = line_vector_y * t2 + y0;
      let point2_z = line_vector_z * t2 + z0;
      let mut point1_valid = true;
      let mut point2_valid = true;
      for bound in bounds {
        if !bound.is_within(point1_x, point1_y, point1_z)? {
          point1_valid = false;
          break;
        }
      }
      if point1_valid {
        for bound in more_bounds {
          if !bound.is_within(point1_x, point1_y, point1_z)? {
            point1_valid = false;
            break;
          }
        }
      }
      for bound in bounds {
        if !bound.is_within(point2_x, point2_y, point2_z)? {
          point2_valid = false;
          break;
        }
      }
      if point2_valid {
        for bound in more_bounds {
          if !bound.is_within(point2_x, point2_y, point2_z)? {
            point2_valid = false;
            break;
          }
        }
      }

      if point1_valid && point2_valid {
        return Ok(vec![
          GeoPoint::from_xyz(point1_x, point1_y, point1_z),
          GeoPoint::from_xyz(point2_x, point2_y, point2_z),
        ]);
      }
      if point1_valid {
        return Ok(vec![GeoPoint::from_xyz(point1_x, point1_y, point1_z)]);
      }
      if point2_valid {
        return Ok(vec![GeoPoint::from_xyz(point2_x, point2_y, point2_z)]);
      }
      Ok(Vec::new())
    } else {
      // eprintln!("No solutions, so no intersection");
      Ok(Vec::new())
    }
  }

  /// Finds crossings that satisfy both `bounds` and `more_bounds`.
  ///
  /// The line shared by this plane and `q` must cut the ellipsoid twice.
  /// A tangent is discarded before any membership test. For two roots the
  /// same ordering and filtering as in [`Self::find_intersections_with_bounds`]
  /// apply. Parallel planes yield an empty vector.
  ///
  /// # Errors
  ///
  /// Returns the first error encountered while checking either set of bounds.
  pub fn find_crossings_with_bounds<M: Membership + ?Sized, N: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    q: &Plane,
    bounds: &[&M],
    more_bounds: &[&N],
  ) -> Result<Vec<GeoPoint>> {
    // Use the same intersection line as find_intersections_with_bounds.
    // The difference is how a repeated root is handled below.
    let line_vector_x = self.y * q.z - self.z * q.y;
    let line_vector_y = self.z * q.x - self.x * q.z;
    let line_vector_z = self.x * q.y - self.y * q.x;
    if line_vector_x.abs() < Vector::MINIMUM_RESOLUTION
      && line_vector_y.abs() < Vector::MINIMUM_RESOLUTION
      && line_vector_z.abs() < Vector::MINIMUM_RESOLUTION
    {
      // Parallel normals give no unique line.
      return Ok(Vec::new());
    }

    // Find P0 on the line P(t) = P0 + t v by setting one coordinate to zero.
    // As in find_intersections_with_bounds, use Cramer's rule on the coordinate
    // pair with the largest absolute determinant to limit rounding error.
    let denom_yz = self.y * q.z - self.z * q.y;
    let denom_xz = self.x * q.z - self.z * q.x;
    let denom_xy = self.x * q.y - self.y * q.x;
    let (x0, y0, z0) = if denom_yz.abs() >= denom_xz.abs() && denom_yz.abs() >= denom_xy.abs() {
      // Set x0 = 0 and solve for y0 and z0.
      if denom_yz.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        return Ok(Vec::new());
      }
      let denom = 1.0 / denom_yz;
      (
        0.0,
        (-self.d * q.z - self.z * -q.d) * denom,
        (self.y * -q.d + self.d * q.y) * denom,
      )
    } else if denom_xz.abs() >= denom_xy.abs() && denom_xz.abs() >= denom_yz.abs() {
      // Set y0 = 0 and solve for x0 and z0.
      if denom_xz.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        return Ok(Vec::new());
      }
      let denom = 1.0 / denom_xz;
      (
        (-self.d * q.z - self.z * -q.d) * denom,
        0.0,
        (self.x * -q.d + self.d * q.x) * denom,
      )
    } else {
      // Set z0 = 0 and solve for x0 and y0.
      if denom_xy.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        return Ok(Vec::new());
      }
      let denom = 1.0 / denom_xy;
      (
        (-self.d * q.y - self.y * -q.d) * denom,
        (self.x * -q.d + self.d * q.x) * denom,
        0.0,
      )
    };

    // Substitute P0 + t v into the ellipsoid equation to get a t² + b t + c = 0.
    // The equatorial radius scales X and Y. The polar radius scales Z.
    let a = line_vector_x * line_vector_x * planet_model.inverse_xy_scaling_squared
      + line_vector_y * line_vector_y * planet_model.inverse_xy_scaling_squared
      + line_vector_z * line_vector_z * planet_model.inverse_z_scaling_squared;
    let b = 2.0
      * (line_vector_x * x0 * planet_model.inverse_xy_scaling_squared
        + line_vector_y * y0 * planet_model.inverse_xy_scaling_squared
        + line_vector_z * z0 * planet_model.inverse_z_scaling_squared);
    let c = x0 * x0 * planet_model.inverse_xy_scaling_squared
      + y0 * y0 * planet_model.inverse_xy_scaling_squared
      + z0 * z0 * planet_model.inverse_z_scaling_squared
      - 1.0;

    let b_squared_minus = b * b - 4.0 * a * c;
    if b_squared_minus.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
      // A repeated root only touches the surface. No bounds need to be tested.
      Ok(Vec::new())
    } else if b_squared_minus > 0.0 {
      let inverse_2a = 1.0 / (2.0 * a);
      // Visit the root with the positive square-root term first.
      let sqrt_term = b_squared_minus.sqrt();
      let t1 = (-b + sqrt_term) * inverse_2a;
      let t2 = (-b - sqrt_term) * inverse_2a;
      // Check each candidate against both sets of bounds before building the
      // result. Construct GeoPoint values only for the candidates that qualify.
      let point1_x = line_vector_x * t1 + x0;
      let point1_y = line_vector_y * t1 + y0;
      let point1_z = line_vector_z * t1 + z0;
      let point2_x = line_vector_x * t2 + x0;
      let point2_y = line_vector_y * t2 + y0;
      let point2_z = line_vector_z * t2 + z0;
      let mut point1_valid = true;
      let mut point2_valid = true;
      for bound in bounds {
        if !bound.is_within(point1_x, point1_y, point1_z)? {
          point1_valid = false;
          break;
        }
      }
      if point1_valid {
        for bound in more_bounds {
          if !bound.is_within(point1_x, point1_y, point1_z)? {
            point1_valid = false;
            break;
          }
        }
      }
      for bound in bounds {
        if !bound.is_within(point2_x, point2_y, point2_z)? {
          point2_valid = false;
          break;
        }
      }
      if point2_valid {
        for bound in more_bounds {
          if !bound.is_within(point2_x, point2_y, point2_z)? {
            point2_valid = false;
            break;
          }
        }
      }

      if point1_valid && point2_valid {
        return Ok(vec![
          GeoPoint::from_xyz(point1_x, point1_y, point1_z),
          GeoPoint::from_xyz(point2_x, point2_y, point2_z),
        ]);
      }
      if point1_valid {
        return Ok(vec![GeoPoint::from_xyz(point1_x, point1_y, point1_z)]);
      }
      if point2_valid {
        return Ok(vec![GeoPoint::from_xyz(point2_x, point2_y, point2_z)]);
      }
      Ok(Vec::new())
    } else {
      // The line misses the ellipsoid.
      Ok(Vec::new())
    }
  }

  /// Bounds the intersection of this plane and `q` on the planet, allowing for
  /// rounding error in both constant terms. Offset each constant by
  /// `±MINIMUM_RESOLUTION` and test all four pairs against `bounds`.
  /// A membership error leaves earlier updates to `bounds_info` intact.
  fn find_intersection_bounds<B: Bounds, M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    bounds_info: &mut B,
    q: &Plane,
    bounds: &[&M],
  ) -> Result<()> {
    // println!("Finding intersection bounds");
    // The cross product of the normals gives the direction v of all four lines.
    // Keep its original scale for the parallelism test and the determinants below.
    let line_vector_x = self.y * q.z - self.z * q.y;
    let line_vector_y = self.z * q.x - self.x * q.z;
    let line_vector_z = self.x * q.y - self.y * q.x;
    if line_vector_x.abs() < Vector::MINIMUM_RESOLUTION
      && line_vector_y.abs() < Vector::MINIMUM_RESOLUTION
      && line_vector_z.abs() < Vector::MINIMUM_RESOLUTION
    {
      // Parallel planes give no distinct line to bound.
      // println!("Parallel planes have no intersection line");
      return Ok(());
    }

    // Write each line as P(t) = P0 + t v. Choose the largest absolute component
    // of v and set that coordinate of P0 to zero. This maximizes the absolute
    // determinant of the two remaining equations, reducing division error.
    // For example, with z0 = 0 the equations are
    //   A1 x0 + B1 y0 = -D1
    //   A2 x0 + B2 y0 = -D2
    // where D1 and D2 include the offsets. Cramer's rule gives
    //   det = A1 B2 - B1 A2
    //   x0 = (B1 D2 - D1 B2) / det
    //   y0 = (D1 A2 - A1 D2) / det.
    // The same construction applies to the YZ and XZ systems.
    // Skip the solve if even the largest absolute determinant falls below
    // MINIMUM_RESOLUTION_SQUARED.
    let denom_yz = self.y * q.z - self.z * q.y;
    let denom_xz = self.x * q.z - self.z * q.x;
    let denom_xy = self.x * q.y - self.y * q.x;
    if denom_yz.abs() >= denom_xz.abs() && denom_yz.abs() >= denom_xy.abs() {
      // Set x0 = 0 and solve for y0 and z0.
      // println!("Largest component along X");
      if denom_yz.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        // println!("YZ determinant too small for an intersection");
        return Ok(());
      }
      let denom = 1.0 / denom_yz;
      // For each sign of the offset of q, try the positive offset of this plane
      // first. The four pairs (this plane, q) are (+,+), (-,+), (+,-), (-,-).
      Self::record_line_bounds(
        planet_model,
        bounds_info,
        line_vector_x,
        line_vector_y,
        line_vector_z,
        0.0,
        (-(self.d + Vector::MINIMUM_RESOLUTION) * q.z
          - self.z * -(q.d + Vector::MINIMUM_RESOLUTION))
          * denom,
        (self.y * -(q.d + Vector::MINIMUM_RESOLUTION)
          + (self.d + Vector::MINIMUM_RESOLUTION) * q.y)
          * denom,
        bounds,
      )?;
      Self::record_line_bounds(
        planet_model,
        bounds_info,
        line_vector_x,
        line_vector_y,
        line_vector_z,
        0.0,
        (-(self.d - Vector::MINIMUM_RESOLUTION) * q.z
          - self.z * -(q.d + Vector::MINIMUM_RESOLUTION))
          * denom,
        (self.y * -(q.d + Vector::MINIMUM_RESOLUTION)
          + (self.d - Vector::MINIMUM_RESOLUTION) * q.y)
          * denom,
        bounds,
      )?;
      Self::record_line_bounds(
        planet_model,
        bounds_info,
        line_vector_x,
        line_vector_y,
        line_vector_z,
        0.0,
        (-(self.d + Vector::MINIMUM_RESOLUTION) * q.z
          - self.z * -(q.d - Vector::MINIMUM_RESOLUTION))
          * denom,
        (self.y * -(q.d - Vector::MINIMUM_RESOLUTION)
          + (self.d + Vector::MINIMUM_RESOLUTION) * q.y)
          * denom,
        bounds,
      )?;
      Self::record_line_bounds(
        planet_model,
        bounds_info,
        line_vector_x,
        line_vector_y,
        line_vector_z,
        0.0,
        (-(self.d - Vector::MINIMUM_RESOLUTION) * q.z
          - self.z * -(q.d - Vector::MINIMUM_RESOLUTION))
          * denom,
        (self.y * -(q.d - Vector::MINIMUM_RESOLUTION)
          + (self.d - Vector::MINIMUM_RESOLUTION) * q.y)
          * denom,
        bounds,
      )?;
    } else if denom_xz.abs() >= denom_xy.abs() && denom_xz.abs() >= denom_yz.abs() {
      // Set y0 = 0 and solve for x0 and z0.
      // println!("Largest component along Y");
      if denom_xz.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        // println!("XZ determinant too small for an intersection");
        return Ok(());
      }
      let denom = 1.0 / denom_xz;
      Self::record_line_bounds(
        planet_model,
        bounds_info,
        line_vector_x,
        line_vector_y,
        line_vector_z,
        (-(self.d + Vector::MINIMUM_RESOLUTION) * q.z
          - self.z * -(q.d + Vector::MINIMUM_RESOLUTION))
          * denom,
        0.0,
        (self.x * -(q.d + Vector::MINIMUM_RESOLUTION)
          + (self.d + Vector::MINIMUM_RESOLUTION) * q.x)
          * denom,
        bounds,
      )?;
      Self::record_line_bounds(
        planet_model,
        bounds_info,
        line_vector_x,
        line_vector_y,
        line_vector_z,
        (-(self.d - Vector::MINIMUM_RESOLUTION) * q.z
          - self.z * -(q.d + Vector::MINIMUM_RESOLUTION))
          * denom,
        0.0,
        (self.x * -(q.d + Vector::MINIMUM_RESOLUTION)
          + (self.d - Vector::MINIMUM_RESOLUTION) * q.x)
          * denom,
        bounds,
      )?;
      Self::record_line_bounds(
        planet_model,
        bounds_info,
        line_vector_x,
        line_vector_y,
        line_vector_z,
        (-(self.d + Vector::MINIMUM_RESOLUTION) * q.z
          - self.z * -(q.d - Vector::MINIMUM_RESOLUTION))
          * denom,
        0.0,
        (self.x * -(q.d - Vector::MINIMUM_RESOLUTION)
          + (self.d + Vector::MINIMUM_RESOLUTION) * q.x)
          * denom,
        bounds,
      )?;
      Self::record_line_bounds(
        planet_model,
        bounds_info,
        line_vector_x,
        line_vector_y,
        line_vector_z,
        (-(self.d - Vector::MINIMUM_RESOLUTION) * q.z
          - self.z * -(q.d - Vector::MINIMUM_RESOLUTION))
          * denom,
        0.0,
        (self.x * -(q.d - Vector::MINIMUM_RESOLUTION)
          + (self.d - Vector::MINIMUM_RESOLUTION) * q.x)
          * denom,
        bounds,
      )?;
    } else {
      // Set z0 = 0 and solve for x0 and y0.
      // println!("Largest component along Z");
      if denom_xy.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        // println!("XY determinant too small for an intersection");
        return Ok(());
      }
      let denom = 1.0 / denom_xy;
      Self::record_line_bounds(
        planet_model,
        bounds_info,
        line_vector_x,
        line_vector_y,
        line_vector_z,
        (-(self.d + Vector::MINIMUM_RESOLUTION) * q.y
          - self.y * -(q.d + Vector::MINIMUM_RESOLUTION))
          * denom,
        (self.x * -(q.d + Vector::MINIMUM_RESOLUTION)
          + (self.d + Vector::MINIMUM_RESOLUTION) * q.x)
          * denom,
        0.0,
        bounds,
      )?;
      Self::record_line_bounds(
        planet_model,
        bounds_info,
        line_vector_x,
        line_vector_y,
        line_vector_z,
        (-(self.d - Vector::MINIMUM_RESOLUTION) * q.y
          - self.y * -(q.d + Vector::MINIMUM_RESOLUTION))
          * denom,
        (self.x * -(q.d + Vector::MINIMUM_RESOLUTION)
          + (self.d - Vector::MINIMUM_RESOLUTION) * q.x)
          * denom,
        0.0,
        bounds,
      )?;
      Self::record_line_bounds(
        planet_model,
        bounds_info,
        line_vector_x,
        line_vector_y,
        line_vector_z,
        (-(self.d + Vector::MINIMUM_RESOLUTION) * q.y
          - self.y * -(q.d - Vector::MINIMUM_RESOLUTION))
          * denom,
        (self.x * -(q.d - Vector::MINIMUM_RESOLUTION)
          + (self.d + Vector::MINIMUM_RESOLUTION) * q.x)
          * denom,
        0.0,
        bounds,
      )?;
      Self::record_line_bounds(
        planet_model,
        bounds_info,
        line_vector_x,
        line_vector_y,
        line_vector_z,
        (-(self.d - Vector::MINIMUM_RESOLUTION) * q.y
          - self.y * -(q.d - Vector::MINIMUM_RESOLUTION))
          * denom,
        (self.x * -(q.d - Vector::MINIMUM_RESOLUTION)
          + (self.d - Vector::MINIMUM_RESOLUTION) * q.x)
          * denom,
        0.0,
        bounds,
      )?;
    }
    Ok(())
  }

  /// Adds the points where one offset line meets the ellipsoid and satisfies `bounds`.
  /// A line that misses the ellipsoid makes the resulting bounds unrestricted.
  #[allow(clippy::too_many_arguments)]
  fn record_line_bounds<B: Bounds, M: Membership + ?Sized>(
    planet_model: &PlanetModel,
    bounds_info: &mut B,
    line_vector_x: f64,
    line_vector_y: f64,
    line_vector_z: f64,
    x0: f64,
    y0: f64,
    z0: f64,
    bounds: &[&M],
  ) -> Result<()> {
    // Let R and S be the equatorial and polar radii. Substituting P0 + t v into
    // (x^2 + y^2)/R^2 + z^2/S^2 = 1 gives a t^2 + b t + c = 0, where
    //   a = (vx^2 + vy^2)/R^2 + vz^2/S^2
    //   b = 2 ((vx x0 + vy y0)/R^2 + vz z0/S^2)
    //   c = (x0^2 + y0^2)/R^2 + z0^2/S^2 - 1.
    // Use the squared resolution as the tolerance for b^2 - 4ac.
    let a = line_vector_x * line_vector_x * planet_model.inverse_xy_scaling_squared
      + line_vector_y * line_vector_y * planet_model.inverse_xy_scaling_squared
      + line_vector_z * line_vector_z * planet_model.inverse_z_scaling_squared;
    let b = 2.0
      * (line_vector_x * x0 * planet_model.inverse_xy_scaling_squared
        + line_vector_y * y0 * planet_model.inverse_xy_scaling_squared
        + line_vector_z * z0 * planet_model.inverse_z_scaling_squared);
    let c = x0 * x0 * planet_model.inverse_xy_scaling_squared
      + y0 * y0 * planet_model.inverse_xy_scaling_squared
      + z0 * z0 * planet_model.inverse_z_scaling_squared
      - 1.0;

    let b_squared_minus = b * b - 4.0 * a * c;
    if b_squared_minus.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
      let inverse2_a = 1.0 / (2.0 * a);
      // A discriminant close to zero gives a single point of tangency.
      // eprintln!("One point of intersection");
      let t = -b * inverse2_a;
      // Check the coordinates before constructing the point.
      let point_x = line_vector_x * t + x0;
      let point_y = line_vector_y * t + y0;
      let point_z = line_vector_z * t + z0;
      for bound in bounds {
        if !bound.is_within(point_x, point_y, point_z)? {
          return Ok(());
        }
      }
      bounds_info.add_point(&GeoPoint::from_xyz(point_x, point_y, point_z));
    } else if b_squared_minus > 0.0 {
      let inverse2_a = 1.0 / (2.0 * a);
      // Visit the positive square-root branch first.
      // eprintln!("Two points of intersection");
      let sqrt_term = b_squared_minus.sqrt();
      let t1 = (-b + sqrt_term) * inverse2_a;
      let t2 = (-b - sqrt_term) * inverse2_a;
      // Check both candidates before adding either one. A failed membership test
      // rejects only its candidate, while an error stops processing this line.
      let point1_x = line_vector_x * t1 + x0;
      let point1_y = line_vector_y * t1 + y0;
      let point1_z = line_vector_z * t1 + z0;
      let point2_x = line_vector_x * t2 + x0;
      let point2_y = line_vector_y * t2 + y0;
      let point2_z = line_vector_z * t2 + z0;
      let mut point1_valid = true;
      let mut point2_valid = true;
      for bound in bounds {
        if !bound.is_within(point1_x, point1_y, point1_z)? {
          point1_valid = false;
          break;
        }
      }
      for bound in bounds {
        if !bound.is_within(point2_x, point2_y, point2_z)? {
          point2_valid = false;
          break;
        }
      }

      if point1_valid {
        bounds_info.add_point(&GeoPoint::from_xyz(point1_x, point1_y, point1_z));
      }
      if point2_valid {
        bounds_info.add_point(&GeoPoint::from_xyz(point2_x, point2_y, point2_z));
      }
    } else {
      // An offset line can miss the planet altogether. In that case the error
      // envelope gives no safe limit, so include the whole planet.
      bounds_info.no_bound(planet_model);
    }
    Ok(())
  }

  // A diagnostic for an intersection point before introducing any offsets
  // checks that it satisfies both plane equations and the surface equation.
  // debug_assert!(self.evaluate_is_zero(point), "{point} missed {self}");
  // debug_assert!(q.evaluate_is_zero(point), "{point} missed {q}");
  // debug_assert!(planet_model.point_on_surface(point), "{point} missed the ellipsoid");

  /// Extends `bounds_info` with Cartesian extrema where this plane and `p` meet
  /// the surface of `planet_model`.
  ///
  /// Offset each plane constant by [the minimum resolution](Vector::MINIMUM_RESOLUTION)
  /// in both directions. For all four combinations each candidate must satisfy
  /// `bounds`. If an offset line misses the surface, the entire planet is included.
  ///
  /// # Errors
  ///
  /// Propagates membership errors. Earlier additions to `bounds_info` remain in place.
  pub fn record_xyz_bounds_with_plane<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    bounds_info: &mut XYZBounds,
    p: &Plane,
    bounds: &[&M],
  ) -> Result<()> {
    self.find_intersection_bounds(planet_model, bounds_info, p, bounds)
  }

  /// Extends the Cartesian bounds of the arc cut out by this plane and `bounds`.
  ///
  /// Checks Z, X and Y in order, skipping an axis once its full range is covered.
  /// For a horizontal section a single sample supplies the constant Z bound.
  /// Other candidate points can extend all three coordinate ranges.
  ///
  /// # Errors
  ///
  /// Propagates membership errors without undoing earlier updates to `bounds_info`.
  pub fn record_xyz_bounds<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    bounds_info: &mut XYZBounds,
    bounds: &[&M],
  ) -> Result<()> {
    // The plane is A x + B y + C z + D = 0. The ellipsoid has equatorial radius R
    // and polar radius S. Its symmetry about Z gives the Z extrema directly.
    // The X and Y extrema require solving for stationary points on both surfaces.
    let plane_a = self.x;
    let plane_b = self.y;
    let plane_c = self.z;

    // An accepted point can extend the bounds along all three axes.
    if !bounds_info.is_smallest_min_z(planet_model) || !bounds_info.is_largest_max_z(planet_model) {
      // eprintln!("Computing Z bounds");
      // Reflection across the vertical plane B x - A y = 0 preserves both
      // surfaces. For a nonhorizontal section its highest and lowest points
      // lie in that plane.
      if plane_a.abs() >= Vector::MINIMUM_RESOLUTION || plane_b.abs() >= Vector::MINIMUM_RESOLUTION
      {
        // eprintln!("Nonhorizontal section");
        // Intersect the two planes with the ellipsoid, keeping at most two points.
        let normalized_z_plane = expect_invariant!(
          Self::construct_normalized_z_plane(plane_a, plane_b),
          "at least one XY component meets minimum resolution"
        );
        let points = self.find_intersections_with_bounds(
          planet_model,
          &normalized_z_plane,
          bounds,
          Self::NO_BOUNDS,
        )?;
        for point in &points {
          // eprintln!("Point {point} gives residuals {} and {}",
          //     self.evaluate(point), normalized_z_plane.evaluate(point));
          debug_assert!(planet_model.point_on_surface(point));
          Self::add_point(bounds_info, bounds, point)?;
        }
      } else {
        // eprintln!("Plane perpendicular to Z");
        // A horizontal circle has constant Z. Take the first point at y = 0,
        // trying x = 0 only if the first intersection is empty. This step
        // records only Z and does not apply the membership constraints.
        let mut points = self.find_intersections_with_bounds(
          planet_model,
          &Self::NORMAL_Y_PLANE,
          Self::NO_BOUNDS,
          Self::NO_BOUNDS,
        )?;
        if points.is_empty() {
          points = self.find_intersections_with_bounds(
            planet_model,
            &Self::NORMAL_X_PLANE,
            Self::NO_BOUNDS,
            Self::NO_BOUNDS,
          )?;
        }
        if points.is_empty() {
          // If both sections miss the surface, use -C as the fallback Z value.
          bounds_info.add_z_value(&GeoPoint::from_xyz(0.0, 0.0, -self.z));
        } else {
          bounds_info.add_z_value(&points[0]);
        }
      }
    }

    // Both Lagrange multiplier systems use T = (A^2 + B^2) R^2 + C^2 S^2,
    // k = 1/T and r = 2 D k. Here ab_squared is R^2 and c_squared is S^2.
    let k = 1.0
      / ((self.x * self.x + self.y * self.y) * planet_model.xy_scaling * planet_model.xy_scaling
        + self.z * self.z * planet_model.z_scaling * planet_model.z_scaling);
    let ab_squared = planet_model.xy_scaling * planet_model.xy_scaling;
    let c_squared = planet_model.z_scaling * planet_model.z_scaling;
    let plane_a_squared = plane_a * plane_a;
    let plane_b_squared = plane_b * plane_b;
    let plane_c_squared = plane_c * plane_c;

    let r = 2.0 * self.d * k;
    let r_squared = r * r;

    // For both X and Y extrema, the reconstructed points can miss either
    // equation by more than the tolerance. Leave these diagnostic checks
    // disabled for each root, including the linear case.
    // debug_assert!(planet_model.point_on_surface(&point), "{point} missed {planet_model}");
    // debug_assert!(self.evaluate_is_zero(&point), "Residual = {}", self.evaluate(&point));
    if !bounds_info.is_smallest_min_x(planet_model) || !bounds_info.is_largest_max_x(planet_model) {
      // For the X extrema, maximize or minimize f = x subject to
      //   g = A x + B y + C z + D = 0
      //   h = (x^2 + y^2)/R^2 + z^2/S^2 - 1 = 0.
      // At a regular extremum, grad(f) = l grad(g) + m grad(h), so
      //   (1, 0, 0) = l (A, B, C) + 2m (x/R^2, y/R^2, z/S^2).
      // For nonzero m, solve for the coordinates to obtain
      //   2m (x, y, z) = ((1 - l A) R^2, -l B R^2, -l C S^2).
      // Substitution into g = 0 gives l T = A R^2 + 2m D, hence l = r m + q.
      // In detail, 2m g = A R² - l ((A² + B²) R² + C² S²) + 2m D = 0.

      // For X, q = A R^2 k. The Y calculation below uses B in place of A.
      let q = plane_a * ab_squared * k;
      let q_squared = q * q;

      // Multiplying h = 0 by 4m^2 gives R^2 - 2 A R^2 l + T l^2 - 4m^2 = 0.
      // Indeed, (1 - l A)² R² + l² B² R² + l² C² S² = 4m².
      // Substitute l = r m + q and collect powers of m in a m^2 + b m + c = 0.
      //   a = T r^2 - 4
      //   b = 2 T r q - 2 A R^2 r
      //   c = T q^2 + R^2 - 2 A R^2 q
      // In exact arithmetic b vanishes because T q = A R^2. The expanded
      // coefficients below retain the residual from floating-point rounding.
      let a = plane_a_squared * ab_squared * r_squared
        + plane_b_squared * ab_squared * r_squared
        + plane_c_squared * c_squared * r_squared
        - 4.0;
      let b = -2.0 * plane_a * ab_squared * r
        + 2.0 * plane_a_squared * ab_squared * r * q
        + 2.0 * plane_b_squared * ab_squared * r * q
        + 2.0 * plane_c_squared * c_squared * r * q;
      let c = ab_squared - 2.0 * plane_a * ab_squared * q
        + plane_a_squared * ab_squared * q_squared
        + plane_b_squared * ab_squared * q_squared
        + plane_c_squared * c_squared * q_squared;

      if a.abs() >= Vector::MINIMUM_RESOLUTION_SQUARED {
        let sqrt_term = b * b - 4.0 * a * c;
        if sqrt_term.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
          // A discriminant within the squared tolerance gives a repeated root.
          let m = -b / (2.0 * a);
          // Recover the coordinates only if m is large enough for division.
          if m.abs() >= Vector::MINIMUM_RESOLUTION {
            let l = r * m + q;
            let denom0 = 0.5 / m;
            let the_point = GeoPoint::from_xyz(
              (1.0 - l * plane_a) * ab_squared * denom0,
              -l * plane_b * ab_squared * denom0,
              -l * plane_c * c_squared * denom0,
            );
            // Rounding can put a reconstructed extremum outside the tolerances
            // for the plane and the ellipsoid. Test the shape bounds directly.
            Self::add_point(bounds_info, bounds, &the_point)?;
          } else {
            // Treat the section as having constant x. The plane equation
            // A x + D = 0 fixes the bound without dividing by m.
            bounds_info.add_x_value_double(-self.d / plane_a);
          }
        } else if sqrt_term > 0.0 {
          // Check each root against the quadratic before reconstructing the points.
          let sqrt_result = sqrt_term.sqrt();
          let common_denom = 0.5 / a;
          let m1 = (-b + sqrt_result) * common_denom;
          debug_assert!((a * m1 * m1 + b * m1 + c).abs() < Vector::MINIMUM_RESOLUTION);
          let m2 = (-b - sqrt_result) * common_denom;
          debug_assert!((a * m2 * m2 + b * m2 + c).abs() < Vector::MINIMUM_RESOLUTION);
          if m1.abs() >= Vector::MINIMUM_RESOLUTION || m2.abs() >= Vector::MINIMUM_RESOLUTION {
            let l1 = r * m1 + q;
            let l2 = r * m2 + q;
            // If either root is large enough, reconstruct both candidates
            // and apply the bounds in root order.
            let denom1 = 0.5 / m1;
            let denom2 = 0.5 / m2;
            let the_point1 = GeoPoint::from_xyz(
              (1.0 - l1 * plane_a) * ab_squared * denom1,
              -l1 * plane_b * ab_squared * denom1,
              -l1 * plane_c * c_squared * denom1,
            );
            let the_point2 = GeoPoint::from_xyz(
              (1.0 - l2 * plane_a) * ab_squared * denom2,
              -l2 * plane_b * ab_squared * denom2,
              -l2 * plane_c * c_squared * denom2,
            );
            Self::add_point(bounds_info, bounds, &the_point1)?;
            Self::add_point(bounds_info, bounds, &the_point2)?;
          } else {
            // Both roots are too small. Use the constant X bound.
            bounds_info.add_x_value_double(-self.d / plane_a);
          }
        } else {
          // A negative discriminant outside the tolerance gives no X candidates.
        }
      } else if b.abs() > Vector::MINIMUM_RESOLUTION_SQUARED {
        // The quadratic term is negligible. Solve b m + c = 0 instead.
        let m = -c / b;
        let l = r * m + q;
        let denom0 = 0.5 / m;
        let the_point = GeoPoint::from_xyz(
          (1.0 - l * plane_a) * ab_squared * denom0,
          -l * plane_b * ab_squared * denom0,
          -l * plane_c * c_squared * denom0,
        );
        Self::add_point(bounds_info, bounds, &the_point)?;
      } else {
        // Neither coefficient is large enough to determine m.
      }
    }

    // Points accepted while computing X may already cover the full Y range.
    if !bounds_info.is_smallest_min_y(planet_model) || !bounds_info.is_largest_max_y(planet_model) {
      // For the Y extrema, use f = y with the same constraints g = h = 0.
      // The gradient equation now reads
      //   (0, 1, 0) = l (A, B, C) + 2m (x/R^2, y/R^2, z/S^2).
      // For nonzero m this gives
      //   2m (x, y, z) = (-l A R^2, (1 - l B) R^2, -l C S^2).
      // The plane equation gives l T = B R^2 + 2m D, so l = r m + q.
      // Here 2m g = B R² - l ((A² + B²) R² + C² S²) + 2m D = 0.

      // Use B in place of A in q. The values of T, k and r are unchanged.
      let q = plane_b * ab_squared * k;
      let q_squared = q * q;

      // The ellipsoid equation becomes R^2 - 2 B R^2 l + T l^2 - 4m^2 = 0.
      // Before expansion this is l² A² R² + (1 - l B)² R² + l² C² S² = 4m².
      // Substitution gives a m^2 + b m + c = 0 with
      //   a = T r^2 - 4
      //   b = 2 T r q - 2 B R^2 r
      //   c = T q^2 + R^2 - 2 B R^2 q.
      // The expanded form keeps the X, Y and Z terms in that order.
      let a = plane_a_squared * ab_squared * r_squared
        + plane_b_squared * ab_squared * r_squared
        + plane_c_squared * c_squared * r_squared
        - 4.0;
      let b = 2.0 * plane_a_squared * ab_squared * r * q - 2.0 * plane_b * ab_squared * r
        + 2.0 * plane_b_squared * ab_squared * r * q
        + 2.0 * plane_c_squared * c_squared * r * q;
      let c = plane_a_squared * ab_squared * q_squared + ab_squared
        - 2.0 * plane_b * ab_squared * q
        + plane_b_squared * ab_squared * q_squared
        + plane_c_squared * c_squared * q_squared;

      if a.abs() >= Vector::MINIMUM_RESOLUTION_SQUARED {
        let sqrt_term = b * b - 4.0 * a * c;
        if sqrt_term.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
          // Treat a discriminant within the squared tolerance as a repeated root.
          let m = -b / (2.0 * a);
          // Recover the coordinates only if m is large enough for division.
          if m.abs() >= Vector::MINIMUM_RESOLUTION {
            let l = r * m + q;
            let denom0 = 0.5 / m;
            let the_point = GeoPoint::from_xyz(
              -l * plane_a * ab_squared * denom0,
              (1.0 - l * plane_b) * ab_squared * denom0,
              -l * plane_c * c_squared * denom0,
            );
            Self::add_point(bounds_info, bounds, &the_point)?;
          } else {
            // For a constant Y section, B y + D = 0 fixes the bound directly.
            bounds_info.add_y_value_double(-self.d / plane_b);
          }
        } else if sqrt_term > 0.0 {
          // Check both roots before testing either candidate against the bounds.
          let sqrt_result = sqrt_term.sqrt();
          let common_denom = 0.5 / a;
          let m1 = (-b + sqrt_result) * common_denom;
          debug_assert!((a * m1 * m1 + b * m1 + c).abs() < Vector::MINIMUM_RESOLUTION);
          let m2 = (-b - sqrt_result) * common_denom;
          debug_assert!((a * m2 * m2 + b * m2 + c).abs() < Vector::MINIMUM_RESOLUTION);
          if m1.abs() >= Vector::MINIMUM_RESOLUTION || m2.abs() >= Vector::MINIMUM_RESOLUTION {
            let l1 = r * m1 + q;
            let l2 = r * m2 + q;
            // As for X, reconstruct both points if either root is large enough.
            let denom1 = 0.5 / m1;
            let denom2 = 0.5 / m2;
            let the_point1 = GeoPoint::from_xyz(
              -l1 * plane_a * ab_squared * denom1,
              (1.0 - l1 * plane_b) * ab_squared * denom1,
              -l1 * plane_c * c_squared * denom1,
            );
            let the_point2 = GeoPoint::from_xyz(
              -l2 * plane_a * ab_squared * denom2,
              (1.0 - l2 * plane_b) * ab_squared * denom2,
              -l2 * plane_c * c_squared * denom2,
            );
            Self::add_point(bounds_info, bounds, &the_point1)?;
            Self::add_point(bounds_info, bounds, &the_point2)?;
          } else {
            // Both roots are too small. Use the constant Y bound.
            bounds_info.add_y_value_double(-self.d / plane_b);
          }
        } else {
          // A negative discriminant outside the tolerance gives no Y candidates.
        }
      } else if b.abs() > Vector::MINIMUM_RESOLUTION_SQUARED {
        // The quadratic term is negligible. Solve b m + c = 0 instead.
        let m = -c / b;
        let l = r * m + q;
        let denom0 = 0.5 / m;
        let the_point = GeoPoint::from_xyz(
          -l * plane_a * ab_squared * denom0,
          (1.0 - l * plane_b) * ab_squared * denom0,
          -l * plane_c * c_squared * denom0,
        );
        Self::add_point(bounds_info, bounds, &the_point)?;
      } else {
        // Neither coefficient is large enough to determine m.
      }
    }
    Ok(())
  }

  /// Extends the latitude and longitude bounds at intersections with `p` on
  /// the planet. Each candidate from the two planes' error envelopes must
  /// satisfy `bounds`. If an offset line misses the surface, all geographic
  /// limits are removed.
  ///
  /// # Errors
  ///
  /// Propagates membership errors without undoing earlier updates to `bounds_info`.
  pub fn record_lat_lon_bounds_with_plane<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    bounds_info: &mut LatLonBounds,
    p: &Plane,
    bounds: &[&M],
  ) -> Result<()> {
    self.find_intersection_bounds(planet_model, bounds_info, p, bounds)
  }

  /// Extends the latitude and longitude bounds of the arc cut out by this plane
  /// and `bounds`. Latitude candidates can also extend the longitude range.
  ///
  /// Latitude extrema come from a vertical section of the ellipsoid. Longitude
  /// extrema follow from the directions of the tangents to the XY projection.
  /// Skip either calculation when the corresponding limits are already unrestricted.
  ///
  /// # Errors
  ///
  /// Propagates membership errors without undoing earlier updates to `bounds_info`.
  pub fn record_lat_lon_bounds<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    bounds_info: &mut LatLonBounds,
    bounds: &[&M],
  ) -> Result<()> {
    // Write the plane as A x + B y + C z + D = 0. Let R and S be the planet's
    // equatorial and polar radii, respectively.
    let plane_a = self.x;
    let plane_b = self.y;
    let plane_c = self.z;

    // On this ellipsoid latitude increases with Z. Look for both extrema
    // as long as either latitude limit can still change.
    if !bounds_info.check_no_top_latitude_bound() || !bounds_info.check_no_bottom_latitude_bound() {
      // eprintln!("Computing latitude limits for {self}");
      // For a nonhorizontal section the vertical plane B x - A y = 0 contains
      // both latitude extrema. Its intersection with the section gives at most
      // two candidates before filtering.
      if plane_a.abs() >= Vector::MINIMUM_RESOLUTION || plane_b.abs() >= Vector::MINIMUM_RESOLUTION
      {
        let vertical_plane = expect_invariant!(
          Self::construct_normalized_z_plane(plane_a, plane_b),
          "at least one XY component meets minimum resolution"
        );
        let points = self.find_intersections_with_bounds(
          planet_model,
          &vertical_plane,
          bounds,
          Self::NO_BOUNDS,
        )?;
        for point in &points {
          Self::add_point(bounds_info, bounds, point)?;
        }
      } else {
        // A horizontal circle has constant latitude. Use the first point at
        // x = 0, trying y = 0 only if necessary. Only its latitude matters.
        let mut points = self.find_intersections_with_bounds(
          planet_model,
          &Self::NORMAL_X_PLANE,
          Self::NO_BOUNDS,
          Self::NO_BOUNDS,
        )?;
        if points.is_empty() {
          points = self.find_intersections_with_bounds(
            planet_model,
            &Self::NORMAL_Y_PLANE,
            Self::NO_BOUNDS,
            Self::NO_BOUNDS,
          )?;
        }
        if points.is_empty() {
          // If both sections miss, use the latitude of the vector (0, 0, -C).
          bounds_info.add_z_value(&GeoPoint::from_xyz(0.0, 0.0, -self.z));
        } else {
          bounds_info.add_z_value(&points[0]);
        }
      }
    }

    // eprintln!("Finished latitude bounds");
    // An earlier update may already have removed the longitude limit.
    if !bounds_info.check_no_longitude_bound() {
      // eprintln!("Computing longitude limits for {self}");
      // println!("A={plane_a} B={plane_b} C={plane_c} D={}", self.d);
      // Longitude is the polar angle of the projection onto the XY plane.

      let a;
      let b;
      let c;

      if plane_c.abs() < Vector::MINIMUM_RESOLUTION {
        // println!("The projected ellipse has zero width");
        // Treat the section as vertical. It projects to a segment of
        // A x + B y + D = 0. When D is also negligible the line passes through
        // the origin, so this step adds no longitude candidates.
        if self.d.abs() >= Vector::MINIMUM_RESOLUTION {
          // The endpoints lie on the equator x^2 + y^2 = R^2. Eliminate the
          // coordinate with the larger absolute coefficient to limit division error.
          if plane_a.abs() > plane_b.abs() {
            // Substitute x = (-B y - D)/A and multiply by A^2/R^2 to obtain
            //   ((A^2 + B^2)/R^2) y^2 + (2 B D/R^2) y + D^2/R^2 - A^2 = 0.
            // A discriminant within the squared tolerance gives a single endpoint.
            // Otherwise a positive discriminant gives two points, both at z = 0.

            a = plane_b * plane_b * planet_model.inverse_xy_scaling_squared
              + plane_a * plane_a * planet_model.inverse_xy_scaling_squared;
            b = 2.0 * plane_b * self.d * planet_model.inverse_xy_scaling_squared;
            c = self.d * self.d * planet_model.inverse_xy_scaling_squared - plane_a * plane_a;

            let sqrt_clause = b * b - 4.0 * a * c;

            if sqrt_clause.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
              let y0 = -b / (2.0 * a);
              let x0 = (-self.d - plane_b * y0) / plane_a;
              let z0 = 0.0;
              Self::add_point(bounds_info, bounds, &GeoPoint::from_xyz(x0, y0, z0))?;
            } else if sqrt_clause > 0.0 {
              let sqrt_result = sqrt_clause.sqrt();
              let denom = 1.0 / (2.0 * a);
              let h_denom = 1.0 / plane_a;

              let y0a = (-b + sqrt_result) * denom;
              let y0b = (-b - sqrt_result) * denom;

              let x0a = (-self.d - plane_b * y0a) * h_denom;
              let x0b = (-self.d - plane_b * y0b) * h_denom;

              let z0a = 0.0;
              let z0b = 0.0;

              Self::add_point(bounds_info, bounds, &GeoPoint::from_xyz(x0a, y0a, z0a))?;
              Self::add_point(bounds_info, bounds, &GeoPoint::from_xyz(x0b, y0b, z0b))?;
            }
          } else {
            // Substitute y = (-A x - D)/B to obtain the corresponding quadratic
            //   ((A^2 + B^2)/R^2) x^2 + (2 A D/R^2) x + D^2/R^2 - B^2 = 0.
            a = plane_b * plane_b * planet_model.inverse_xy_scaling_squared
              + plane_a * plane_a * planet_model.inverse_xy_scaling_squared;
            b = 2.0 * plane_a * self.d * planet_model.inverse_xy_scaling_squared;
            c = self.d * self.d * planet_model.inverse_xy_scaling_squared - plane_b * plane_b;

            let sqrt_clause = b * b - 4.0 * a * c;

            if sqrt_clause.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
              let x0 = -b / (2.0 * a);
              let y0 = (-self.d - plane_a * x0) / plane_b;
              let z0 = 0.0;
              Self::add_point(bounds_info, bounds, &GeoPoint::from_xyz(x0, y0, z0))?;
            } else if sqrt_clause > 0.0 {
              let sqrt_result = sqrt_clause.sqrt();
              let denom = 1.0 / (2.0 * a);
              let i_denom = 1.0 / plane_b;

              let x0a = (-b + sqrt_result) * denom;
              let x0b = (-b - sqrt_result) * denom;
              let y0a = (-self.d - plane_a * x0a) * i_denom;
              let y0b = (-self.d - plane_a * x0b) * i_denom;
              let z0a = 0.0;
              let z0b = 0.0;

              Self::add_point(bounds_info, bounds, &GeoPoint::from_xyz(x0a, y0a, z0a))?;
              Self::add_point(bounds_info, bounds, &GeoPoint::from_xyz(x0b, y0b, z0b))?;
            }
          }
        }
      } else {
        // eprintln!("General longitude bounds");
        // For nonzero C, project the section by eliminating z = (-A x - B y - D)/C.
        // Substituting into the ellipsoid equation and multiplying by C^2 gives
        //   C^2 (x^2 + y^2)/R^2 + (A x + B y + D)^2/S^2 = C^2.

        // Group the terms of the projected conic as
        //   Q(x, y) = E x^2 + F y^2 + G x y + H x + I y + J = 0.
        // The angle of (x, y) gives the longitude. Recover z from the plane for
        // the membership checks. These coordinates need not have unit length.
        // In particular, E = C²/R² + A²/S², F = C²/R² + B²/S² and G = 2AB/S².
        // The remaining terms are H = 2AD/S², I = 2BD/S² and J = D²/S² - C².
        let e = plane_a * plane_a * planet_model.inverse_z_scaling_squared
          + plane_c * plane_c * planet_model.inverse_xy_scaling_squared;
        let f = plane_b * plane_b * planet_model.inverse_z_scaling_squared
          + plane_c * plane_c * planet_model.inverse_xy_scaling_squared;
        let g = 2.0 * plane_a * plane_b * planet_model.inverse_z_scaling_squared;
        let h = 2.0 * plane_a * self.d * planet_model.inverse_z_scaling_squared;
        let i = 2.0 * plane_b * self.d * planet_model.inverse_z_scaling_squared;
        let j = self.d * self.d * planet_model.inverse_z_scaling_squared - plane_c * plane_c;
        // eprintln!("E={e} F={f} G={g} H={h} I={i} J={j}");

        // Q(0, 0) = J. Only seek tangents from the origin when it is outside
        // the projected ellipse and J reaches MINIMUM_RESOLUTION.
        if j.abs() >= Vector::MINIMUM_RESOLUTION && j > 0.0 {
          // Differentiate Q = 0 along the projected curve.
          //   (2 E x + G y + H) dx + (2 F y + G x + I) dy = 0.
          // Where defined, the tangent slope dy/dx must equal y/x.
          // At a longitude extremum the radius vector (x, y) is tangent to the
          // ellipse, so it is perpendicular to the gradient of Q. This also covers
          // vertical tangents without dividing by a slope.
          //   x (2 E x + G y + H) + y (2 F y + G x + I) = 0.
          // Subtracting this equation from 2 Q = 0 cancels the quadratic terms.
          // Both points of tangency therefore lie on the line
          //   H x + I y + 2 J = 0.
          // On this line Q = 0 reduces to E x^2 + F y^2 + G x y - J = 0.
          // Eliminate the coordinate with the larger absolute linear coefficient.

          if h.abs() > i.abs() {
            // eprintln!("Solving the quadratic in y");
            // Substitute x = (-2 J - I y)/H and multiply by H^2 to get
            //   E (2 J + I y)^2 + F H^2 y^2 - G H (2 J + I y) y - J H^2 = 0.
            // Collect powers of y to solve a y^2 + b y + c = 0.

            a = e * i * i - g * h * i + f * h * h;
            b = 4.0 * e * i * j - 2.0 * g * h * j;
            c = 4.0 * e * j * j - j * h * h;

            let sqrt_clause = b * b - 4.0 * a * c;
            // println!("a={a} b={b} c={c} discriminant={sqrt_clause}");

            // Use MINIMUM_RESOLUTION_CUBED for the tangent discriminant.
            // Recover x from the line through the two tangent points and z from
            // the original plane.
            if sqrt_clause.abs() < Vector::MINIMUM_RESOLUTION_CUBED {
              // eprintln!("One solution");
              let y0 = -b / (2.0 * a);
              let x0 = (-2.0 * j - i * y0) / h;
              let z0 = (-plane_a * x0 - plane_b * y0 - self.d) / plane_c;

              Self::add_point(bounds_info, bounds, &GeoPoint::from_xyz(x0, y0, z0))?;
            } else if sqrt_clause > 0.0 {
              // eprintln!("Two solutions");
              let sqrt_result = sqrt_clause.sqrt();
              let denom = 1.0 / (2.0 * a);
              let h_denom = 1.0 / h;
              let c_denom = 1.0 / plane_c;

              let y0a = (-b + sqrt_result) * denom;
              let y0b = (-b - sqrt_result) * denom;
              let x0a = (-2.0 * j - i * y0a) * h_denom;
              let x0b = (-2.0 * j - i * y0b) * h_denom;
              let z0a = (-plane_a * x0a - plane_b * y0a - self.d) * c_denom;
              let z0b = (-plane_a * x0b - plane_b * y0b - self.d) * c_denom;

              Self::add_point(bounds_info, bounds, &GeoPoint::from_xyz(x0a, y0a, z0a))?;
              Self::add_point(bounds_info, bounds, &GeoPoint::from_xyz(x0b, y0b, z0b))?;
            }
          } else {
            // eprintln!("Solving the quadratic in x");
            // Substitute y = (-2 J - H x)/I and multiply by I^2 to get
            //   E I^2 x^2 + F (2 J + H x)^2 - G I (2 J + H x) x - J I^2 = 0.
            // Collect powers of x to solve a x^2 + b x + c = 0.

            a = e * i * i - g * h * i + f * h * h;
            b = 4.0 * f * h * j - 2.0 * g * i * j;
            c = 4.0 * f * j * j - j * i * i;

            let sqrt_clause = b * b - 4.0 * a * c;
            // println!("a={a} b={b} c={c} discriminant={sqrt_clause}");
            // Use the same cubed tolerance, this time recovering y before z.
            if sqrt_clause.abs() < Vector::MINIMUM_RESOLUTION_CUBED {
              // eprintln!("One solution with discriminant {sqrt_clause}");
              let x0 = -b / (2.0 * a);
              let y0 = (-2.0 * j - h * x0) / i;
              let z0 = (-plane_a * x0 - plane_b * y0 - self.d) / plane_c;
              // The tangent point must satisfy 2 E x² + 2 F y² + 2 G xy + H x + I y = 0.
              Self::add_point(bounds_info, bounds, &GeoPoint::from_xyz(x0, y0, z0))?;
            } else if sqrt_clause > 0.0 {
              // eprintln!("Two solutions");
              let sqrt_result = sqrt_clause.sqrt();
              let denom = 1.0 / (2.0 * a);
              let i_denom = 1.0 / i;
              let c_denom = 1.0 / plane_c;

              let x0a = (-b + sqrt_result) * denom;
              let x0b = (-b - sqrt_result) * denom;
              let y0a = (-2.0 * j - h * x0a) * i_denom;
              let y0b = (-2.0 * j - h * x0b) * i_denom;
              let z0a = (-plane_a * x0a - plane_b * y0a - self.d) * c_denom;
              let z0b = (-plane_a * x0b - plane_b * y0b - self.d) * c_denom;

              Self::add_point(bounds_info, bounds, &GeoPoint::from_xyz(x0a, y0a, z0a))?;
              Self::add_point(bounds_info, bounds, &GeoPoint::from_xyz(x0b, y0b, z0b))?;
            }
          }
        }
      }
    }
    Ok(())
  }

  /// Adds `point` only if every membership constraint accepts it.
  fn add_point<B: Bounds, M: Membership + ?Sized>(
    bounds_info: &mut B,
    bounds: &[&M],
    point: &GeoPoint,
  ) -> Result<()> {
    // Test the point itself even when its coordinates passed the intersection
    // checks. A constraint can implement a separate vector test.
    for bound in bounds {
      if !bound.is_within_vector(point)? {
        return Ok(());
      }
    }
    bounds_info.add_point(point);
    Ok(())
  }

  /// Tests whether this plane and `q` share a point on the planet's surface
  /// that satisfies both `bounds` and `more_bounds`. Tangency counts.
  ///
  /// For coincident planes, supply points where the respective bounds meet
  /// the plane in `notable_points` and `more_notable_points`. Any sample that
  /// satisfies all constraints establishes overlap. With no samples the
  /// coincident case returns `false`.
  /// Each section can supply its own points or borrow them from its edges.
  /// Use [`Self::NO_POINTS`] for a section without samples.
  ///
  /// # Errors
  ///
  /// Propagates membership errors up to the first qualifying point.
  pub fn intersects<
    P: AsRef<GeoPoint>,
    Q: AsRef<GeoPoint>,
    M: Membership + ?Sized,
    N: Membership + ?Sized,
  >(
    &self,
    planet_model: &PlanetModel,
    q: &Plane,
    notable_points: &[P],
    more_notable_points: &[Q],
    bounds: &[&M],
    more_bounds: &[&N],
  ) -> Result<bool> {
    // eprintln!("Does {self} intersect {q}?");
    // Coincident planes have no unique intersection line. Test the boundary
    // samples of each section against both sets of constraints instead.
    if self.is_numerically_identical(q) {
      // A single shared sample establishes an intersection.
      for p in notable_points {
        if Self::meets_all_bounds_with_more(p.as_ref(), bounds, more_bounds)? {
          return Ok(true);
        }
      }
      for p in more_notable_points {
        if Self::meets_all_bounds_with_more(p.as_ref(), bounds, more_bounds)? {
          return Ok(true);
        }
      }

      return Ok(false);
    }

    // Solve directly so a hit needs neither a point allocation nor a check of the other root.

    // Use the cross product of the normals as the unscaled line direction.
    let line_vector_x = self.y * q.z - self.z * q.y;
    let line_vector_y = self.z * q.x - self.x * q.z;
    let line_vector_z = self.x * q.y - self.y * q.x;

    if line_vector_x.abs() < Vector::MINIMUM_RESOLUTION
      && line_vector_y.abs() < Vector::MINIMUM_RESOLUTION
      && line_vector_z.abs() < Vector::MINIMUM_RESOLUTION
    {
      // Parallel normals give no unique line.

      return Ok(false);
    }

    // Find P0 on the line P(t) = P0 + t v by setting one coordinate to zero.
    // As in find_intersections_with_bounds, use Cramer's rule on the coordinate
    // pair with the largest absolute determinant to limit rounding error.
    let denom_yz = self.y * q.z - self.z * q.y;
    let denom_xz = self.x * q.z - self.z * q.x;
    let denom_xy = self.x * q.y - self.y * q.x;
    let (x0, y0, z0) = if denom_yz.abs() >= denom_xz.abs() && denom_yz.abs() >= denom_xy.abs() {
      // Set x0 = 0 and solve for y0 and z0.
      if denom_yz.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        return Ok(false);
      }
      let denom = 1.0 / denom_yz;
      (
        0.0,
        (-self.d * q.z - self.z * -q.d) * denom,
        (self.y * -q.d + self.d * q.y) * denom,
      )
    } else if denom_xz.abs() >= denom_xy.abs() && denom_xz.abs() >= denom_yz.abs() {
      // Set y0 = 0 and solve for x0 and z0.
      if denom_xz.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        return Ok(false);
      }
      let denom = 1.0 / denom_xz;
      (
        (-self.d * q.z - self.z * -q.d) * denom,
        0.0,
        (self.x * -q.d + self.d * q.x) * denom,
      )
    } else {
      // Set z0 = 0 and solve for x0 and y0.
      if denom_xy.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        return Ok(false);
      }
      let denom = 1.0 / denom_xy;
      (
        (-self.d * q.y - self.y * -q.d) * denom,
        (self.x * -q.d + self.d * q.x) * denom,
        0.0,
      )
    };

    // Substitute P0 + t v into the ellipsoid equation to get a t² + b t + c = 0.
    // The equatorial radius scales X and Y. The polar radius scales Z.
    let a = line_vector_x * line_vector_x * planet_model.inverse_xy_scaling_squared
      + line_vector_y * line_vector_y * planet_model.inverse_xy_scaling_squared
      + line_vector_z * line_vector_z * planet_model.inverse_z_scaling_squared;
    let b = 2.0
      * (line_vector_x * x0 * planet_model.inverse_xy_scaling_squared
        + line_vector_y * y0 * planet_model.inverse_xy_scaling_squared
        + line_vector_z * z0 * planet_model.inverse_z_scaling_squared);
    let c = x0 * x0 * planet_model.inverse_xy_scaling_squared
      + y0 * y0 * planet_model.inverse_xy_scaling_squared
      + z0 * z0 * planet_model.inverse_z_scaling_squared
      - 1.0;

    let b_squared_minus = b * b - 4.0 * a * c;
    if b_squared_minus.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
      let inverse_2a = 1.0 / (2.0 * a);
      // The line touches the surface at a single point.
      let t = -b * inverse_2a;
      // Test its coordinates directly against both sets of bounds.
      let point_x = line_vector_x * t + x0;
      let point_y = line_vector_y * t + y0;
      let point_z = line_vector_z * t + z0;
      for bound in bounds {
        if !bound.is_within(point_x, point_y, point_z)? {
          return Ok(false);
        }
      }
      for bound in more_bounds {
        if !bound.is_within(point_x, point_y, point_z)? {
          return Ok(false);
        }
      }
      Ok(true)
    } else if b_squared_minus > 0.0 {
      let inverse_2a = 1.0 / (2.0 * a);
      // Visit the root with the positive square-root term first.
      let sqrt_term = b_squared_minus.sqrt();
      let t1 = (-b + sqrt_term) * inverse_2a;
      let t2 = (-b - sqrt_term) * inverse_2a;
      // Defer the coordinates and membership tests for the second root until
      // the first candidate has been rejected.
      let point1_x = line_vector_x * t1 + x0;
      let point1_y = line_vector_y * t1 + y0;
      let point1_z = line_vector_z * t1 + z0;
      let mut point1_valid = true;
      for bound in bounds {
        if !bound.is_within(point1_x, point1_y, point1_z)? {
          point1_valid = false;
          break;
        }
      }
      if point1_valid {
        for bound in more_bounds {
          if !bound.is_within(point1_x, point1_y, point1_z)? {
            point1_valid = false;
            break;
          }
        }
      }
      if point1_valid {
        return Ok(true);
      }
      let point2_x = line_vector_x * t2 + x0;
      let point2_y = line_vector_y * t2 + y0;
      let point2_z = line_vector_z * t2 + z0;
      for bound in bounds {
        if !bound.is_within(point2_x, point2_y, point2_z)? {
          return Ok(false);
        }
      }
      for bound in more_bounds {
        if !bound.is_within(point2_x, point2_y, point2_z)? {
          return Ok(false);
        }
      }
      Ok(true)
    } else {
      // eprintln!("No solutions, so no intersection");
      Ok(false)
    }
  }

  /// Tests whether this plane crosses `q` on the surface of `planet_model`.
  ///
  /// For distinct planes, their intersection line must meet the surface in
  /// two points. At least one must satisfy both `bounds` and `more_bounds`.
  /// A single tangent point cannot establish a crossing.
  ///
  /// For coincident planes, tests `notable_points` and `more_notable_points`
  /// for overlap just as [`Self::intersects`] does.
  ///
  /// # Errors
  ///
  /// Propagates membership errors up to the first qualifying point.
  pub fn crosses<M: Membership + ?Sized, N: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    q: &Plane,
    notable_points: &[GeoPoint],
    more_notable_points: &[GeoPoint],
    bounds: &[&M],
    more_bounds: &[&N],
  ) -> Result<bool> {
    // eprintln!("Does {self} cross {q}?");
    // Coincident planes have no unique intersection line. Test the boundary
    // samples of each section against both sets of constraints instead.
    if self.is_numerically_identical(q) {
      // Use the same sample order as intersects for this special case.
      for p in notable_points {
        if Self::meets_all_bounds_with_more(p, bounds, more_bounds)? {
          return Ok(true);
        }
      }
      for p in more_notable_points {
        if Self::meets_all_bounds_with_more(p, bounds, more_bounds)? {
          return Ok(true);
        }
      }

      return Ok(false);
    }

    // Solve directly so the first admissible root can end the search without allocating points.

    // Use the cross product of the normals as the unscaled line direction.
    let line_vector_x = self.y * q.z - self.z * q.y;
    let line_vector_y = self.z * q.x - self.x * q.z;
    let line_vector_z = self.x * q.y - self.y * q.x;

    if line_vector_x.abs() < Vector::MINIMUM_RESOLUTION
      && line_vector_y.abs() < Vector::MINIMUM_RESOLUTION
      && line_vector_z.abs() < Vector::MINIMUM_RESOLUTION
    {
      // Parallel normals give no unique line.

      return Ok(false);
    }

    // Find P0 on the line P(t) = P0 + t v by setting one coordinate to zero.
    // As in find_intersections_with_bounds, use Cramer's rule on the coordinate
    // pair with the largest absolute determinant to limit rounding error.
    let denom_yz = self.y * q.z - self.z * q.y;
    let denom_xz = self.x * q.z - self.z * q.x;
    let denom_xy = self.x * q.y - self.y * q.x;
    let (x0, y0, z0) = if denom_yz.abs() >= denom_xz.abs() && denom_yz.abs() >= denom_xy.abs() {
      // Set x0 = 0 and solve for y0 and z0.
      if denom_yz.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        return Ok(false);
      }
      let denom = 1.0 / denom_yz;
      (
        0.0,
        (-self.d * q.z - self.z * -q.d) * denom,
        (self.y * -q.d + self.d * q.y) * denom,
      )
    } else if denom_xz.abs() >= denom_xy.abs() && denom_xz.abs() >= denom_yz.abs() {
      // Set y0 = 0 and solve for x0 and z0.
      if denom_xz.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        return Ok(false);
      }
      let denom = 1.0 / denom_xz;
      (
        (-self.d * q.z - self.z * -q.d) * denom,
        0.0,
        (self.x * -q.d + self.d * q.x) * denom,
      )
    } else {
      // Set z0 = 0 and solve for x0 and y0.
      if denom_xy.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
        return Ok(false);
      }
      let denom = 1.0 / denom_xy;
      (
        (-self.d * q.y - self.y * -q.d) * denom,
        (self.x * -q.d + self.d * q.x) * denom,
        0.0,
      )
    };

    // Substitute P0 + t v into the ellipsoid equation to get a t² + b t + c = 0.
    // The equatorial radius scales X and Y. The polar radius scales Z.
    let a = line_vector_x * line_vector_x * planet_model.inverse_xy_scaling_squared
      + line_vector_y * line_vector_y * planet_model.inverse_xy_scaling_squared
      + line_vector_z * line_vector_z * planet_model.inverse_z_scaling_squared;
    let b = 2.0
      * (line_vector_x * x0 * planet_model.inverse_xy_scaling_squared
        + line_vector_y * y0 * planet_model.inverse_xy_scaling_squared
        + line_vector_z * z0 * planet_model.inverse_z_scaling_squared);
    let c = x0 * x0 * planet_model.inverse_xy_scaling_squared
      + y0 * y0 * planet_model.inverse_xy_scaling_squared
      + z0 * z0 * planet_model.inverse_z_scaling_squared
      - 1.0;

    let b_squared_minus = b * b - 4.0 * a * c;
    if b_squared_minus.abs() < Vector::MINIMUM_RESOLUTION_SQUARED {
      // A repeated root gives a tangent. A crossing needs two distinct roots.
      Ok(false)
    } else if b_squared_minus > 0.0 {
      let inverse_2a = 1.0 / (2.0 * a);
      // Visit the root with the positive square-root term first.
      let sqrt_term = b_squared_minus.sqrt();
      let t1 = (-b + sqrt_term) * inverse_2a;
      let t2 = (-b - sqrt_term) * inverse_2a;
      // Defer the coordinates and membership tests for the second root until
      // the first candidate has been rejected.
      let point1_x = line_vector_x * t1 + x0;
      let point1_y = line_vector_y * t1 + y0;
      let point1_z = line_vector_z * t1 + z0;
      let mut point1_valid = true;
      for bound in bounds {
        if !bound.is_within(point1_x, point1_y, point1_z)? {
          point1_valid = false;
          break;
        }
      }
      if point1_valid {
        for bound in more_bounds {
          if !bound.is_within(point1_x, point1_y, point1_z)? {
            point1_valid = false;
            break;
          }
        }
      }
      if point1_valid {
        return Ok(true);
      }
      let point2_x = line_vector_x * t2 + x0;
      let point2_y = line_vector_y * t2 + y0;
      let point2_z = line_vector_z * t2 + z0;
      for bound in bounds {
        if !bound.is_within(point2_x, point2_y, point2_z)? {
          return Ok(false);
        }
      }
      for bound in more_bounds {
        if !bound.is_within(point2_x, point2_y, point2_z)? {
          return Ok(false);
        }
      }
      Ok(true)
    } else {
      // eprintln!("No solutions, so no crossing");
      Ok(false)
    }
  }

  /// Returns whether this plane and `p` are close enough to treat as coincident
  /// when constructing a shape.
  ///
  /// Almost parallel planes can yield unreliable intersections at the required
  /// precision. This test allows a larger deviation from parallelism than
  /// [`Self::is_numerically_identical`] while retaining the same point-on-plane test.
  pub fn is_functionally_identical(&self, p: &Plane) -> bool {
    // Compare the squared length of the cross product with 5 times the resolution.
    // Using the squared resolution here would miss troublesome near-parallel planes.
    let cross1 = self.y * p.z - self.z * p.y;
    let cross2 = self.z * p.x - self.x * p.z;
    let cross3 = self.x * p.y - self.y * p.x;
    // println!("Squared cross product = {}", cross1*cross1 + cross2*cross2 + cross3*cross3);
    if cross1 * cross1 + cross2 * cross2 + cross3 * cross3 >= 5.0 * Vector::MINIMUM_RESOLUTION {
      return false;
    }

    // Parallel planes may still be offset. For the normal n and constant D of p,
    // the point P = -D n / (n · n) satisfies n · P + D = -D + D = 0.
    // Evaluate this plane at P to test whether the two planes coincide.
    let denom = 1.0 / (p.x * p.x + p.y * p.y + p.z * p.z);
    self.evaluate_is_zero_xyz(-p.x * p.d * denom, -p.y * p.d * denom, -p.z * p.d * denom)
  }

  /// Tests whether this plane and `p` coincide within the minimum resolution.
  ///
  /// The normals must be parallel to numerical precision and a point on `p`
  /// must lie on this plane. The normals can point in opposite directions.
  pub fn is_numerically_identical(&self, p: &Plane) -> bool {
    // The squared magnitude of the cross product must be below the squared resolution.
    let cross1 = self.y * p.z - self.z * p.y;
    let cross2 = self.z * p.x - self.x * p.z;
    let cross3 = self.x * p.y - self.y * p.x;
    // println!("Squared cross product = {}", cross1*cross1 + cross2*cross2 + cross3*cross3);
    if cross1 * cross1 + cross2 * cross2 + cross3 * cross3 >= Vector::MINIMUM_RESOLUTION_SQUARED {
      return false;
    }

    // The old test checked each component separately, rejecting the pair if
    // any of |cross1|, |cross2| or |cross3| reached MINIMUM_RESOLUTION.
    // A vector can pass all three checks while its total length exceeds the limit.
    // Project the origin onto p. The resulting point -D n / (n · n) lies on p
    // even when its normal n has not been normalized. Test it against this plane.
    let denom = 1.0 / (p.x * p.x + p.y * p.y + p.z * p.z);
    self.evaluate_is_zero_xyz(-p.x * p.d * denom, -p.y * p.d * denom, -p.z * p.d * denom)
  }

  /// Finds the points on this plane at `arc_distance_value` radians from
  /// `start_point` on `planet_model`.
  ///
  /// The plane must pass through the origin and have a unit normal with a
  /// nonzero XY projection. The two candidates lie in opposite directions
  /// around the section. Returns zero, one or two points that satisfy `bounds`,
  /// with the positive angular displacement first.
  ///
  /// # Errors
  ///
  /// Returns `IllegalState` if the plane misses the origin and `IllegalArgument`
  /// if `start_point` is off the plane. Membership errors propagate when the
  /// two candidates are tested.
  ///
  /// # Panics
  ///
  /// Debug assertions check the rotation angles and the transformed starting
  /// point. A normal parallel to the Z axis has undefined azimuth and fails
  /// the azimuth check.
  pub fn find_arc_distance_points<M: Membership + ?Sized>(
    &self,
    planet_model: &PlanetModel,
    arc_distance_value: f64,
    start_point: &GeoPoint,
    bounds: &[&M],
  ) -> Result<Vec<GeoPoint>> {
    if self.d.abs() >= Vector::MINIMUM_RESOLUTION {
      return Err(LuceneError::illegal_state(
        "Can't find arc distance using plane that doesn't go through origin",
      ));
    }
    if !self.evaluate_is_zero(start_point) {
      return Err(LuceneError::illegal_argument("Start point is not on plane"));
    }
    // Disabled because rounding alone can exceed the squared tolerance.
    // debug_assert!((self.dot_product(self) - 1.0).abs() < Vector::MINIMUM_RESOLUTION_SQUARED);
    // Rotate in XY until the plane contains the Y axis, then in XZ until
    // it coincides with the XY plane. The normal is assumed to have unit
    // length. Even after normalization, rounding can make a check of the
    // squared length against the squared resolution too strict.
    let azimuth_magnitude = (self.x * self.x + self.y * self.y).sqrt();
    let cos_plane_altitude = self.z;
    let sin_plane_altitude = azimuth_magnitude;
    let cos_plane_azimuth = self.x / azimuth_magnitude;
    let sin_plane_azimuth = self.y / azimuth_magnitude;
    debug_assert!(
      (sin_plane_altitude * sin_plane_altitude + cos_plane_altitude * cos_plane_altitude - 1.0)
        .abs()
        < Vector::MINIMUM_RESOLUTION
    );
    debug_assert!(
      (sin_plane_azimuth * sin_plane_azimuth + cos_plane_azimuth * cos_plane_azimuth - 1.0).abs()
        < Vector::MINIMUM_RESOLUTION
    );

    // Rotation through T maps (x, y) to (x cos T - y sin T, x sin T + y cos T).
    // Rotate the starting point by the negative azimuth. Reversing the
    // angle negates its sine and leaves its cosine unchanged.
    let x0 = start_point.x;
    let y0 = start_point.y;
    let z0 = start_point.z;
    let x1 = x0 * cos_plane_azimuth + y0 * sin_plane_azimuth;
    let y1 = -x0 * sin_plane_azimuth + y0 * cos_plane_azimuth;
    let z1 = z0;
    // Rotate by the altitude to bring the starting point into the XY plane.
    let x2 = x1 * cos_plane_altitude - z1 * sin_plane_altitude;
    let y2 = y1;
    let z2 = x1 * sin_plane_altitude + z1 * cos_plane_altitude;
    debug_assert!(z2.abs() < Vector::MINIMUM_RESOLUTION);
    // Use the start angle as the reference for both directions along the arc.
    // Measuring angles relative to the start has the same effect as a final
    // XY rotation placing that point on the positive X axis.
    let start_angle = libm::atan2(y2, x2);
    let point1_angle = start_angle + arc_distance_value;
    let point2_angle = start_angle - arc_distance_value;
    // Convert both angles into points on the unit circle.
    let point1x2 = pxfm::f_cos(point1_angle);
    let point1y2 = pxfm::f_sin(point1_angle);
    let point1z2 = 0.0;
    let point2x2 = pxfm::f_cos(point2_angle);
    let point2y2 = pxfm::f_sin(point2_angle);
    let point2z2 = 0.0;

    // Undo the altitude rotation for both candidates.
    let point1x1 = point1x2 * cos_plane_altitude + point1z2 * sin_plane_altitude;
    let point1y1 = point1y2;
    let point1z1 = -point1x2 * sin_plane_altitude + point1z2 * cos_plane_altitude;
    let point2x1 = point2x2 * cos_plane_altitude + point2z2 * sin_plane_altitude;
    let point2y1 = point2y2;
    let point2z1 = -point2x2 * sin_plane_altitude + point2z2 * cos_plane_altitude;
    // Restore the azimuth in the original XY coordinates.
    let point1x0 = point1x1 * cos_plane_azimuth - point1y1 * sin_plane_azimuth;
    let point1y0 = point1x1 * sin_plane_azimuth + point1y1 * cos_plane_azimuth;
    let point1z0 = point1z1;
    let point2x0 = point2x1 * cos_plane_azimuth - point2y1 * sin_plane_azimuth;
    let point2y0 = point2x1 * sin_plane_azimuth + point2y1 * cos_plane_azimuth;
    let point2z0 = point2z1;

    // Project both directions onto the model before testing membership.
    let point1 = planet_model.create_surface_point_xyz(point1x0, point1y0, point1z0);
    let point2 = planet_model.create_surface_point_xyz(point2x0, point2y0, point2z0);
    let is_point1_inside = Self::meets_all_bounds(&point1, bounds)?;
    let is_point2_inside = Self::meets_all_bounds(&point2, bounds)?;
    if is_point1_inside {
      if is_point2_inside {
        Ok(vec![point1, point2])
      } else {
        Ok(vec![point1])
      }
    } else if is_point2_inside {
      Ok(vec![point2])
    } else {
      Ok(Vec::new())
    }
  }

  /// Tests the coordinates of `p` against every constraint in `bounds`.
  fn meets_all_bounds<M: Membership + ?Sized>(p: &Vector, bounds: &[&M]) -> Result<bool> {
    Self::meets_all_bounds_xyz(p.x, p.y, p.z, bounds)
  }

  /// An empty set accepts every point. Otherwise stop at the first rejection
  /// or error, in the order supplied.
  fn meets_all_bounds_xyz<M: Membership + ?Sized>(
    x: f64,
    y: f64,
    z: f64,
    bounds: &[&M],
  ) -> Result<bool> {
    for bound in bounds {
      if !bound.is_within(x, y, z)? {
        return Ok(false);
      }
    }
    Ok(true)
  }

  /// Checks the coordinates of a notable point against both sets of bounds.
  fn meets_all_bounds_with_more<M: Membership + ?Sized, N: Membership + ?Sized>(
    p: &Vector,
    bounds: &[&M],
    more_bounds: &[&N],
  ) -> Result<bool> {
    Self::meets_all_bounds_xyz_with_more(p.x, p.y, p.z, bounds, more_bounds)
  }

  /// Checks `more_bounds` only after every constraint in `bounds` has accepted
  /// the coordinates.
  fn meets_all_bounds_xyz_with_more<M: Membership + ?Sized, N: Membership + ?Sized>(
    x: f64,
    y: f64,
    z: f64,
    bounds: &[&M],
    more_bounds: &[&N],
  ) -> Result<bool> {
    Ok(
      Self::meets_all_bounds_xyz(x, y, z, bounds)?
        && Self::meets_all_bounds_xyz(x, y, z, more_bounds)?,
    )
  }

  /// Returns the first point shared by this plane, `q` and the surface of
  /// `planet_model`, without applying membership constraints.
  ///
  /// Returns `None` if the planes do not define an intersection line, including
  /// when they coincide, or if the line misses the surface.
  pub fn get_sample_intersection_point(
    &self,
    planet_model: &PlanetModel,
    q: &Plane,
  ) -> Result<Option<GeoPoint>> {
    let intersections =
      self.find_intersections_with_bounds(planet_model, q, Self::NO_BOUNDS, Self::NO_BOUNDS)?;
    Ok(intersections.into_iter().next())
  }

  /// Combines the normal's hash and the bit representation of `D` using the
  /// wrapping arithmetic of `Plane.hashCode()`.
  pub fn hash_code(&self) -> i32 {
    let result = self.vector.hash_code();
    let temp = BitUtil::double_to_long_bits(self.d) as u64;
    result
      .wrapping_mul(31)
      .wrapping_add((temp ^ (temp >> 32)) as i32)
  }
}

impl fmt::Display for Plane {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "[A={}, B={}; C={}; D={}]",
      format_java_float(self.x),
      format_java_float(self.y),
      format_java_float(self.z),
      format_java_float(self.d)
    )
  }
}

impl Hash for Plane {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.vector.hash(state);
    CoreHelper::hash_bits_f64_for_primitive_eq(self.d).hash(state);
  }
}
