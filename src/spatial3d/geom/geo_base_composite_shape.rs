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
use super::base_planet_object::BasePlanetObject;
use super::bounded::Bounded;
use super::bounds::Bounds;
use super::geo_bounds::GeoBounds;
use super::geo_point::GeoPoint;
use super::geo_shape::GeoShape;
use super::membership::Membership;
use super::plane::Plane;
use super::planet_model::PlanetModel;
use super::planet_object::PlanetObject;
use super::serializable_object::{
  SerializableObject, read_heterogeneous_array, write_heterogeneous_array,
};
use super::standard_objects::{SpatialObject, TaggedObject};
use super::vector::Vector;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::borrow::Cow;
use std::fmt;
use std::io::{Read, Write};
use std::sync::Arc;

/// A shape that can be stored in a composite's heterogeneous array.
///
/// Each composite fixes the set of shapes it accepts. The conversion from
/// [`SpatialObject`] checks that constraint after reading each member.
pub trait CompositeMember:
  GeoShape + TaggedObject + TryFrom<SpatialObject, Error = LuceneError>
{
  /// Returns the member's contribution to the ordered list hash.
  fn hash_code(&self) -> i32;
}

/// Storage and common operations for a group of shapes on the same planet.
///
/// Membership is the union of the members. Each member contributes all its
/// edges, even where they lie inside another member.
///
/// Writing the heterogeneous member list requires each member to supply a
/// type tag. Membership and bounds calculations need only the geometry.
///
/// The type `T` determines which shapes the composite can hold.
///
/// This API is experimental.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct GeoBaseCompositeShape<T: GeoShape> {
  base: BasePlanetObject,
  /// Members in insertion order, including duplicates.
  shapes: Vec<T>,
}

impl<T: GeoShape> GeoBaseCompositeShape<T> {
  /// Creates an empty composite on `planet_model`.
  pub fn new(planet_model: Arc<PlanetModel>) -> Self {
    Self {
      base: BasePlanetObject::new(planet_model),
      shapes: Vec::new(),
    }
  }

  /// Borrows the model shared by all the members.
  pub fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }

  /// Appends a shape. A different planet model is rejected before changing the list.
  pub fn add_shape<S: Into<T>>(&mut self, shape: S) -> Result<()> {
    let shape = shape.into();
    if shape.get_planet_model() != self.get_planet_model() {
      return Err(LuceneError::illegal_argument(
        "Cannot add a shape into a composite with different planet models.",
      ));
    }
    self.shapes.push(shape);
    Ok(())
  }

  /// Returns the number of shapes in the composite.
  pub fn size(&self) -> usize {
    self.shapes.len()
  }

  /// Returns the shape at the given zero-based index.
  pub fn get_shape(&self, index: usize) -> Result<&T> {
    self.shapes.get(index).ok_or_else(|| {
      LuceneError::array_index_out_of_bounds(format!(
        "Index {index} out of bounds for length {}",
        self.shapes.len()
      ))
    })
  }

  /// Reads the entire array from `input_stream` using `planet_model` and the member type `T`,
  /// then adds its members in stream order.
  pub fn read<R: Read + ?Sized>(
    planet_model: Arc<PlanetModel>,
    input_stream: &mut R,
  ) -> Result<Self>
  where
    T: CompositeMember,
  {
    let mut composite = Self::new(planet_model.clone());
    let array = read_heterogeneous_array::<T, _>(planet_model, input_stream)?;
    for member in array {
      composite.add_shape(member)?;
    }
    Ok(composite)
  }
}

impl<T: GeoShape + TaggedObject> SerializableObject for GeoBaseCompositeShape<T> {
  /// Writes each member with its own type tag. The enclosing shape supplies the planet.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    write_heterogeneous_array(output_stream, &self.shapes)
  }
}

impl<T: GeoShape + TaggedObject> PlanetObject for GeoBaseCompositeShape<T> {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    Self::get_planet_model(self)
  }
}

impl<T: GeoShape> Membership for GeoBaseCompositeShape<T> {
  /// Tests the vector's Cartesian coordinates against the union of the members.
  fn is_within_vector(&self, point: &Vector) -> Result<bool> {
    self.is_within(point.x, point.y, point.z)
  }

  /// Stops as soon as a member contains the point.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    for shape in &self.shapes {
      if shape.is_within(x, y, z)? {
        return Ok(true);
      }
    }
    Ok(false)
  }
}

// The area relationship test also needs edge samples from members that
// have no type tag. Keep the geometric operations available to them.
impl<T: GeoShape> GeoBaseCompositeShape<T> {
  /// Concatenates the members' edge samples in insertion order.
  pub fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    let mut edge_points = Vec::new();
    for shape in &self.shapes {
      match shape.get_edge_points() {
        Cow::Borrowed(points) => edge_points.extend_from_slice(points),
        Cow::Owned(points) => edge_points.extend(points),
      }
    }
    Cow::Owned(edge_points)
  }

  /// Tests the same bounded arc against each member until an edge meets it.
  pub fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    p: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    for shape in &self.shapes {
      if shape.intersects(p, notable_points, bounds)? {
        return Ok(true);
      }
    }
    Ok(false)
  }
}

impl<T: GeoShape + TaggedObject> GeoShape for GeoBaseCompositeShape<T> {
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Self::get_edge_points(self)
  }

  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    plane: &Plane,
    notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    Self::intersects(self, plane, notable_points, bounds)
  }
}

impl<T: GeoShape> Bounded for GeoBaseCompositeShape<T> {
  /// Accumulates all members' bounds in the supplied accumulator.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    for shape in &self.shapes {
      shape.get_bounds(bounds)?;
    }
    Ok(())
  }
}

impl<T: GeoShape + TaggedObject> GeoBounds for GeoBaseCompositeShape<T> {}

impl<T: GeoShape> GeoBaseCompositeShape<T> {
  /// Adds the planet model's hash to the hash of the ordered member list.
  pub fn hash_code(&self) -> i32
  where
    T: CompositeMember,
  {
    let list_hash = self.shapes.iter().fold(1_i32, |hash, shape| {
      hash.wrapping_mul(31).wrapping_add(shape.hash_code())
    });
    self.base.hash_code().wrapping_add(list_hash)
  }

  /// Returns a read-only view of the composed shapes.
  pub fn get_shapes(&self) -> &[T] {
    &self.shapes
  }
}

impl<T: GeoShape + fmt::Display> GeoBaseCompositeShape<T> {
  /// Formats the member list enclosed by each concrete composite's name and braces.
  pub(super) fn fmt_shapes(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("[")?;
    for (i, shape) in self.shapes.iter().enumerate() {
      if i != 0 {
        f.write_str(", ")?;
      }
      write!(f, "{shape}")?;
    }
    f.write_str("]")
  }
}
