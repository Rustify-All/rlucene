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
//! The spatial3d type registry and the member types accepted by composites.
//!
//! A stream identifies each value by type. A composite can contain different
//! types, but every member must satisfy the composite's shape trait.

use super::bounded::Bounded;
use super::bounds::Bounds;
use super::distance_style::DistanceStyle;
use super::geo_area::GeoArea;
use super::geo_area_shape::GeoAreaShape;
use super::geo_base_composite_shape::CompositeMember;
use super::geo_bbox::GeoBBox;
use super::geo_bounds::GeoBounds;
use super::geo_circle::GeoCircle;
use super::geo_composite_area_shape::GeoCompositeAreaShape;
use super::geo_composite_membership_shape::GeoCompositeMembershipShape;
use super::geo_composite_polygon::GeoCompositePolygon;
use super::geo_distance::GeoDistance;
use super::geo_distance_shape::GeoDistanceShape;
use super::geo_membership_shape::GeoMembershipShape;
use super::geo_outside_distance::GeoOutsideDistance;
use super::geo_path::GeoPath;
use super::geo_point::GeoPoint;
use super::geo_polygon::GeoPolygon;
use super::geo_shape::GeoShape;
use super::geo_sizeable::GeoSizeable;
use super::membership::Membership;
use super::plane::Plane;
use super::planet_model::PlanetModel;
use super::planet_object::PlanetObject;
use super::serializable_object::SerializableObject;
use super::vector::Vector;
use super::xyz_solid::XYZSolid;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::borrow::Cow;
use std::fmt;
use std::io::Write;
use std::sync::Arc;

/// The type tag that precedes a value in a heterogeneous stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectClass {
  /// One byte from the standard type registry.
  Standard(StandardObjects),
  /// Fully qualified type name for a value outside the registry.
  Named(&'static str),
}

/// Values that can supply their type tag as well as their serialized fields.
pub trait TaggedObject: SerializableObject {
  /// Identifies the concrete type, including when stored in a composite.
  fn object_class(&self) -> ObjectClass;
}

// The wire codes are fixed independently of the available decoders.
// Use the same table for both lookup directions and retain the exact names used in the binary format.
macro_rules! standard_objects {
  ($( $code:literal => $name:ident ),* $(,)?) => {
    /// Registered types with their one-byte spatial3d stream codes.
    ///
    /// This is an internal implementation detail of Geo3D.
    #[allow(non_camel_case_types)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[repr(u8)]
    pub enum StandardObjects {
      $($name = $code,)*
    }

    impl StandardObjects {
      /// Looks up the type corresponding to a standard code.
      pub fn from_code(code: u8) -> Option<Self> {
        match code {
          $($code => Some(Self::$name),)*
          _ => None,
        }
      }

      /// Resolves a fully qualified type name from a nonstandard header.
      pub fn from_name(name: &str) -> Option<Self> {
        match name {
          $(concat!("org.apache.lucene.spatial3d.geom.", stringify!($name)) => Some(Self::$name),)*
          _ => None,
        }
      }

      /// Returns the fully qualified type name.
      pub fn class_name(self) -> &'static str {
        match self {
          $(Self::$name => concat!("org.apache.lucene.spatial3d.geom.", stringify!($name)),)*
        }
      }
    }
  };
}

standard_objects! {
  0 => GeoPoint,
  1 => GeoRectangle,
  2 => GeoStandardCircle,
  3 => GeoStandardPath,
  4 => GeoConvexPolygon,
  5 => GeoConcavePolygon,
  6 => GeoComplexPolygon,
  7 => GeoCompositePolygon,
  8 => GeoCompositeMembershipShape,
  9 => GeoCompositeAreaShape,
  10 => GeoDegeneratePoint,
  11 => GeoDegenerateHorizontalLine,
  12 => GeoDegenerateLatitudeZone,
  13 => GeoDegenerateLongitudeSlice,
  14 => GeoDegenerateVerticalLine,
  15 => GeoLatitudeZone,
  16 => GeoLongitudeSlice,
  17 => GeoNorthLatitudeZone,
  18 => GeoNorthRectangle,
  19 => GeoSouthLatitudeZone,
  20 => GeoSouthRectangle,
  21 => GeoWideDegenerateHorizontalLine,
  22 => GeoWideLongitudeSlice,
  23 => GeoWideNorthRectangle,
  24 => GeoWideRectangle,
  25 => GeoWideSouthRectangle,
  26 => GeoWorld,
  27 => dXdYdZSolid,
  28 => dXdYZSolid,
  29 => dXYdZSolid,
  30 => dXYZSolid,
  31 => XdYdZSolid,
  32 => XdYZSolid,
  33 => XYdZSolid,
  34 => StandardXYZSolid,
  35 => PlanetModel,
  36 => GeoDegeneratePath,
  37 => GeoExactCircle,
  38 => GeoS2Shape,
}

