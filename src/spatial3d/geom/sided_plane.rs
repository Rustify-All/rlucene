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
use crate::core::util::CoreHelper;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::format_java_float;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::vector::{Vector, VectorBase};
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::ops::Deref;

/// A plane together with the sign of its equation on the accepted side.
///
/// A check point selects the side by the sign of `A*x + B*y + C*z + D`.
/// A zero value leaves the side ambiguous. Once a side has been chosen,
/// points on the plane itself belong to both sides.
///
/// This API is experimental.
#[derive(Clone, Copy, Debug)]
pub struct SidedPlane {
  /// Boundary plane, including the normal and constant term.
  pub plane: Plane,
  /// Sign of the plane equation at a point on the accepted side.
  pub sig_num: f64,
}

impl Deref for SidedPlane {
  type Target = Plane;

  fn deref(&self) -> &Self::Target {
    &self.plane
  }
}

impl VectorBase for SidedPlane {
  fn vector(&self) -> &Vector {
    self.plane.vector()
  }
}

impl SidedPlane {
  /// Keeps the boundary of `sided_plane` and accepts the opposite side.
  pub fn reversed(sided_plane: &Self) -> Self {
    Self {
      plane: Plane::from_vector(sided_plane, sided_plane.d),
      sig_num: -sided_plane.sig_num,
    }
  }

  /// Constructs the plane through the origin, `a` and `b`, accepting the side
  /// containing the check point `(px, py, pz)`.
  ///
  /// # Errors
  ///
  /// Propagates errors from [`Plane::from_points`]. Returns `IllegalArgument`
  /// if the equation evaluates to zero at the check point.
  pub fn from_xyz(px: f64, py: f64, pz: f64, a: &Vector, b: &Vector) -> Result<Self> {
    let plane = Plane::from_points(a, b)?;
    let sig_num = signum(plane.evaluate_xyz(px, py, pz));
    if sig_num == 0.0 {
      return Err(LuceneError::illegal_argument(
        "Cannot determine sidedness because check point is on plane.",
      ));
    }
    Ok(Self { plane, sig_num })
  }

  /// Constructs the plane through the origin, `a` and `b`. The check point
  /// `p` selects the side to accept.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the plane has no well-defined normal or
  /// if `p` evaluates to zero on the plane.
  pub fn new(p: &Vector, a: &Vector, b: &Vector) -> Result<Self> {
    let plane = Plane::from_points(a, b)?;
    let sig_num = signum(plane.evaluate(p));
    if sig_num == 0.0 {
      return Err(LuceneError::illegal_argument(
        "Cannot determine sidedness because check point is on plane.",
      ));
    }
    Ok(Self { plane, sig_num })
  }

  /// Constructs the plane through the origin, `a` and `b` without a check point.
  /// Chooses the positive side of the normal given by `a × b`.
  ///
  /// # Errors
  ///
  /// Propagates errors from [`Plane::from_points`] if the normal cannot be constructed.
  pub fn from_points(a: &Vector, b: &Vector) -> Result<Self> {
    Ok(Self {
      plane: Plane::from_points(a, b)?,
      sig_num: 1.0,
    })
  }

  /// Constructs the plane through the origin, `a` and `(bx, by, bz)`, accepting
  /// the side containing `p`.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the normal cannot be constructed or the
  /// equation evaluates to zero at `p`.
  pub fn from_point_xyz(p: &Vector, a: &Vector, bx: f64, by: f64, bz: f64) -> Result<Self> {
    let plane = Plane::from_point_xyz(a, bx, by, bz)?;
    let sig_num = signum(plane.evaluate(p));
    if sig_num == 0.0 {
      return Err(LuceneError::illegal_argument(
        "Cannot determine sidedness because check point is on plane.",
      ));
    }
    Ok(Self { plane, sig_num })
  }

  /// Constructs the plane through the origin, `a` and `b`. If `on_side` is
  /// true, selects the side containing `p`. Otherwise selects the opposite side.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the normal cannot be constructed or if
  /// `p` lies on the plane and cannot distinguish the two sides.
  pub fn with_side(p: &Vector, on_side: bool, a: &Vector, b: &Vector) -> Result<Self> {
    let plane = Plane::from_points(a, b)?;
    let sig_num = if on_side {
      signum(plane.evaluate(p))
    } else {
      -signum(plane.evaluate(p))
    };
    if sig_num == 0.0 {
      return Err(LuceneError::illegal_argument(
        "Cannot determine sidedness because check point is on plane.",
      ));
    }
    Ok(Self { plane, sig_num })
  }

  /// Constructs a horizontal plane at the latitude whose sine is `sin_lat`.
  /// The planet model determines its Z coordinate. The point `p` selects
  /// which side of that height to accept.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if `p` is at the height of the plane.
  pub fn horizontal(p: &Vector, planet_model: &PlanetModel, sin_lat: f64) -> Result<Self> {
    let plane = Plane::horizontal(planet_model, sin_lat);
    let sig_num = signum(plane.evaluate(p));
    if sig_num == 0.0 {
      return Err(LuceneError::illegal_argument(
        "Cannot determine sidedness because check point is on plane.",
      ));
    }
    Ok(Self { plane, sig_num })
  }

