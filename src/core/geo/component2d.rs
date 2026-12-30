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
use crate::core::index::point_values::Relation;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;

/// A two-dimensional shape that can be tested against points, boxes, line segments, and triangles.
pub trait Component2D {
  /// min X value for the component
  fn get_min_x(&self) -> f64;

  /// max X value for the component
  fn get_max_x(&self) -> f64;

  /// min Y value for the component
  fn get_min_y(&self) -> f64;

  /// max Y value for the component
  fn get_max_y(&self) -> f64;

  /// Returns `true` if the component contains the point.
  fn contains(&self, x: f64, y: f64) -> bool;

  /// Classifies the supplied box as inside, outside or crossing this component.
  /// A crossing result can also mean that a more precise test is required.
  fn relate(&self, min_x: f64, max_x: f64, min_y: f64, max_y: f64) -> Result<Relation>;

  /// Returns `true` if this component intersects the line segment.
  #[allow(clippy::too_many_arguments)]
  fn intersects_line(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
  ) -> bool;

  /// Returns `true` if this component intersects the triangle.
  #[allow(clippy::too_many_arguments)]
  fn intersects_triangle(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
    c_x: f64,
    c_y: f64,
  ) -> bool;

  /// Returns `true` if this component contains the line segment.
  #[allow(clippy::too_many_arguments)]
  fn contains_line(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
  ) -> bool;

  /// Returns `true` if this component contains the triangle.
  #[allow(clippy::too_many_arguments)]
  fn contains_triangle(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
    c_x: f64,
    c_y: f64,
  ) -> bool;

  /// Returns the component's [`WithinRelation`] to a point.
  fn within_point(&self, x: f64, y: f64) -> Result<WithinRelation>;

  /// Returns the component's [`WithinRelation`] to a line segment.
  #[allow(clippy::too_many_arguments)]
  fn within_line(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    ab: bool,
    b_x: f64,
    b_y: f64,
  ) -> Result<WithinRelation>;

  /// Returns the component's [`WithinRelation`] to a triangle.
  #[allow(clippy::too_many_arguments)]
  fn within_triangle(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    ab: bool,
    b_x: f64,
    b_y: f64,
    bc: bool,
    c_x: f64,
    c_y: f64,
    ca: bool,
  ) -> Result<WithinRelation>;

  /// Returns `true` if this component intersects the line segment.
  fn intersects_line_values(&self, a_x: f64, a_y: f64, b_x: f64, b_y: f64) -> bool {
    let min_y = CoreHelper::min_f64(a_y, b_y);
    let min_x = CoreHelper::min_f64(a_x, b_x);
    let max_y = CoreHelper::max_f64(a_y, b_y);
    let max_x = CoreHelper::max_f64(a_x, b_x);
    self.intersects_line(min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y)
  }

  /// Returns `true` if this component intersects the triangle.
  fn intersects_triangle_values(
    &self,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
    c_x: f64,
    c_y: f64,
  ) -> bool {
    let min_y = CoreHelper::min_f64(CoreHelper::min_f64(a_y, b_y), c_y);
    let min_x = CoreHelper::min_f64(CoreHelper::min_f64(a_x, b_x), c_x);
    let max_y = CoreHelper::max_f64(CoreHelper::max_f64(a_y, b_y), c_y);
    let max_x = CoreHelper::max_f64(CoreHelper::max_f64(a_x, b_x), c_x);
    self.intersects_triangle(min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y, c_x, c_y)
  }

  /// Returns `true` if this component contains the line segment.
  fn contains_line_values(&self, a_x: f64, a_y: f64, b_x: f64, b_y: f64) -> bool {
    let min_y = CoreHelper::min_f64(a_y, b_y);
    let min_x = CoreHelper::min_f64(a_x, b_x);
    let max_y = CoreHelper::max_f64(a_y, b_y);
    let max_x = CoreHelper::max_f64(a_x, b_x);
    self.contains_line(min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y)
  }