// Keep each decoded variant paired with its registered type.
macro_rules! spatial_objects {
  ($($class:ident($value:ty)),+ $(,)?) => {
    /// A decoded value before conversion to the caller's requested type.
    /// A point can be read with a planet model even though it carries no model itself.
    #[allow(non_camel_case_types)] // The d prefix identifies a degenerate axis in the type name.
    #[derive(Clone, Debug, PartialEq)]
    pub enum SpatialObject {
      $($class($value),)+
    }

    $(impl TaggedObject for $class {
      fn object_class(&self) -> ObjectClass {
        ObjectClass::Standard(StandardObjects::$class)
      }
    })+

    impl SpatialObject {
      /// Returns the concrete type recorded in the stream.
      pub fn standard_class(&self) -> StandardObjects {
        match self {
          $(Self::$class(_) => StandardObjects::$class,)+
        }
      }
    }

    impl TaggedObject for SpatialObject {
      fn object_class(&self) -> ObjectClass {
        ObjectClass::Standard(self.standard_class())
      }
    }

    impl SerializableObject for SpatialObject {
      fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
        match self {
          $(Self::$class(value) => value.write(output_stream),)+
        }
      }
    }
  };
}

// Keep a single level of concrete variants for each trait. Both shapes
// and Cartesian solids can carry a planet model in a stream.
macro_rules! planet_objects {
  ($(#[$doc:meta])* $members:ident : $interface:ident { $($shape:ident),+ $(,)? }) => {
    $(#[$doc])*
    #[derive(Clone, Debug, PartialEq, Hash)]
    pub enum $members {
      $($shape($shape)),+
    }

    $(impl From<$shape> for $members {
      fn from(shape: $shape) -> Self {
        Self::$shape(shape)
      }
    })+

    impl TryFrom<SpatialObject> for $members {
      type Error = LuceneError;

      fn try_from(object: SpatialObject) -> Result<Self> {
        match object {
          $(SpatialObject::$shape(shape) => Ok(Self::$shape(shape)),)+
          _ => Err(LuceneError::illegal_argument(concat!("expected ", stringify!($interface)))),
        }
      }
    }

    impl SerializableObject for $members {
      fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
        match self {
          $(Self::$shape(shape) => shape.write(output_stream),)+
        }
      }
    }

    impl TaggedObject for $members {
      fn object_class(&self) -> ObjectClass {
        match self {
          $(Self::$shape(shape) => shape.object_class(),)+
        }
      }
    }

    impl PlanetObject for $members {
      fn get_planet_model(&self) -> &Arc<PlanetModel> {
        match self {
          $(Self::$shape(shape) => shape.get_planet_model(),)+
        }
      }
    }

    impl fmt::Display for $members {
      fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
          $(Self::$shape(shape) => fmt::Display::fmt(shape, f),)+
        }
      }
    }
  };
}