  /// Constructs the vertical plane through the Z axis and `(x, y, 0)`,
  /// accepting the side containing `p`.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the equation evaluates to zero at `p`.
  pub fn vertical(p: &Vector, x: f64, y: f64) -> Result<Self> {
    let plane = Plane::vertical(x, y);
    let sig_num = signum(plane.evaluate(p));
    if sig_num == 0.0 {
      return Err(LuceneError::illegal_argument(
        "Cannot determine sidedness because check point is on plane.",
      ));
    }
    Ok(Self { plane, sig_num })
  }

  /// Uses `(vx, vy, vz)` as the normal and `d` as the constant in the plane
  /// equation. The sign of `vx*p.x + vy*p.y + vz*p.z + d` selects the side.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the equation evaluates to zero at `p`.
  pub fn from_coefficients(p: &Vector, vx: f64, vy: f64, vz: f64, d: f64) -> Result<Self> {
    let plane = Plane::new(vx, vy, vz, d);
    let sig_num = signum(plane.evaluate(p));
    if sig_num == 0.0 {
      return Err(LuceneError::illegal_argument(
        "Cannot determine sidedness because check point is on plane.",
      ));
    }
    Ok(Self { plane, sig_num })
  }

  /// Uses the normal `v` and constant term `d` as supplied. The sign of
  /// `v · p + d` selects the accepted side.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if `p` lies on the plane.
  pub fn from_vector(p: &Vector, v: &Vector, d: f64) -> Result<Self> {
    let plane = Plane::from_vector(v, d);
    let sig_num = signum(plane.evaluate(p));
    if sig_num == 0.0 {
      return Err(LuceneError::illegal_argument(
        "Cannot determine sidedness because check point is on plane.",
      ));
    }
    Ok(Self { plane, sig_num })
  }

  /// Constructs a plane with normal `v` and constant term `d`, accepting
  /// the side containing `(px, py, pz)`.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the check point lies on the plane.
  pub fn from_vector_xyz(px: f64, py: f64, pz: f64, v: &Vector, d: f64) -> Result<Self> {
    let plane = Plane::from_vector(v, d);
    let sig_num = signum(plane.evaluate_xyz(px, py, pz));
    if sig_num == 0.0 {
      return Err(LuceneError::illegal_argument(
        "Cannot determine sidedness because check point is on plane.",
      ));
    }
    Ok(Self { plane, sig_num })
  }

  /// Constructs a plane through `point1` and `point2` whose unit normal is
  /// perpendicular to `normal_vector`. The accepted side contains `inside_point`.
  ///
  /// Returns `None` if `inside_point` lies on the resulting plane.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if the cross product of `normal_vector` and
  /// `point1 - point2` cannot be normalized.
  pub fn construct_normalized_perpendicular_sided_plane(
    inside_point: &Vector,
    normal_vector: &Vector,
    point1: &Vector,
    point2: &Vector,
  ) -> Result<Option<Self>> {
    let points_vector = Vector::new(
      point1.x - point2.x,
      point1.y - point2.y,
      point1.z - point2.z,
    );
    let new_normal_vector = Vector::from_cross_product(normal_vector, &points_vector)?;
    // The plane passes through point1, so D is the negative dot product of
    // the new normal and point1. Only the side selection can still fail.
    Ok(
      Self::from_vector(
        inside_point,
        &new_normal_vector,
        -new_normal_vector.dot_product(point1),
      )
      .ok(),
    )
  }

  /// Constructs the plane through the center, `upper_point` and `lower_point`,
  /// then finds a perpendicular plane through the same two points. Selects
  /// the side of the second plane containing `inside_point`.
  ///
  /// # Errors
  ///
  /// Propagates errors from [`Plane::construct_perpendicular_center_plane_two_points`].
  /// Returns `IllegalArgument` if `inside_point` cannot determine the side.
  pub fn construct_sided_plane_from_two_points(
    inside_point: &Vector,
    upper_point: &Vector,
    lower_point: &Vector,
  ) -> Result<Self> {
    let plane = Plane::construct_perpendicular_center_plane_two_points(upper_point, lower_point)?;
    Self::from_coefficients(inside_point, plane.x, plane.y, plane.z, plane.d)
  }

  /// Constructs a plane perpendicular to `plane` through the origin and
  /// `intersection_point`, accepting the side containing `inside_point`.
  /// The intersection point must lie on the supplied plane.
  ///
  /// # Errors
  ///
  /// Propagates errors from [`Plane::construct_perpendicular_center_plane_one_point`].
  /// Returns `IllegalArgument` if `inside_point` cannot determine the side.
  ///
  /// # Panics
  ///
  /// With debug assertions enabled, panics if `intersection_point` is off `plane`.
  pub fn construct_sided_plane_from_one_point(
    inside_point: &Vector,
    plane: &Plane,
    intersection_point: &Vector,
  ) -> Result<Self> {
    let new_plane =
      Plane::construct_perpendicular_center_plane_one_point(plane, intersection_point)?;
    Self::from_coefficients(
      inside_point,
      new_plane.x,
      new_plane.y,
      new_plane.z,
      new_plane.d,
    )
  }

