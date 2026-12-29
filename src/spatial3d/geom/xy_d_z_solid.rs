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
  self, ALL_INSIDE, BaseXYZSolid, SOME_INSIDE, X_UNIT_VECTOR, X_VERTICAL_PLANE, Y_UNIT_VECTOR,
  Z_UNIT_VECTOR, glue_together,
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

/// A rectangular solid with a fixed Z coordinate and limits along X and Y.
/// The part of the planet inside the rectangle lies on the Z plane.
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug)]
pub struct XYdZSolid {
  base: BasePlanetObject,
  /// Minimum X coordinate.
  min_x: f64,
  /// Maximum X coordinate.
  max_x: f64,
  /// Minimum Y coordinate.
  min_y: f64,
  /// Maximum Y coordinate.
  max_y: f64,
  /// Fixed Z coordinate.
  z: f64,

  /// Minimum X plane.
  min_x_plane: SidedPlane,
  /// Maximum X plane.
  max_x_plane: SidedPlane,
  /// Minimum Y plane.
  min_y_plane: SidedPlane,
  /// Maximum Y plane.
  max_y_plane: SidedPlane,
  /// Fixed Z plane.
  z_plane: Plane,
  /// The Z plane's notable points are the prefix of the edge points.
  /// The optional single-plane sample belongs only to the edge points.
  edge_points: Vec<GeoPoint>,
  /// Number of points shared by the Z plane and a bounding plane.
  notable_z_points_len: usize,
}

impl XYdZSolid {
  /// Clips the Z plane to the X and Y limits and samples each boundary.
  ///
  /// The coordinates on `planet_model` are `min_x`, `max_x`, `min_y`, `max_y`, `z`.
  ///
  /// # Errors
  ///
  /// Returns an error for reversed or indistinguishable limits, or if a
  /// bounding plane or its intersections cannot be computed.
  pub fn new(
    planet_model: Arc<PlanetModel>,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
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
    if max_y - min_y < Vector::MINIMUM_RESOLUTION {
      return Err(LuceneError::illegal_argument(
        "Y values in wrong order or identical",
      ));
    }

    let world_min_z = planet_model.get_minimum_z_value();
    let world_max_z = planet_model.get_maximum_z_value();

    // Construct the fixed plane and the four bounding half-spaces.
    let min_x_plane = SidedPlane::from_vector_xyz(max_x, 0.0, 0.0, &X_UNIT_VECTOR, -min_x)?;
    let max_x_plane = SidedPlane::from_vector_xyz(min_x, 0.0, 0.0, &X_UNIT_VECTOR, -max_x)?;
    let min_y_plane = SidedPlane::from_vector_xyz(0.0, max_y, 0.0, &Y_UNIT_VECTOR, -min_y)?;
    let max_y_plane = SidedPlane::from_vector_xyz(0.0, min_y, 0.0, &Y_UNIT_VECTOR, -max_y)?;
    let z_plane = Plane::from_vector(&Z_UNIT_VECTOR, -z);

    // We need a sample for each of up to two disconnected parts on opposite
    // sides of the planet. Check all four pairs of adjacent planes, since
    // any pair can produce two intersections. This usually takes four square roots.
    let min_x_z = min_x_plane
      .find_intersections(
        planet_model,
        &z_plane,
        &[&max_x_plane, &min_y_plane, &max_y_plane],
      )?
      .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
    let max_x_z = max_x_plane
      .find_intersections(
        planet_model,
        &z_plane,
        &[&min_x_plane, &min_y_plane, &max_y_plane],
      )?
      .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
    let min_y_z = min_y_plane
      .find_intersections(
        planet_model,
        &z_plane,
        &[&max_y_plane, &min_x_plane, &max_x_plane],
      )?
      .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
    let max_y_z = max_y_plane
      .find_intersections(
        planet_model,
        &z_plane,
        &[&min_y_plane, &min_x_plane, &max_x_plane],
      )?
      .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;

    let mut edge_points = glue_together([min_x_z, max_x_z, min_y_z, max_y_z]);
    let notable_z_points_len = edge_points.len();

    // The Z plane alone can cut the planet without any of its four edges
    // crossing the surface. Check the four corners even when we already
    // found edge intersections.
    let min_x_min_y_z = planet_model.point_outside_xyz(min_x, min_y, z);
    let min_x_max_y_z = planet_model.point_outside_xyz(min_x, max_y, z);
    let max_x_min_y_z = planet_model.point_outside_xyz(max_x, min_y, z);
    let max_x_max_y_z = planet_model.point_outside_xyz(max_x, max_y, z);

    // The plane must reach the planet, both intervals must span zero,
    // and all four corners must lie outside the planet.
    if z - world_min_z >= -Vector::MINIMUM_RESOLUTION
      && z - world_max_z <= Vector::MINIMUM_RESOLUTION
      && min_x < 0.0
      && max_x > 0.0
      && min_y < 0.0
      && max_y > 0.0
      && min_x_min_y_z
      && min_x_max_y_z
      && max_x_min_y_z
      && max_x_max_y_z
      // Intersect the fixed plane with a perpendicular plane through the origin.
      // Sample the Z plane using the vertical plane through the X axis.
      && let Some(int_point) = z_plane.get_sample_intersection_point(planet_model, &X_VERTICAL_PLANE)?
    {
      edge_points.push(int_point);
    }

    Ok(Self {
      base,
      min_x,
      max_x,
      min_y,
      max_y,
      z,
      min_x_plane,
      max_x_plane,
      min_y_plane,
      max_y_plane,
      z_plane,
      edge_points,
      notable_z_points_len,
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
      read_double(input)?,
    )
  }
}

impl SerializableObject for XYdZSolid {
  /// Writes the original coordinates, including limits outside the planet.
  fn write<W: Write + ?Sized>(&self, out: &mut W) -> Result<()> {
    write_double(out, self.min_x)?;
    write_double(out, self.max_x)?;
    write_double(out, self.min_y)?;
    write_double(out, self.max_y)?;
    write_double(out, self.z)
  }
}

impl PlanetObject for XYdZSolid {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl XYZSolid for XYdZSolid {}

impl BaseXYZSolid for XYdZSolid {
  /// Returns a sample for each component of the boundary on the planet.
  fn get_edge_points(&self) -> &[GeoPoint] {
    &self.edge_points
  }
}

impl Membership for XYdZSolid {
  /// Tests the fixed plane and the four limits in coordinate order.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(
      self.min_x_plane.is_within(x, y, z)?
        && self.max_x_plane.is_within(x, y, z)?
        && self.min_y_plane.is_within(x, y, z)?
        && self.max_y_plane.is_within(x, y, z)?
        && self.z_plane.evaluate_is_zero_xyz(x, y, z),
    )
  }
}