  /// Returns `true` if this component contains the triangle.
  fn contains_triangle_values(
    &self,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
    c_x: f64,
    c_y: f64,
  ) -> bool {
    let min_y = CoreHelper::min_f64(CoreHelper::min_f64(a_y, b_y), c_y);
    let min_x = CoreHelper::min_f64(CoreHelper::min_f64(a_x, b_x), c_x);
    let max_y = CoreHelper::max_f64(CoreHelper::max_f64(a_y, b_y), c_y);
    let max_x = CoreHelper::max_f64(CoreHelper::max_f64(a_x, b_x), c_x);
    self.contains_triangle(min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y, c_x, c_y)
  }

  /// Returns the component's [`WithinRelation`] to a line segment.
  fn within_line_values(
    &self,
    a_x: f64,
    a_y: f64,
    ab: bool,
    b_x: f64,
    b_y: f64,
  ) -> Result<WithinRelation> {
    let min_y = CoreHelper::min_f64(a_y, b_y);
    let min_x = CoreHelper::min_f64(a_x, b_x);
    let max_y = CoreHelper::max_f64(a_y, b_y);
    let max_x = CoreHelper::max_f64(a_x, b_x);
    self.within_line(min_x, max_x, min_y, max_y, a_x, a_y, ab, b_x, b_y)
  }

  /// Returns the component's [`WithinRelation`] to a triangle.
  #[allow(clippy::too_many_arguments)]
  fn within_triangle_values(
    &self,
    a_x: f64,
    a_y: f64,
    ab: bool,
    b_x: f64,
    b_y: f64,
    bc: bool,
    c_x: f64,
    c_y: f64,
    ca: bool,
  ) -> Result<WithinRelation> {
    let min_y = CoreHelper::min_f64(CoreHelper::min_f64(a_y, b_y), c_y);
    let min_x = CoreHelper::min_f64(CoreHelper::min_f64(a_x, b_x), c_x);
    let max_y = CoreHelper::max_f64(CoreHelper::max_f64(a_y, b_y), c_y);
    let max_x = CoreHelper::max_f64(CoreHelper::max_f64(a_x, b_x), c_x);
    self.within_triangle(
      min_x, max_x, min_y, max_y, a_x, a_y, ab, b_x, b_y, bc, c_x, c_y, ca,
    )
  }
}

/// Evidence from an indexed point, segment or triangle about whether the
/// indexed shape contains the query component. A candidate can still be
/// ruled out by another part of the same shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WithinRelation {
  /// Supports containment, for example when the query lies inside a
  /// triangle or meets only internal tessellation edges.
  Candidate,
  /// Rules out containment, for example when a query area intersects an
  /// original boundary edge or contains a triangle vertex.
  NotWithin,
  /// This indexed component contributes no evidence of containment.
  Disjoint,
}

/// Computes whether the bounding boxes are disjoint.
#[allow(clippy::too_many_arguments)]
pub fn disjoint(
  min_x1: f64,
  max_x1: f64,
  min_y1: f64,
  max_y1: f64,
  min_x2: f64,
  max_x2: f64,
  min_y2: f64,
  max_y2: f64,
) -> bool {
  max_y1 < min_y2 || min_y1 > max_y2 || max_x1 < min_x2 || min_x1 > max_x2
}

/// Computes whether the first bounding box is within the second bounding box.
#[allow(clippy::too_many_arguments)]
pub fn within(
  min_x1: f64,
  max_x1: f64,
  min_y1: f64,
  max_y1: f64,
  min_x2: f64,
  max_x2: f64,
  min_y2: f64,
  max_y2: f64,
) -> bool {
  min_y2 <= min_y1 && max_y2 >= max_y1 && min_x2 <= min_x1 && max_x2 >= max_x1
}

/// Returns `true` if the point (`x`, `y`) lies within the given bounds.
pub fn contains_point(x: f64, y: f64, min_x: f64, max_x: f64, min_y: f64, max_y: f64) -> bool {
  x >= min_x && x <= max_x && y >= min_y && y <= max_y
}