  /// Constructs a plane through three points with `inside_point` on its
  /// accepted side. Each attempt uses a different vertex as the common
  /// endpoint of two edges and as the point that fixes the offset.
  ///
  /// Returns `None` if all three attempts fail to produce a unit normal
  /// and an unambiguous side.
  pub fn construct_normalized_three_point_sided_plane(
    inside_point: &Vector,
    point1: &Vector,
    point2: &Vector,
    point3: &Vector,
  ) -> Option<Self> {
    let mut rval = Vector::from_cross_product_xyz(
      point1.x - point2.x,
      point1.y - point2.y,
      point1.z - point2.z,
      point2.x - point3.x,
      point2.y - point3.y,
      point2.z - point3.z,
    )
    .and_then(|plane_normal| {
      Self::from_vector(
        inside_point,
        &plane_normal,
        -plane_normal.dot_product(point2),
      )
    })
    .ok();

    if rval.is_none() {
      rval = Vector::from_cross_product_xyz(
        point1.x - point3.x,
        point1.y - point3.y,
        point1.z - point3.z,
        point3.x - point2.x,
        point3.y - point2.y,
        point3.z - point2.z,
      )
      .and_then(|plane_normal| {
        Self::from_vector(
          inside_point,
          &plane_normal,
          -plane_normal.dot_product(point3),
        )
      })
      .ok();
    }

    if rval.is_none() {
      rval = Vector::from_cross_product_xyz(
        point3.x - point1.x,
        point3.y - point1.y,
        point3.z - point1.z,
        point1.x - point2.x,
        point1.y - point2.y,
        point1.z - point2.z,
      )
      .and_then(|plane_normal| {
        Self::from_vector(
          inside_point,
          &plane_normal,
          -plane_normal.dot_product(point1),
        )
      })
      .ok();
    }

    rval
  }
}

impl Membership for SidedPlane {
  /// Accepts either sign when the absolute value of the plane equation is
  /// below [`Vector::MINIMUM_RESOLUTION`]. Otherwise the sign must match the
  /// selected side.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    let eval_result = self.evaluate_xyz(x, y, z);
    // println!("{}", eval_result.abs());
    if eval_result.abs() < Vector::MINIMUM_RESOLUTION {
      return Ok(true);
    }
    let sig_num = signum(eval_result);
    Ok(sig_num == self.sig_num)
  }
}

impl SidedPlane {
  /// Accepts `v` on the selected side or exactly on the plane. This test
  /// applies no tolerance to points on the opposite side.
  pub fn strictly_within(&self, v: &Vector) -> bool {
    let eval_result = self.evaluate_xyz(v.x, v.y, v.z);
    let sig_num = signum(eval_result);
    sig_num == 0.0 || sig_num == self.sig_num
  }

  /// Tests `(x, y, z)` against the selected sign, accepting zero exactly
  /// and applying no tolerance.
  pub fn strictly_within_xyz(&self, x: f64, y: f64, z: f64) -> bool {
    let eval_result = self.evaluate_xyz(x, y, z);
    let sig_num = signum(eval_result);
    sig_num == 0.0 || sig_num == self.sig_num
  }
}

impl PartialEq for SidedPlane {
  fn eq(&self, other: &Self) -> bool {
    if std::ptr::eq(self, other) {
      return true;
    }
    if self.plane != other.plane {
      return false;
    }
    CoreHelper::compare_f64(other.sig_num, self.sig_num).is_eq()
  }
}

impl SidedPlane {
  /// Combines the boundary plane's hash with the bits of the accepted sign.
  pub fn hash_code(&self) -> i32 {
    let result = self.plane.hash_code();
    let temp = BitUtil::double_to_long_bits(self.sig_num) as u64;
    result
      .wrapping_mul(31)
      .wrapping_add((temp ^ (temp >> 32)) as i32)
  }
}

impl Hash for SidedPlane {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.plane.hash(state);
    (BitUtil::double_to_long_bits(self.sig_num) as u64).hash(state);
  }
}

impl Display for SidedPlane {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "[A={}, B={}, C={}, D={}, side={}]",
      format_java_float(self.x),
      format_java_float(self.y),
      format_java_float(self.z),
      format_java_float(self.d),
      format_java_float(self.sig_num),
    )
  }
}

// A zero evaluation means the point is on the plane. Preserve both signed
// zeros and NaN, which carry no usable direction.
fn signum(value: f64) -> f64 {
  if value == 0.0 || value.is_nan() {
    value
  } else {
    value.signum()
  }
}