impl GeoArea for XYdZSolid {
  /// Tests both sets of boundary samples before looking for a crossing of the Z plane.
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

    // The whole solid lies on the Z plane. Test only the part inside its four bounds.
    if path.intersects(
      &self.z_plane,
      &self.edge_points[..self.notable_z_points_len],
      &[
        &self.min_x_plane,
        &self.max_x_plane,
        &self.min_y_plane,
        &self.max_y_plane,
      ],
    )? {
      // eprintln!("Edges intersect");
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

impl PartialEq for XYdZSolid {
  fn eq(&self, other: &Self) -> bool {
    if !base_xyz_solid::equals(self, other) {
      return false;
    }
    other.min_x_plane == self.min_x_plane
      && other.max_x_plane == self.max_x_plane
      && other.min_y_plane == self.min_y_plane
      && other.max_y_plane == self.max_y_plane
      && other.z_plane == self.z_plane
  }
}

impl XYdZSolid {
  /// Combines the model and the five defining planes in coordinate order.
  pub fn hash_code(&self) -> i32 {
    let mut result = base_xyz_solid::hash_code(self);

    result = result
      .wrapping_mul(31)
      .wrapping_add(self.min_x_plane.hash_code());
    result = result
      .wrapping_mul(31)
      .wrapping_add(self.max_x_plane.hash_code());
    result = result
      .wrapping_mul(31)
      .wrapping_add(self.min_y_plane.hash_code());
    result = result
      .wrapping_mul(31)
      .wrapping_add(self.max_y_plane.hash_code());
    result = result
      .wrapping_mul(31)
      .wrapping_add(self.z_plane.hash_code());

    result
  }
}

impl Hash for XYdZSolid {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.min_x_plane.hash(state);
    self.max_x_plane.hash(state);
    self.min_y_plane.hash(state);
    self.max_y_plane.hash(state);
    self.z_plane.hash(state);
  }
}

impl Display for XYdZSolid {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "XYdZSolid: {{planetmodel={}, minXplane={}, maxXplane={}, minYplane={}, maxYplane={}, zplane={}}}",
      self.base.planet_model,
      self.min_x_plane,
      self.max_x_plane,
      self.min_y_plane,
      self.max_y_plane,
      self.z_plane
    )
  }
}
