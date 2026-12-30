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
use crate::core::geo::component_tree::{ComponentTree, create as create_component_tree};
use crate::core::geo::component2d::{Component2D, Component2DEnum2, WithinRelation};
use crate::core::geo::geometry::Geometry;
use crate::core::geo::xy_circle::XYCircle;
use crate::core::geo::xy_line::XYLine;
use crate::core::geo::xy_point::XYPoint;
use crate::core::geo::xy_polygon::XYPolygon;
use crate::core::geo::xy_rectangle::XYRectangle;
use crate::core::index::point_values::Relation;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::impl_from_for_enum;

/// A geometry in a Cartesian coordinate system.
pub trait XYGeometry: Geometry {}

pub type XYGeometryType<T> = Component2DEnum2<T, ComponentTree<T>>;
/// Converts a single Cartesian geometry directly to its 2D component.
/// For multiple geometries, builds a component tree. An empty slice
/// returns an error.
pub fn create<T>(xy_geometries: &[T]) -> Result<XYGeometryType<T::Component2D>>
where
  T: XYGeometry,
{
  if xy_geometries.is_empty() {
    return Err(LuceneError::illegal_argument(
      "geometries must not be empty",
    ));
  }
  if let [geometry] = xy_geometries {
    return Ok(XYGeometryType::A(geometry.to_component2d()?));
  }
  let mut components = Vec::with_capacity(xy_geometries.len());
  for geometry in xy_geometries {
    components.push(geometry.to_component2d()?);
  }
  Ok(XYGeometryType::B(create_component_tree(components)?))
}

#[macro_export]
macro_rules! either_xy_geometry_named {
    (
        $vis:vis $name:ident,
        $component_name:ident {
            $( $Variant:ident : $T:ident ),+ $(,)?
        }
    ) => {
        $crate::either_component2d_named!(
            $vis $component_name {
                $( $Variant : $T ),+
            }
        );

        #[derive(PartialEq, Eq, Hash)]
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> std::fmt::Display for $name<$( $T ),+>
        where
            $( $T: std::fmt::Display ),+
        {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self {
                    $( Self::$Variant(inner) => std::fmt::Display::fmt(inner, f), )+
                }
            }
        }

        impl<$( $T ),+> Geometry for $name<$( $T ),+>
        where
            $( $T: Geometry ),+
        {
            type Component2D = $component_name<$( <$T as Geometry>::Component2D ),+>;

            fn to_component2d(&self) -> Result<Self::Component2D> {
                match self {
                    $( Self::$Variant(inner) => Ok(Self::Component2D::$Variant(inner.to_component2d()?)), )+
                }
            }
        }

        impl<$( $T ),+> XYGeometry for $name<$( $T ),+>
        where
            $( $T: XYGeometry ),+
        {}
    };
}

either_xy_geometry_named!(
  pub XYGeometryEnum5,
  XYGeometryComponent2DEnum5 {
    Circle: A,
    Line: B,
    Point: C,
    Polygon: D,
    Rectangle: E,
  }
);
pub type XYGeometryEnum = XYGeometryEnum5<XYCircle, XYLine, XYPoint, XYPolygon, XYRectangle>;
impl_from_for_enum!(
XYGeometryEnum,
XYCircle => Circle,
XYLine => Line,
XYPoint => Point,
XYPolygon => Polygon,
XYRectangle => Rectangle,
);
impl Clone for XYGeometryEnum {
  fn clone(&self) -> Self {
    match self {
      XYGeometryEnum::Circle(circle) => Self::Circle(*circle),
      XYGeometryEnum::Line(line) => Self::Line(line.clone()),
      XYGeometryEnum::Point(point) => Self::Point(*point),
      XYGeometryEnum::Polygon(polygon) => Self::Polygon(polygon.clone()),
      XYGeometryEnum::Rectangle(rectangle) => Self::Rectangle(rectangle.clone()),
    }
  }
}
