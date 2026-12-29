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
use super::geo_base_composite_shape::{CompositeMember, GeoBaseCompositeShape};
use super::geo_bounds::GeoBounds;
use super::geo_membership_shape::GeoMembershipShape;
use super::geo_outside_distance::GeoOutsideDistance;
use super::geo_point::GeoPoint;
use super::geo_shape::GeoShape;
use super::membership::Membership;
use super::plane::Plane;
use super::planet_model::PlanetModel;
use super::planet_object::PlanetObject;
use super::serializable_object::SerializableObject;
use super::standard_objects::TaggedObject;
use super::vector::Vector;
use crate::core::util::error::lucene_error::Result;
use std::borrow::Cow;
use std::io::{Read, Write};
use std::sync::Arc;

/// Outside distance calculations for a composite of membership shapes.
///
/// Each member supplies its own distance to an exterior point. A point within
/// any member belongs to the composite, even if it lies outside all the others.
///
/// The type `T` determines which membership shapes the composite can hold.
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct GeoBaseCompositeMembershipShape<T: GeoMembershipShape> {
  /// The planet model and the ordered members used for both tests.
  pub composite: GeoBaseCompositeShape<T>,
}

impl<T: GeoMembershipShape> GeoBaseCompositeMembershipShape<T> {
  /// Creates an empty composite on `planet_model`.
  pub fn new(planet_model: Arc<PlanetModel>) -> Self {
    Self {
      composite: GeoBaseCompositeShape::new(planet_model),
    }
  }

  /// Reads the members from `input_stream` on the supplied planet, checking each against `T`.
  pub fn read<R: Read + ?Sized>(
    planet_model: Arc<PlanetModel>,
    input_stream: &mut R,
  ) -> Result<Self>
  where
    T: CompositeMember,
  {
    Ok(Self {
      composite: GeoBaseCompositeShape::read(planet_model, input_stream)?,
    })
  }
}

impl<T: GeoMembershipShape> GeoOutsideDistance for GeoBaseCompositeMembershipShape<T> {
  /// Measures the outside distance using the point's Cartesian coordinates.
  fn compute_outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    self.compute_outside_distance_xyz(distance_style, point.x, point.y, point.z)
  }

  /// A point in any member has zero distance. For an outside point, take
  /// the least member distance. An empty composite yields positive infinity.
  fn compute_outside_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    if self.is_within(x, y, z)? {
      return Ok(0.0);
    }
    let mut distance = f64::INFINITY;
    for shape in self.composite.get_shapes() {
      let normal_distance = shape.compute_outside_distance_xyz(distance_style, x, y, z)?;
      if normal_distance < distance {
        distance = normal_distance;
      }
    }
    Ok(distance)
  }
}

impl<T: GeoMembershipShape + TaggedObject> SerializableObject
  for GeoBaseCompositeMembershipShape<T>
{
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    self.composite.write(output_stream)
  }
}

impl<T: GeoMembershipShape + TaggedObject> PlanetObject for GeoBaseCompositeMembershipShape<T> {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.composite.get_planet_model()
  }
}

impl<T: GeoMembershipShape> Membership for GeoBaseCompositeMembershipShape<T> {
  fn is_within_vector(&self, point: &Vector) -> Result<bool> {
    self.composite.is_within_vector(point)
  }

  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    self.composite.is_within(x, y, z)
  }
}

impl<T: GeoMembershipShape + TaggedObject> GeoShape for GeoBaseCompositeMembershipShape<T> {
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    self.composite.get_edge_points()
  }

  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    plane: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    self.composite.intersects(plane, notable_points, bounds)
  }
}

impl<T: GeoMembershipShape> Bounded for GeoBaseCompositeMembershipShape<T> {
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    self.composite.get_bounds(bounds)
  }
}

impl<T: GeoMembershipShape + TaggedObject> GeoBounds for GeoBaseCompositeMembershipShape<T> {}

impl<T: GeoMembershipShape + TaggedObject> GeoMembershipShape
  for GeoBaseCompositeMembershipShape<T>
{
}