macro_rules! membership_objects {
  ($(#[$doc:meta])* $members:ident : $interface:ident { $($shape:ident),+ $(,)? }) => {
    planet_objects! { $(#[$doc])* $members: $interface { $($shape),+ } }

    // Forward the methods taking a point as well. A member may implement them
    // differently from the corresponding methods taking Cartesian coordinates.
    impl Membership for $members {
      fn is_within_vector(&self, point: &Vector) -> Result<bool> {
        match self {
          $(Self::$shape(shape) => shape.is_within_vector(point),)+
        }
      }

      fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
        match self {
          $(Self::$shape(shape) => shape.is_within(x, y, z),)+
        }
      }
    }
  };
}

macro_rules! shape_members {
  ($(#[$doc:meta])* $members:ident : $interface:ident { $($shape:ident),+ $(,)? }) => {
    membership_objects! { $(#[$doc])* $members: $interface { $($shape),+ } }

    impl Bounded for $members {
      fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
        match self {
          $(Self::$shape(shape) => shape.get_bounds(bounds),)+
        }
      }
    }

    impl GeoBounds for $members {}

    impl GeoShape for $members {
      fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
        match self {
          $(Self::$shape(shape) => shape.get_edge_points(),)+
        }
      }

      fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
        &self, plane: &Plane, notable_points: &[P], bounds: &[&M],
      ) -> Result<bool> {
        match self {
          $(Self::$shape(shape) => shape.intersects(plane, notable_points, bounds),)+
        }
      }
    }

    impl GeoOutsideDistance for $members {
      fn compute_outside_distance<D: DistanceStyle>(
        &self, distance_style: &D, point: &GeoPoint,
      ) -> Result<f64> {
        match self {
          $(Self::$shape(shape) => shape.compute_outside_distance(distance_style, point),)+
        }
      }

      fn compute_outside_distance_xyz<D: DistanceStyle>(
        &self, distance_style: &D, x: f64, y: f64, z: f64,
      ) -> Result<f64> {
        match self {
          $(Self::$shape(shape) => shape.compute_outside_distance_xyz(distance_style, x, y, z),)+
        }
      }
    }

    impl GeoMembershipShape for $members {}

    impl CompositeMember for $members {
      fn hash_code(&self) -> i32 {
        match self {
          $(Self::$shape(shape) => shape.hash_code(),)+
        }
      }
    }
  };
}

macro_rules! area_members {
  ($(#[$doc:meta])* $members:ident : $interface:ident { $($shape:ident),+ $(,)? }) => {
    shape_members! { $(#[$doc])* $members: $interface { $($shape),+ } }

    impl GeoAreaShape for $members {
      fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
        match self {
          $(Self::$shape(shape) => shape.intersects_shape(geo_shape),)+
        }
      }
    }

    impl_geo_area!($members, $($shape),+);
  };
}

macro_rules! impl_geo_area {
  ($members:ident, $($shape:ident),+) => {
    impl GeoArea for $members {
      fn get_relationship<S: GeoShape>(&self, geo_shape: &S) -> Result<i32> {
        match self {
          $(Self::$shape(shape) => shape.get_relationship(geo_shape),)+
        }
      }
    }
  };
}

// The same concrete typees are used by the factories, composite members
// and decoders. A degenerate point belongs to both the box and
// circle traits, but uses a single decoder.
macro_rules! shape_classes {
  ($consumer:ident) => {
    $consumer! {
      boxes {
        geo_rectangle::GeoRectangle,
        geo_degenerate_point::GeoDegeneratePoint,
        geo_degenerate_horizontal_line::GeoDegenerateHorizontalLine,
        geo_degenerate_latitude_zone::GeoDegenerateLatitudeZone,
        geo_degenerate_longitude_slice::GeoDegenerateLongitudeSlice,
        geo_degenerate_vertical_line::GeoDegenerateVerticalLine,
        geo_latitude_zone::GeoLatitudeZone,
        geo_longitude_slice::GeoLongitudeSlice,
        geo_north_latitude_zone::GeoNorthLatitudeZone,
        geo_north_rectangle::GeoNorthRectangle,
        geo_south_latitude_zone::GeoSouthLatitudeZone,
        geo_south_rectangle::GeoSouthRectangle,
        geo_wide_degenerate_horizontal_line::GeoWideDegenerateHorizontalLine,
        geo_wide_longitude_slice::GeoWideLongitudeSlice,
        geo_wide_north_rectangle::GeoWideNorthRectangle,
        geo_wide_rectangle::GeoWideRectangle,
        geo_wide_south_rectangle::GeoWideSouthRectangle,
        geo_world::GeoWorld,
      }
      circles {
        geo_standard_circle::GeoStandardCircle,
        geo_exact_circle::GeoExactCircle,
      }
      paths {
        geo_standard_path::GeoStandardPath,
        geo_degenerate_path::GeoDegeneratePath,
      }
      polygons {
        geo_convex_polygon::GeoConvexPolygon,
        geo_concave_polygon::GeoConcavePolygon,
        geo_complex_polygon::GeoComplexPolygon,
        geo_s2_shape::GeoS2Shape,
      }
      solids {
        d_x_d_y_d_z_solid::dXdYdZSolid,
        d_x_d_yz_solid::dXdYZSolid,
        d_xy_d_z_solid::dXYdZSolid,
        d_xyz_solid::dXYZSolid,
        x_d_y_d_z_solid::XdYdZSolid,
        x_d_yz_solid::XdYZSolid,
        xy_d_z_solid::XYdZSolid,
        standard_xyz_solid::StandardXYZSolid,
      }
    }
  };
}
pub(super) use shape_classes;

// Move factory results into a composite without nesting the factory enum
// inside each member. Subsequent calls dispatch directly to the concrete shape.
macro_rules! factory_members {
  ($(#[$doc:meta])* $members:ident : $interface:ident { $($shape:ident),+ $(,)? }) => {
    area_members! { $(#[$doc])* $members: $interface { $($shape),+ } }

    impl From<$members> for GeoAreaShapeEnum {
      fn from(shape: $members) -> Self {
        match shape {
          $($members::$shape(value) => Self::$shape(value),)+
        }
      }
    }

    impl From<$members> for GeoMembershipShapeEnum {
      fn from(shape: $members) -> Self {
        match shape {
          $($members::$shape(value) => Self::$shape(value),)+
        }
      }
    }
  };
}

// A degenerate point is its own center. Borrow it through the same
// interface as the center of a box or circle.
macro_rules! sizeable_members {
  ($(#[$doc:meta])* $members:ident : $interface:ident { $($shape:ident),+ $(,)? }) => {
    factory_members! { $(#[$doc])* $members: $interface { $($shape),+ } }

    impl GeoSizeable for $members {
      type Center = GeoPoint;

      fn get_radius(&self) -> f64 {
        match self {
          $(Self::$shape(shape) => shape.get_radius(),)+
        }
      }

      fn get_center(&self) -> &Self::Center {
        match self {
          $(Self::$shape(shape) => shape.get_center().as_ref(),)+
        }
      }
    }
  };
}

// Circles and paths both measure distances inside the shape.
macro_rules! impl_geo_distance_shape {
  ($members:ident, $($shape:ident),+) => {
    impl GeoDistance for $members {
      fn compute_distance<D: DistanceStyle>(&self, style: &D, point: &GeoPoint) -> Result<f64> {
        match self {
          $(Self::$shape(shape) => shape.compute_distance(style, point),)+
        }
      }

      fn compute_distance_xyz<D: DistanceStyle>(
        &self, style: &D, x: f64, y: f64, z: f64,
      ) -> Result<f64> {
        match self {
          $(Self::$shape(shape) => shape.compute_distance_xyz(style, x, y, z),)+
        }
      }

      fn compute_delta_distance<D: DistanceStyle>(&self, style: &D, point: &GeoPoint) -> Result<f64> {
        match self {
          $(Self::$shape(shape) => shape.compute_delta_distance(style, point),)+
        }
      }

      fn compute_delta_distance_xyz<D: DistanceStyle>(
        &self, style: &D, x: f64, y: f64, z: f64,
      ) -> Result<f64> {
        match self {
          $(Self::$shape(shape) => shape.compute_delta_distance_xyz(style, x, y, z),)+
        }
      }
    }

    impl GeoDistanceShape for $members {
      fn get_distance_bounds<B: Bounds, D: DistanceStyle>(
        &self, bounds: &mut B, style: &D, distance_value: f64,
      ) -> Result<()> {
        match self {
          $(Self::$shape(shape) => shape.get_distance_bounds(bounds, style, distance_value),)+
        }
      }
    }
  };
}

macro_rules! circle_members {
  ($($circle:ident),+ $(,)?) => {
    sizeable_members! {
      /// A standard circle, a circle with a specified accuracy, or a single point.
      GeoCircleEnum: GeoCircle { $($circle,)+ }
    }

    impl_geo_distance_shape!(GeoCircleEnum, $($circle),+);
    impl GeoCircle for GeoCircleEnum {}
  };
}

// The sort and its leaves share geometry. Keeping the Arc inside the variant
// lets each leaf retain the concrete shape without copying its points or tree.
macro_rules! distance_sort_shapes {
  ($name:ident { $($shape:ident),+ $(,)? }) => {
    #[allow(clippy::enum_variant_names)] // Match the Geo3D registry's concrete class names.
    #[derive(Clone, PartialEq, Hash)]
    pub(crate) enum $name {
      $($shape(Arc<$shape>),)+
    }

    impl fmt::Display for $name {
      fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
          $(Self::$shape(shape) => fmt::Display::fmt(shape, f),)+
        }
      }
    }
  };
}

macro_rules! sort_from_factory {
  ($source:ident => $target:ident { $($variant:ident),+ $(,)? }) => {
    impl From<$source> for $target {
      fn from(shape: $source) -> Self {
        match shape {
          $($source::$variant(s) => Self::$variant(Arc::new(s)),)+
        }
      }
    }
  };
}

macro_rules! register_shapes {
  (
    boxes { $($box_mod:ident::$bbox:ident),+ $(,)? }
    circles { $($circle_mod:ident::$circle:ident),+ $(,)? }
    paths { $($path_mod:ident::$path:ident),+ $(,)? }
    polygons { $($polygon_mod:ident::$polygon:ident),+ $(,)? }
    solids { $($solid_mod:ident::$solid:ident),+ $(,)? }
  ) => {
    $(use super::$box_mod::$bbox;)+
    $(use super::$circle_mod::$circle;)+
    $(use super::$path_mod::$path;)+
    $(use super::$polygon_mod::$polygon;)+
    $(use super::$solid_mod::$solid;)+

    spatial_objects! {
      GeoPoint(GeoPoint),
      GeoCompositePolygon(GeoCompositePolygon),
      GeoCompositeMembershipShape(GeoCompositeMembershipShape),
      GeoCompositeAreaShape(GeoCompositeAreaShape),
      $($bbox($bbox),)+
      $($circle($circle),)+
      $($path($path),)+
      $($polygon($polygon),)+
      $($solid($solid),)+
      PlanetModel(Arc<PlanetModel>),
    }

    planet_objects! {
      /// A value with a planet model read from a stream, including shapes and Cartesian solids.
      #[allow(non_camel_case_types)] // Preserve the registered solid type names.
      PlanetObjectEnum: PlanetObject {
        GeoCompositePolygon, GeoCompositeMembershipShape, GeoCompositeAreaShape,
        $($bbox,)+ $($circle,)+ $($path,)+ $($polygon,)+ $($solid,)+
      }
    }

    // XYZSolid is a GeoArea. It has no shape intersection or distance methods
    // and cannot be added as a member of a composite shape.
    membership_objects! {
      /// A solid selected by the number and direction of its degenerate axes.
      #[allow(non_camel_case_types)] // Preserve the registered solid type names.
      XYZSolidEnum: XYZSolid { $($solid,)+ }
    }
    impl_geo_area!(XYZSolidEnum, $($solid),+);
    impl XYZSolid for XYZSolidEnum {}

    shape_members! {
      /// The member types accepted by [`GeoCompositeMembershipShape`].
      GeoMembershipShapeEnum: GeoMembershipShape {
        GeoCompositePolygon, GeoCompositeMembershipShape, GeoCompositeAreaShape,
        $($bbox,)+ $($circle,)+ $($path,)+ $($polygon,)+
      }
    }

    area_members! {
      /// The member types accepted by [`GeoCompositeAreaShape`].
      GeoAreaShapeEnum: GeoAreaShape {
        GeoCompositePolygon, GeoCompositeAreaShape,
        $($bbox,)+ $($circle,)+ $($path,)+ $($polygon,)+
      }
    }

    // A serialized area is a planet object, including composite areas.
    impl From<GeoAreaShapeEnum> for PlanetObjectEnum {
      fn from(area: GeoAreaShapeEnum) -> Self {
        match area {
          GeoAreaShapeEnum::GeoCompositePolygon(p) => Self::GeoCompositePolygon(p),
          GeoAreaShapeEnum::GeoCompositeAreaShape(s) => Self::GeoCompositeAreaShape(s),
          $(GeoAreaShapeEnum::$bbox(s) => Self::$bbox(s),)+
          $(GeoAreaShapeEnum::$circle(s) => Self::$circle(s),)+
          $(GeoAreaShapeEnum::$path(s) => Self::$path(s),)+
          $(GeoAreaShapeEnum::$polygon(s) => Self::$polygon(s),)+
        }
      }
    }

    sizeable_members! {
      /// A bounding box selected from latitude and longitude limits.
      GeoBBoxEnum: GeoBBox { $($bbox,)+ }
    }

    impl GeoBBox for GeoBBoxEnum {
      type Expanded = Self;

      fn expand(&self, angle: f64) -> Result<Self> {
        match self {
          $(Self::$bbox(shape) => shape.expand(angle).map(Into::into),)+
        }
      }
    }

    circle_members!(GeoDegeneratePoint, $($circle,)+);

    distance_sort_shapes! {
      GeoDistanceSortShape { GeoDegeneratePoint, $($circle,)+ $($path,)+ }
    }
    distance_sort_shapes! {
      GeoOutsideDistanceSortShape {
        GeoCompositePolygon, $($bbox,)+ $($circle,)+ $($path,)+ $($polygon,)+
      }
    }
    sort_from_factory!(GeoCircleEnum => GeoDistanceSortShape { GeoDegeneratePoint, $($circle,)+ });
    sort_from_factory!(GeoPathEnum => GeoDistanceSortShape { $($path,)+ });
    sort_from_factory!(GeoCircleEnum => GeoOutsideDistanceSortShape { GeoDegeneratePoint, $($circle,)+ });
    sort_from_factory!(GeoPathEnum => GeoOutsideDistanceSortShape { $($path,)+ });
    sort_from_factory!(GeoBBoxEnum => GeoOutsideDistanceSortShape { $($bbox,)+ });
    sort_from_factory!(GeoPolygonEnum => GeoOutsideDistanceSortShape { GeoCompositePolygon, $($polygon,)+ });

    impl From<GeoComplexPolygon> for GeoOutsideDistanceSortShape {
      fn from(shape: GeoComplexPolygon) -> Self {
        Self::GeoComplexPolygon(Arc::new(shape))
      }
    }

    // Select the concrete shape before visiting a point tree.
    macro_rules! with_geo_membership_shape {
      ($shape:expr, |$value:ident| $visit:expr) => {{
        use $crate::spatial3d::geom::standard_objects::GeoMembershipShapeEnum as Shape;
        match $shape {
          Shape::GeoCompositePolygon($value) => $visit,
          Shape::GeoCompositeMembershipShape($value) => $visit,
          Shape::GeoCompositeAreaShape($value) => $visit,
          $(Shape::$bbox($value) => $visit,)+
          $(Shape::$circle($value) => $visit,)+
          $(Shape::$path($value) => $visit,)+
          $(Shape::$polygon($value) => $visit,)+
        }
      }};
    }
    pub(crate) use with_geo_membership_shape;

    impl From<GeoAreaShapeEnum> for GeoMembershipShapeEnum {
      fn from(area: GeoAreaShapeEnum) -> Self {
        match area {
          GeoAreaShapeEnum::GeoCompositePolygon(shape) => Self::GeoCompositePolygon(shape),
          GeoAreaShapeEnum::GeoCompositeAreaShape(shape) => Self::GeoCompositeAreaShape(shape),
          $(GeoAreaShapeEnum::$bbox(shape) => Self::$bbox(shape),)+
          $(GeoAreaShapeEnum::$circle(shape) => Self::$circle(shape),)+
          $(GeoAreaShapeEnum::$path(shape) => Self::$path(shape),)+
          $(GeoAreaShapeEnum::$polygon(shape) => Self::$polygon(shape),)+
        }
      }
    }

    factory_members! {
      /// A path of finite width or a path along its center line alone.
      GeoPathEnum: GeoPath { $($path,)+ }
    }
    impl_geo_distance_shape!(GeoPathEnum, $($path),+);

    impl GeoPath for GeoPathEnum {
      fn compute_nearest_distance_xyz<D: DistanceStyle>(
        &self, style: &D, x: f64, y: f64, z: f64,
      ) -> Result<f64> {
        match self {
          $(Self::$path(shape) => shape.compute_nearest_distance_xyz(style, x, y, z),)+
        }
      }

      fn compute_path_center_distance_xyz<D: DistanceStyle>(
        &self, style: &D, x: f64, y: f64, z: f64,
      ) -> Result<f64> {
        match self {
          $(Self::$path(shape) => shape.compute_path_center_distance_xyz(style, x, y, z),)+
        }
      }
    }

    factory_members! {
      /// The member types accepted by [`GeoCompositePolygon`].
      #[allow(clippy::large_enum_variant)] // Store S2 cells inline without allocating per cell.
      GeoPolygonEnum: GeoPolygon {
        GeoCompositePolygon, $($polygon,)+
      }
    }

    impl GeoPolygon for GeoPolygonEnum {}
  };
}

shape_classes!(register_shapes);

impl TryFrom<SpatialObject> for GeoPoint {
  type Error = LuceneError;

  /// Checks the type after reading a tagged point from the stream.
  fn try_from(object: SpatialObject) -> Result<Self> {
    match object {
      SpatialObject::GeoPoint(point) => Ok(point),
      _ => Err(LuceneError::illegal_argument("expected GeoPoint")),
    }
  }
}
