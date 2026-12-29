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
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::spatial3d::geom::base_planet_object::BasePlanetObject;
use crate::spatial3d::geom::base_xyz_solid::{
  self, ALL_INSIDE, BaseXYZSolid, SOME_INSIDE, X_UNIT_VECTOR, Y_UNIT_VECTOR, Z_UNIT_VECTOR,
};
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::planet_object::PlanetObject;
use crate::spatial3d::geom::serializable_object::{SerializableObject, read_double, write_double};
use crate::spatial3d::geom::sided_plane::SidedPlane;
use crate::spatial3d::geom::vector::Vector;
use crate::spatial3d::geom::xyz_solid::XYZSolid;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::sync::Arc;

/// A rectangular solid with fixed Y and Z coordinates. Its segment along
/// the X axis can meet the planet at zero, one or two points.
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug)]
pub struct XdYdZSolid {
  base: BasePlanetObject,
  /// Minimum X coordinate.
  min_x: f64,
  /// Maximum X coordinate.
  max_x: f64,
  /// Fixed Y coordinate.
  y: f64,
  /// Fixed Z coordinate.
  z: f64,

  /// The points on the planet also serve as the edge points.
  surface_points: Vec<GeoPoint>,
}

impl XdYdZSolid {
  /// Intersects the fixed planes and clips the resulting points to the X interval.
  ///
  /// The coordinates on `planet_model` are `min_x`, `max_x`, `y`, `z`.
  ///
  /// # Errors
  ///
  /// Returns an error if the X limits are reversed or indistinguishable.
  pub fn new(
    planet_model: Arc<PlanetModel>,
    min_x: f64,
    max_x: f64,
    y: f64,
    z: f64,
  ) -> Result<Self> {
    let base = BasePlanetObject::new(planet_model);
    let planet_model = base.get_planet_model();
    // Check that each non-degenerate interval has a distinguishable extent.
    if max_x - min_x < Vector::MINIMUM_RESOLUTION {
      return Err(LuceneError::illegal_argument(
        "X values in wrong order or identical",
      ));
    }

    // Intersect the two fixed planes subject to both X bounds.
    let y_plane = Plane::from_vector(&Y_UNIT_VECTOR, -y);
    let z_plane = Plane::from_vector(&Z_UNIT_VECTOR, -z);
    let min_x_plane = SidedPlane::from_vector_xyz(max_x, 0.0, 0.0, &X_UNIT_VECTOR, -min_x)?;
    let max_x_plane = SidedPlane::from_vector_xyz(min_x, 0.0, 0.0, &X_UNIT_VECTOR, -max_x)?;
    let surface_points = y_plane
      .find_intersections(planet_model, &z_plane, &[&min_x_plane, &max_x_plane])?
      .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
    Ok(Self {
      base,
      min_x,
      max_x,
      y,
      z,
      surface_points,
    })
  }

  /// Reads the defining coordinates from `input` in X, Y, Z order and reconstructs
  /// the solid on `planet_model`.
  pub fn read<R: Read + ?Sized>(planet_model: Arc<PlanetModel>, input: &mut R) -> Result<Self> {
    Self::new(
      planet_model,
      read_double(input)?,
      read_double(input)?,
      read_double(input)?,
      read_double(input)?,
    )
  }
}

impl SerializableObject for XdYdZSolid {
  /// Writes the original coordinates, including limits outside the planet.
  fn write<W: Write + ?Sized>(&self, out: &mut W) -> Result<()> {
    write_double(out, self.min_x)?;
    write_double(out, self.max_x)?;
    write_double(out, self.y)?;
    write_double(out, self.z)
  }
}

impl PlanetObject for XdYdZSolid {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl XYZSolid for XdYdZSolid {}

impl BaseXYZSolid for XdYdZSolid {
  /// Every point of the clipped segment on the planet is an edge point.
  fn get_edge_points(&self) -> &[GeoPoint] {
    &self.surface_points
  }
}

impl Membership for XdYdZSolid {
  /// Tests the coordinates against each surface point in turn.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    for p in &self.surface_points {
      if p.is_identical_xyz(x, y, z) {
        return Ok(true);
      }
    }
    Ok(false)
  }
}

impl GeoArea for XdYdZSolid {
  /// Classifies the shape and the solid using their two sets of edge points.
  fn get_relationship<S: GeoShape>(&self, path: &S) -> Result<i32> {
    // eprintln!("{self} relationship with shape {:p}", path);
    let inside_rectangle = base_xyz_solid::is_shape_inside_area(self, path)?;
    if inside_rectangle == SOME_INSIDE {
      // eprintln!("Some shape points inside the solid");
      return Ok(OVERLAPS);
    }

    // Determine whether the shape contains the entire solid.
    let inside_shape = base_xyz_solid::is_area_inside_shape(self, path)?;
    if inside_shape == SOME_INSIDE {
      return Ok(OVERLAPS);
    }

    if inside_rectangle == ALL_INSIDE && inside_shape == ALL_INSIDE {
      // eprintln!("All samples inside each other");
      return Ok(OVERLAPS);
    }

    if inside_rectangle == ALL_INSIDE {
      return Ok(WITHIN);
    }

    if inside_shape == ALL_INSIDE {
      // eprintln!("Shape contains all solid samples");
      return Ok(CONTAINS);
    }

    // eprintln!("Disjoint");
    Ok(DISJOINT)
  }
}

impl PartialEq for XdYdZSolid {
  fn eq(&self, other: &Self) -> bool {
    if !base_xyz_solid::equals(self, other)
      || self.surface_points.len() != other.surface_points.len()
    {
      return false;
    }
    for i in 0..self.surface_points.len() {
      if self.surface_points[i] != other.surface_points[i] {
        return false;
      }
    }
    true
  }
}

impl XdYdZSolid {
  /// Combines the model and the surface points in intersection order.
  pub fn hash_code(&self) -> i32 {
    let mut result = base_xyz_solid::hash_code(self);
    for p in &self.surface_points {
      result = result.wrapping_mul(31).wrapping_add(p.hash_code());
    }
    result
  }
}

impl Hash for XdYdZSolid {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.surface_points.hash(state);
  }
}

impl Display for XdYdZSolid {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "XdYdZSolid: {{planetmodel={}, ", self.base.planet_model)?;
    for p in &self.surface_points {
      write!(f, " {p} ")?;
    }
    f.write_str("}")
  }
}
