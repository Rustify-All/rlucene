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
use super::bounded::Bounded;
use super::bounds::Bounds;
use super::distance_style::DistanceStyle;
use super::geo_area::GeoArea;
use super::geo_area_shape::GeoAreaShape;
use super::geo_base_composite_area_shape::GeoBaseCompositeAreaShape;
use super::geo_bounds::GeoBounds;
use super::geo_membership_shape::GeoMembershipShape;
use super::geo_outside_distance::GeoOutsideDistance;
use super::geo_point::GeoPoint;
use super::geo_polygon::GeoPolygon;
use super::geo_shape::GeoShape;
use super::membership::Membership;
use super::plane::Plane;
use super::planet_model::PlanetModel;
use super::planet_object::PlanetObject;
use super::serializable_object::SerializableObject;
use super::standard_objects::GeoPolygonEnum;
use super::vector::Vector;
use crate::core::util::error::lucene_error::Result;
use std::borrow::Cow;
use std::fmt;
use std::io::{Read, Write};
use std::sync::Arc;

/// A composite area restricted to polygons. The composite itself is a polygon
/// and can be used as a member of another polygon composite.
///
/// This API is experimental.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct GeoCompositePolygon {
  area: GeoBaseCompositeAreaShape<GeoPolygonEnum>,
}

impl GeoCompositePolygon {
  /// Creates an empty composite on the supplied planet model.
  pub fn new(planet_model: Arc<PlanetModel>) -> Self {
    Self {
      area: GeoBaseCompositeAreaShape::new(planet_model),
    }
  }

  /// Reads members in order from `input_stream`, checking that each implements
  /// [`GeoPolygon`] and using the supplied model for all of them.
  pub fn read<R: Read + ?Sized>(
    planet_model: Arc<PlanetModel>,
    input_stream: &mut R,
  ) -> Result<Self> {
    Ok(Self {
      area: GeoBaseCompositeAreaShape::read(planet_model, input_stream)?,
    })
  }

  /// Appends a polygon on the same planet. A model mismatch leaves the composite unchanged.
  pub fn add_shape<S: Into<GeoPolygonEnum>>(&mut self, shape: S) -> Result<()> {
    self.area.membership.composite.add_shape(shape)
  }

  /// Returns the number of members, including repeated polygons.
  pub fn size(&self) -> usize {
    self.area.membership.composite.size()
  }

  /// Borrows the member at the given zero-based index.
  pub fn get_shape(&self, index: usize) -> Result<&GeoPolygonEnum> {
    self.area.membership.composite.get_shape(index)
  }

  /// Returns the hash of the planet model and the ordered member list.
  pub fn hash_code(&self) -> i32 {
    self.area.membership.composite.hash_code()
  }

  /// Returns a read-only view of the polygons in insertion order.
  pub fn get_shapes(&self) -> &[GeoPolygonEnum] {
    self.area.membership.composite.get_shapes()
  }
}

impl fmt::Display for GeoCompositePolygon {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("GeoCompositePolygon: {")?;
    self.area.membership.composite.fmt_shapes(f)?;
    f.write_str("}")
  }
}

impl SerializableObject for GeoCompositePolygon {
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    self.area.write(output_stream)
  }
}

impl PlanetObject for GeoCompositePolygon {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.area.get_planet_model()
  }
}

impl Membership for GeoCompositePolygon {
  fn is_within_vector(&self, point: &Vector) -> Result<bool> {
    self.area.is_within_vector(point)
  }

  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    self.area.is_within(x, y, z)
  }
}

impl GeoShape for GeoCompositePolygon {
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    self.area.get_edge_points()
  }

  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    plane: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    self.area.intersects(plane, notable_points, bounds)
  }
}

impl Bounded for GeoCompositePolygon {
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    self.area.get_bounds(bounds)
  }
}

impl GeoBounds for GeoCompositePolygon {}

impl GeoOutsideDistance for GeoCompositePolygon {
  fn compute_outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    self.area.compute_outside_distance(distance_style, point)
  }

  fn compute_outside_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    self
      .area
      .compute_outside_distance_xyz(distance_style, x, y, z)
  }
}

impl GeoMembershipShape for GeoCompositePolygon {}

impl GeoAreaShape for GeoCompositePolygon {
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    self.area.intersects_shape(geo_shape)
  }
}

impl GeoArea for GeoCompositePolygon {
  fn get_relationship<S: GeoShape>(&self, geo_shape: &S) -> Result<i32> {
    self.area.get_relationship(geo_shape)
  }
}

impl GeoPolygon for GeoCompositePolygon {}
