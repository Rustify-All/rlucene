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
use crate::core::util::error::lucene_error::Result;
use crate::spatial3d::geom::base_planet_object::BasePlanetObject;
use crate::spatial3d::geom::base_xyz_solid::{self, ALL_INSIDE, BaseXYZSolid, SOME_INSIDE};
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::planet_object::PlanetObject;
use crate::spatial3d::geom::serializable_object::{SerializableObject, read_double, write_double};
use crate::spatial3d::geom::xyz_solid::XYZSolid;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::sync::Arc;

/// A rectangular solid collapsed to a single XYZ position. Its intersection
/// with the planet is either that point or the empty set.
///
/// This is an internal implementation detail of Geo3D.
#[allow(non_camel_case_types)]
#[derive(Clone, Debug)]
pub struct dXdYdZSolid {
  base: BasePlanetObject,
  /// Fixed X coordinate.
  x: f64,
  /// Fixed Y coordinate.
  y: f64,
  /// Fixed Z coordinate.
  z: f64,

  /// The point if it lies on the planet, also the sole boundary sample.
  /// An off-surface position has no point and an empty edge slice.
  the_point: Option<GeoPoint>,
}

impl dXdYdZSolid {
  /// Keeps `(x, y, z)` as a boundary sample only if it lies on `planet_model`.
  pub fn new(planet_model: Arc<PlanetModel>, x: f64, y: f64, z: f64) -> Self {
    let base = BasePlanetObject::new(planet_model);
    let planet_model = base.get_planet_model();
    let is_on_surface = planet_model.point_on_surface_xyz(x, y, z);
    let the_point = if is_on_surface {
      Some(GeoPoint::from_xyz(x, y, z))
    } else {
      None
    };
    Self {
      base,
      x,
      y,
      z,
      the_point,
    }
  }

  /// Reads the defining coordinates from `input` in X, Y, Z order and reconstructs
  /// the solid on `planet_model`.
  pub fn read<R: Read + ?Sized>(planet_model: Arc<PlanetModel>, input: &mut R) -> Result<Self> {
    Ok(Self::new(
      planet_model,
      read_double(input)?,
      read_double(input)?,
      read_double(input)?,
    ))
  }
}

impl SerializableObject for dXdYdZSolid {
  /// Writes the position even if it lies off the surface.
  fn write<W: Write + ?Sized>(&self, out: &mut W) -> Result<()> {
    write_double(out, self.x)?;
    write_double(out, self.y)?;
    write_double(out, self.z)
  }
}

impl PlanetObject for dXdYdZSolid {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl XYZSolid for dXdYdZSolid {}

impl BaseXYZSolid for dXdYdZSolid {
  /// The surface point, when present, is the only edge point.
  fn get_edge_points(&self) -> &[GeoPoint] {
    self.the_point.as_slice()
  }
}

impl Membership for dXdYdZSolid {
  /// Tests identity only when the specified point lies on the surface.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    let Some(the_point) = &self.the_point else {
      return Ok(false);
    };
    Ok(the_point.is_identical_xyz(x, y, z))
  }
}

impl GeoArea for dXdYdZSolid {
  /// A point off the surface is disjoint from every shape.
  fn get_relationship<S: GeoShape>(&self, path: &S) -> Result<i32> {
    if self.the_point.is_none() {
      return Ok(DISJOINT);
    }

    // eprintln!("{self} relationship with shape {:p}", path);
    let inside_rectangle = base_xyz_solid::is_shape_inside_area(self, path)?;
    if inside_rectangle == SOME_INSIDE {
      // eprintln!("Some shape points inside the solid");
      return Ok(OVERLAPS);
    }

    // Determine whether the shape contains the entire solid.
    let inside_shape = base_xyz_solid::is_area_inside_shape(self, path)?;
    if inside_shape == SOME_INSIDE {
      // eprintln!("Some solid points inside the shape");
      return Ok(OVERLAPS);
    }

    if inside_rectangle == ALL_INSIDE && inside_shape == ALL_INSIDE {
      // eprintln!("All samples inside each other");
      return Ok(OVERLAPS);
    }

    if inside_rectangle == ALL_INSIDE {
      // eprintln!("All shape samples inside the solid");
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

impl PartialEq for dXdYdZSolid {
  fn eq(&self, other: &Self) -> bool {
    if !base_xyz_solid::equals(self, other) || other.the_point.is_some() != self.the_point.is_some()
    {
      return false;
    }
    if let Some(the_point) = &self.the_point {
      return other.the_point.as_ref() == Some(the_point);
    }
    true
  }
}

impl dXdYdZSolid {
  /// Combines the model, the surface flag and, when present, the point.
  pub fn hash_code(&self) -> i32 {
    let mut result = base_xyz_solid::hash_code(self);
    result = result
      .wrapping_mul(31)
      .wrapping_add(i32::from(self.the_point.is_some()));
    if let Some(the_point) = &self.the_point {
      result = result.wrapping_mul(31).wrapping_add(the_point.hash_code());
    }
    result
  }
}

impl Hash for dXdYdZSolid {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.the_point.hash(state);
  }
}

impl Display for dXdYdZSolid {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "dXdYdZSolid: {{planetmodel={}, isOnSurface={}, thePoint=",
      self.base.planet_model,
      self.the_point.is_some()
    )?;
    if let Some(p) = &self.the_point {
      write!(f, "{p}")?;
    } else {
      f.write_str("null")?;
    }
    f.write_str("}")
  }
}
