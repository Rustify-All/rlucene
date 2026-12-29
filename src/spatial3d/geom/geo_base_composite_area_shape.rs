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
use super::geo_area::{CONTAINS, DISJOINT, GeoArea, OVERLAPS, WITHIN};
use super::geo_area_shape::GeoAreaShape;
use super::geo_base_composite_membership_shape::GeoBaseCompositeMembershipShape;
use super::geo_base_composite_shape::CompositeMember;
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
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::borrow::Cow;
use std::io::{Read, Write};
use std::sync::Arc;

/// Boundary intersections and spatial relationships for a composite of areas.
///
/// Each component contributes its own edges. A point is inside the composite
/// if it is inside any of the components.
///
/// The type `T` determines which areas the composite can hold.
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct GeoBaseCompositeAreaShape<T: GeoAreaShape> {
  /// Membership and outside distances for the same set of areas.
  pub membership: GeoBaseCompositeMembershipShape<T>,
}

impl<T: GeoAreaShape> GeoBaseCompositeAreaShape<T> {
  /// All edge points lie inside the other shape.
  const ALL_INSIDE: i32 = 0;
  /// Some edge points lie inside and others outside.
  const SOME_INSIDE: i32 = 1;
  /// No edge points lie inside, including when the sample set is empty.
  const NONE_INSIDE: i32 = 2;

  /// Creates an empty composite area on `planet_model`.
  pub fn new(planet_model: Arc<PlanetModel>) -> Self {
    Self {
      membership: GeoBaseCompositeMembershipShape::new(planet_model),
    }
  }

  /// Reads the areas from `input_stream` using the shared planet model and the member type `T`.
  pub fn read<R: Read + ?Sized>(
    planet_model: Arc<PlanetModel>,
    input_stream: &mut R,
  ) -> Result<Self>
  where
    T: CompositeMember,
  {
    Ok(Self {
      membership: GeoBaseCompositeMembershipShape::read(planet_model, input_stream)?,
    })
  }

  /// Tests the edges of each member, including edges inside another member.
  pub fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    for geo_area_shape in self.membership.composite.get_shapes() {
      if geo_area_shape.intersects_shape(geo_shape)? {
        return Ok(true);
      }
    }
    Ok(false)
  }
}

impl<T: GeoAreaShape + TaggedObject> GeoAreaShape for GeoBaseCompositeAreaShape<T> {
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    Self::intersects_shape(self, geo_shape)
  }
}

impl<T: GeoAreaShape> GeoArea for GeoBaseCompositeAreaShape<T> {
  /// Determines the relationship of `geo_shape` to this composite area.
  ///
  /// Mixed samples in either direction or mutual inclusion imply overlap.
  /// Otherwise a boundary intersection can still establish overlap before
  /// either containment result is considered.
  ///
  /// # Errors
  ///
  /// Rejects different planet models before sampling either boundary.
  /// Propagates errors from membership and intersection tests.
  fn get_relationship<S: GeoShape>(&self, geo_shape: &S) -> Result<i32> {
    if geo_shape.get_planet_model() != self.membership.composite.get_planet_model() {
      return Err(LuceneError::illegal_argument(
        "Cannot relate shapes with different planet models.",
      ));
    }
    let inside_geo_area_shape = self.is_shape_inside_geo_area_shape(geo_shape)?;
    if inside_geo_area_shape == Self::SOME_INSIDE {
      return Ok(OVERLAPS);
    }
    let inside_shape = self.is_geo_area_shape_inside_shape(geo_shape)?;
    if inside_shape == Self::SOME_INSIDE {
      return Ok(OVERLAPS);
    }
    if inside_geo_area_shape == Self::ALL_INSIDE && inside_shape == Self::ALL_INSIDE {
      return Ok(OVERLAPS);
    }
    if self.intersects_shape(geo_shape)? {
      return Ok(OVERLAPS);
    }
    if inside_geo_area_shape == Self::ALL_INSIDE {
      return Ok(WITHIN);
    }
    if inside_shape == Self::ALL_INSIDE {
      return Ok(CONTAINS);
    }
    Ok(DISJOINT)
  }
}

impl<T: GeoAreaShape> GeoBaseCompositeAreaShape<T> {
  /// Classifies the edge points of `geo_shape` by membership in the composite.
  fn is_shape_inside_geo_area_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<i32> {
    let mut found_outside = false;
    let mut found_inside = false;
    for p in geo_shape.get_edge_points().iter() {
      if self.is_within_vector(p)? {
        found_inside = true;
      } else {
        found_outside = true;
      }
      if found_inside && found_outside {
        return Ok(Self::SOME_INSIDE);
      }
    }
    if !found_inside && !found_outside {
      return Ok(Self::NONE_INSIDE);
    }
    if found_inside && !found_outside {
      return Ok(Self::ALL_INSIDE);
    }
    if found_outside && !found_inside {
      return Ok(Self::NONE_INSIDE);
    }
    Ok(Self::SOME_INSIDE)
  }

  /// Classifies edge points from all members by membership in `geo_shape`.
  fn is_geo_area_shape_inside_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<i32> {
    let mut found_outside = false;
    let mut found_inside = false;
    for p in self.membership.composite.get_edge_points().iter() {
      if geo_shape.is_within_vector(p)? {
        found_inside = true;
      } else {
        found_outside = true;
      }
      if found_inside && found_outside {
        return Ok(Self::SOME_INSIDE);
      }
    }
    if !found_inside && !found_outside {
      return Ok(Self::NONE_INSIDE);
    }
    if found_inside && !found_outside {
      return Ok(Self::ALL_INSIDE);
    }
    if found_outside && !found_inside {
      return Ok(Self::NONE_INSIDE);
    }
    Ok(Self::SOME_INSIDE)
  }
}

impl<T: GeoAreaShape + TaggedObject> SerializableObject for GeoBaseCompositeAreaShape<T> {
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    self.membership.write(output_stream)
  }
}

impl<T: GeoAreaShape + TaggedObject> PlanetObject for GeoBaseCompositeAreaShape<T> {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.membership.get_planet_model()
  }
}

impl<T: GeoAreaShape> Membership for GeoBaseCompositeAreaShape<T> {
  fn is_within_vector(&self, point: &Vector) -> Result<bool> {
    self.membership.is_within_vector(point)
  }

  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    self.membership.is_within(x, y, z)
  }
}

impl<T: GeoAreaShape + TaggedObject> GeoShape for GeoBaseCompositeAreaShape<T> {
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    self.membership.get_edge_points()
  }

  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    plane: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    self.membership.intersects(plane, notable_points, bounds)
  }
}

impl<T: GeoAreaShape> Bounded for GeoBaseCompositeAreaShape<T> {
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    self.membership.get_bounds(bounds)
  }
}

impl<T: GeoAreaShape + TaggedObject> GeoBounds for GeoBaseCompositeAreaShape<T> {}

impl<T: GeoAreaShape> GeoOutsideDistance for GeoBaseCompositeAreaShape<T> {
  fn compute_outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    self
      .membership
      .compute_outside_distance(distance_style, point)
  }

  fn compute_outside_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    self
      .membership
      .compute_outside_distance_xyz(distance_style, x, y, z)
  }
}

impl<T: GeoAreaShape + TaggedObject> GeoMembershipShape for GeoBaseCompositeAreaShape<T> {}
