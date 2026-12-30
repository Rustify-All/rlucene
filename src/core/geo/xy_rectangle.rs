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
use crate::core::geo::geometry::Geometry;
use crate::core::geo::rectangle2d::{Rectangle2D, create_from_xy_rectangle};
use crate::core::geo::xy_encoding_utils::XYEncodingUtils;
use crate::core::geo::xy_geometry::XYGeometry;
use crate::core::util::CoreHelper;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::format_java_float;
use std::fmt;
use std::fmt::{Display, Formatter};

/// An axis-aligned Cartesian rectangle with finite `f32` bounds.
#[derive(Debug, Clone)]
pub struct XYRectangle {
  /// minimum x value
  pub min_x: f32,

  /// maximum x value
  pub max_x: f32,

  /// minimum y value
  pub min_y: f32,

  /// maximum y value
  pub max_y: f32,
}

impl XYRectangle {
  /// Checks that each minimum is at most its maximum and all four bounds
  /// are finite. Either dimension may have zero extent.
  pub fn new(min_x: f32, max_x: f32, min_y: f32, max_y: f32) -> Result<Self> {
    if min_x > max_x {
      return Err(LuceneError::illegal_argument(format!(
        "minX must be lower than maxX, got {} > {}",
        format_java_float(min_x),
        format_java_float(max_x)
      )));
    }
    if min_y > max_y {
      return Err(LuceneError::illegal_argument(format!(
        "minY must be lower than maxY, got {} > {}",
        format_java_float(min_y),
        format_java_float(max_y)
      )));
    }

    Ok(Self {
      min_x: XYEncodingUtils::check_val(min_x)?,
      max_x: XYEncodingUtils::check_val(max_x)?,
      min_y: XYEncodingUtils::check_val(min_y)?,
      max_y: XYEncodingUtils::check_val(max_y)?,
    })
  }

  /// Builds a bounding box around `(x, y)` in Cartesian units. Accepts a
  /// finite nonnegative radius, including zero, and finite coordinates.
  pub fn from_point_distance(x: f32, y: f32, radius: f32) -> Result<Self> {
    XYEncodingUtils::check_val(x)?;
    XYEncodingUtils::check_val(y)?;

    if radius < 0.0 {
      return Err(LuceneError::illegal_argument(format!(
        "radius must be bigger than 0, got {}",
        format_java_float(radius)
      )));
    }
    if !radius.is_finite() {
      return Err(LuceneError::illegal_argument(format!(
        "radius must be finite, got {}",
        format_java_float(radius)
      )));
    }

    // LUCENE-9243. Expand by the next representable radius to avoid
    // rounding inward, then clamp the bounds to finite f32 coordinates.
    let distance_box = radius.next_up();
    let min_x = CoreHelper::max_f32(-f32::MAX, x - distance_box);
    let max_x = CoreHelper::min_f32(f32::MAX, x + distance_box);
    let min_y = CoreHelper::max_f32(-f32::MAX, y - distance_box);
    let max_y = CoreHelper::min_f32(f32::MAX, y + distance_box);

    Self::new(min_x, max_x, min_y, max_y)
  }
}
impl Eq for XYRectangle {}
impl PartialEq for XYRectangle {
  fn eq(&self, other: &Self) -> bool {
    CoreHelper::compare_f32(self.min_x, other.min_x).is_eq()
      && CoreHelper::compare_f32(self.min_y, other.min_y).is_eq()
      && CoreHelper::compare_f32(self.max_x, other.max_x).is_eq()
      && CoreHelper::compare_f32(self.max_y, other.max_y).is_eq()
  }
}
impl std::hash::Hash for XYRectangle {
  fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
    (BitUtil::float_to_int_bits(self.min_x) as u32).hash(state);
    (BitUtil::float_to_int_bits(self.min_y) as u32).hash(state);
    (BitUtil::float_to_int_bits(self.max_x) as u32).hash(state);
    (BitUtil::float_to_int_bits(self.max_y) as u32).hash(state);
  }
}

impl Geometry for XYRectangle {
  type Component2D = Rectangle2D;

  fn to_component2d(&self) -> Result<Self::Component2D> {
    Ok(create_from_xy_rectangle(self))
  }
}

impl XYGeometry for XYRectangle {}
impl Display for XYRectangle {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "XYRectangle(x={} TO {} y={} TO {})",
      format_java_float(self.min_x),
      format_java_float(self.max_x),
      format_java_float(self.min_y),
      format_java_float(self.max_y)
    )
  }
}