/// Checks the inclusive bounds first, then compares the orientation of the
/// point against each directed edge. Points on the boundary are included.
#[allow(clippy::too_many_arguments)]
pub fn point_in_triangle(
  min_x: f64,
  max_x: f64,
  min_y: f64,
  max_y: f64,
  x: f64,
  y: f64,
  a_x: f64,
  a_y: f64,
  b_x: f64,
  b_y: f64,
  c_x: f64,
  c_y: f64,
) -> bool {
  // Check the bounds first. For a degenerate triangle, even a point beyond the ends of a
  // collinear edge can pass the orientation tests.
  if x >= min_x && x <= max_x && y >= min_y && y <= max_y {
    let a = GeoUtils::orient(x, y, a_x, a_y, b_x, b_y);
    let b = GeoUtils::orient(x, y, b_x, b_y, c_x, c_y);
    if a == 0 || b == 0 || (a < 0) == (b < 0) {
      let c = GeoUtils::orient(x, y, c_x, c_y, a_x, a_y);
      c == 0 || (c < 0) == ((b < 0) || (a < 0))
    } else {
      false
    }
  } else {
    false
  }
}
#[macro_export]
macro_rules! either_component2d_named {
    ($vis:vis $name:ident { $( $Variant:ident : $T:ident ),+ $(,)? }) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> Component2D for $name<$( $T ),+>
        where
            $( $T: Component2D ),+
        {
            fn get_min_x(&self) -> f64 {
                match self {
                    $( Self::$Variant(inner) => inner.get_min_x(), )+
                }
            }

            fn get_max_x(&self) -> f64 {
                match self {
                    $( Self::$Variant(inner) => inner.get_max_x(), )+
                }
            }

            fn get_min_y(&self) -> f64 {
                match self {
                    $( Self::$Variant(inner) => inner.get_min_y(), )+
                }
            }

            fn get_max_y(&self) -> f64 {
                match self {
                    $( Self::$Variant(inner) => inner.get_max_y(), )+
                }
            }

            fn contains(&self, x: f64, y: f64) -> bool {
                match self {
                    $( Self::$Variant(inner) => inner.contains(x, y), )+
                }
            }

            fn relate(&self, min_x: f64, max_x: f64, min_y: f64, max_y: f64) -> Result<Relation >{
                match self {
                    $( Self::$Variant(inner) => inner.relate(min_x, max_x, min_y, max_y), )+
                }
            }

            fn intersects_line(
                &self,
                min_x: f64,
                max_x: f64,
                min_y: f64,
                max_y: f64,
                a_x: f64,
                a_y: f64,
                b_x: f64,
                b_y: f64,
            ) -> bool {
                match self {
                    $( Self::$Variant(inner) => {
                        inner.intersects_line(min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y)
                    }, )+
                }
            }

            fn intersects_triangle(
                &self,
                min_x: f64,
                max_x: f64,
                min_y: f64,
                max_y: f64,
                a_x: f64,
                a_y: f64,
                b_x: f64,
                b_y: f64,
                c_x: f64,
                c_y: f64,
            ) -> bool {
                match self {
                    $( Self::$Variant(inner) => {
                        inner.intersects_triangle(
                            min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y, c_x, c_y,
                        )
                    }, )+
                }
            }

            fn contains_line(
                &self,
                min_x: f64,
                max_x: f64,
                min_y: f64,
                max_y: f64,
                a_x: f64,
                a_y: f64,
                b_x: f64,
                b_y: f64,
            ) -> bool {
                match self {
                    $( Self::$Variant(inner) => {
                        inner.contains_line(min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y)
                    }, )+
                }
            }

            fn contains_triangle(
                &self,
                min_x: f64,
                max_x: f64,
                min_y: f64,
                max_y: f64,
                a_x: f64,
                a_y: f64,
                b_x: f64,
                b_y: f64,
                c_x: f64,
                c_y: f64,
            ) -> bool {
                match self {
                    $( Self::$Variant(inner) => {
                        inner.contains_triangle(
                            min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y, c_x, c_y,
                        )
                    }, )+
                }
            }

            fn within_point(&self, x: f64, y: f64) -> Result<WithinRelation> {
                match self {
                    $( Self::$Variant(inner) => inner.within_point(x, y), )+
                }
            }

            fn within_line(
                &self,
                min_x: f64,
                max_x: f64,
                min_y: f64,
                max_y: f64,
                a_x: f64,
                a_y: f64,
                ab: bool,
                b_x: f64,
                b_y: f64,
            ) -> Result<WithinRelation> {
                match self {
                    $( Self::$Variant(inner) => {
                        inner.within_line(min_x, max_x, min_y, max_y, a_x, a_y, ab, b_x, b_y)
                    }, )+
                }
            }

            fn within_triangle(
                &self,
                min_x: f64,
                max_x: f64,
                min_y: f64,
                max_y: f64,
                a_x: f64,
                a_y: f64,
                ab: bool,
                b_x: f64,
                b_y: f64,
                bc: bool,
                c_x: f64,
                c_y: f64,
                ca: bool,
            ) -> Result<WithinRelation> {
                match self {
                    $( Self::$Variant(inner) => {
                        inner.within_triangle(
                            min_x, max_x, min_y, max_y, a_x, a_y, ab, b_x, b_y, bc, c_x, c_y, ca,
                        )
                    }, )+
                }
            }
        }
    };
}
either_component2d_named!(pub Component2DEnum2{ A: A, B: B});

impl<T> Component2D for Arc<T>
where
  T: Component2D,
{
  fn get_min_x(&self) -> f64 {
    (**self).get_min_x()
  }

  fn get_max_x(&self) -> f64 {
    (**self).get_max_x()
  }

  fn get_min_y(&self) -> f64 {
    (**self).get_min_y()
  }

  fn get_max_y(&self) -> f64 {
    (**self).get_max_y()
  }

  fn contains(&self, x: f64, y: f64) -> bool {
    (**self).contains(x, y)
  }

  fn relate(&self, min_x: f64, max_x: f64, min_y: f64, max_y: f64) -> Result<Relation> {
    (**self).relate(min_x, max_x, min_y, max_y)
  }

  fn intersects_line(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
  ) -> bool {
    (**self).intersects_line(min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y)
  }

  fn intersects_triangle(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
    c_x: f64,
    c_y: f64,
  ) -> bool {
    (**self).intersects_triangle(min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y, c_x, c_y)
  }

  fn contains_line(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
  ) -> bool {
    (**self).contains_line(min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y)
  }

  fn contains_triangle(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
    c_x: f64,
    c_y: f64,
  ) -> bool {
    (**self).contains_triangle(min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y, c_x, c_y)
  }

  fn within_point(&self, x: f64, y: f64) -> Result<WithinRelation> {
    (**self).within_point(x, y)
  }

  fn within_line(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    ab: bool,
    b_x: f64,
    b_y: f64,
  ) -> Result<WithinRelation> {
    (**self).within_line(min_x, max_x, min_y, max_y, a_x, a_y, ab, b_x, b_y)
  }

  fn within_triangle(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    ab: bool,
    b_x: f64,
    b_y: f64,
    bc: bool,
    c_x: f64,
    c_y: f64,
    ca: bool,
  ) -> Result<WithinRelation> {
    (**self).within_triangle(
      min_x, max_x, min_y, max_y, a_x, a_y, ab, b_x, b_y, bc, c_x, c_y, ca,
    )
  }

  fn intersects_line_values(&self, a_x: f64, a_y: f64, b_x: f64, b_y: f64) -> bool {
    (**self).intersects_line_values(a_x, a_y, b_x, b_y)
  }

  fn intersects_triangle_values(
    &self,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
    c_x: f64,
    c_y: f64,
  ) -> bool {
    (**self).intersects_triangle_values(a_x, a_y, b_x, b_y, c_x, c_y)
  }

  fn contains_line_values(&self, a_x: f64, a_y: f64, b_x: f64, b_y: f64) -> bool {
    (**self).contains_line_values(a_x, a_y, b_x, b_y)
  }

  fn contains_triangle_values(
    &self,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
    c_x: f64,
    c_y: f64,
  ) -> bool {
    (**self).contains_triangle_values(a_x, a_y, b_x, b_y, c_x, c_y)
  }

  fn within_line_values(
    &self,
    a_x: f64,
    a_y: f64,
    ab: bool,
    b_x: f64,
    b_y: f64,
  ) -> Result<WithinRelation> {
    (**self).within_line_values(a_x, a_y, ab, b_x, b_y)
  }

  fn within_triangle_values(
    &self,
    a_x: f64,
    a_y: f64,
    ab: bool,
    b_x: f64,
    b_y: f64,
    bc: bool,
    c_x: f64,
    c_y: f64,
    ca: bool,
  ) -> Result<WithinRelation> {
    (**self).within_triangle_values(a_x, a_y, ab, b_x, b_y, bc, c_x, c_y, ca)
  }
}
impl<T> Component2D for &T
where
  T: Component2D,
{
  fn get_min_x(&self) -> f64 {
    (*self).get_min_x()
  }

  fn get_max_x(&self) -> f64 {
    (*self).get_max_x()
  }

  fn get_min_y(&self) -> f64 {
    (*self).get_min_y()
  }

  fn get_max_y(&self) -> f64 {
    (*self).get_max_y()
  }

  fn contains(&self, x: f64, y: f64) -> bool {
    (*self).contains(x, y)
  }

  fn relate(&self, min_x: f64, max_x: f64, min_y: f64, max_y: f64) -> Result<Relation> {
    (*self).relate(min_x, max_x, min_y, max_y)
  }

  fn intersects_line(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
  ) -> bool {
    (*self).intersects_line(min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y)
  }

  fn intersects_triangle(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
    c_x: f64,
    c_y: f64,
  ) -> bool {
    (*self).intersects_triangle(min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y, c_x, c_y)
  }

  fn contains_line(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
  ) -> bool {
    (*self).contains_line(min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y)
  }

  fn contains_triangle(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
    c_x: f64,
    c_y: f64,
  ) -> bool {
    (*self).contains_triangle(min_x, max_x, min_y, max_y, a_x, a_y, b_x, b_y, c_x, c_y)
  }

  fn within_point(&self, x: f64, y: f64) -> Result<WithinRelation> {
    (*self).within_point(x, y)
  }

  fn within_line(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    ab: bool,
    b_x: f64,
    b_y: f64,
  ) -> Result<WithinRelation> {
    (*self).within_line(min_x, max_x, min_y, max_y, a_x, a_y, ab, b_x, b_y)
  }

  fn within_triangle(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    a_x: f64,
    a_y: f64,
    ab: bool,
    b_x: f64,
    b_y: f64,
    bc: bool,
    c_x: f64,
    c_y: f64,
    ca: bool,
  ) -> Result<WithinRelation> {
    (*self).within_triangle(
      min_x, max_x, min_y, max_y, a_x, a_y, ab, b_x, b_y, bc, c_x, c_y, ca,
    )
  }

  fn intersects_line_values(&self, a_x: f64, a_y: f64, b_x: f64, b_y: f64) -> bool {
    (*self).intersects_line_values(a_x, a_y, b_x, b_y)
  }

  fn intersects_triangle_values(
    &self,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
    c_x: f64,
    c_y: f64,
  ) -> bool {
    (*self).intersects_triangle_values(a_x, a_y, b_x, b_y, c_x, c_y)
  }

  fn contains_line_values(&self, a_x: f64, a_y: f64, b_x: f64, b_y: f64) -> bool {
    (*self).contains_line_values(a_x, a_y, b_x, b_y)
  }

  fn contains_triangle_values(
    &self,
    a_x: f64,
    a_y: f64,
    b_x: f64,
    b_y: f64,
    c_x: f64,
    c_y: f64,
  ) -> bool {
    (*self).contains_triangle_values(a_x, a_y, b_x, b_y, c_x, c_y)
  }

  fn within_line_values(
    &self,
    a_x: f64,
    a_y: f64,
    ab: bool,
    b_x: f64,
    b_y: f64,
  ) -> Result<WithinRelation> {
    (*self).within_line_values(a_x, a_y, ab, b_x, b_y)
  }

  fn within_triangle_values(
    &self,
    a_x: f64,
    a_y: f64,
    ab: bool,
    b_x: f64,
    b_y: f64,
    bc: bool,
    c_x: f64,
    c_y: f64,
    ca: bool,
  ) -> Result<WithinRelation> {
    (*self).within_triangle_values(a_x, a_y, ab, b_x, b_y, bc, c_x, c_y, ca)
  }
}
