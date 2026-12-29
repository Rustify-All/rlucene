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
  self, ALL_INSIDE, BaseXYZSolid, EMPTY_POINTS, SOME_INSIDE, X_UNIT_VECTOR, X_VERTICAL_PLANE,
  Y_UNIT_VECTOR, Y_VERTICAL_PLANE, Z_UNIT_VECTOR, glue_together,
};
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::planet_object::PlanetObject;
use crate::spatial3d::geom::serializable_object::{SerializableObject, read_double, write_double};
use crate::spatial3d::geom::sided_plane::SidedPlane;
use crate::spatial3d::geom::vector::Vector;
use crate::spatial3d::geom::xyz_solid::XYZSolid;
use smallvec::SmallVec;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::ops::Range;
use std::sync::Arc;

/// A rectangular solid bounded by six planes at the minimum and maximum
/// X, Y and Z coordinates. Its footprint is the part of the planet's surface
/// lying between the three pairs of planes.
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug)]
pub struct StandardXYZSolid {
  base: BasePlanetObject,
  // Preserve the original six limits for serialization, even for the whole world.
  /// Minimum X coordinate.
  min_x: f64,
  /// Maximum X coordinate.
  max_x: f64,
  /// Minimum Y coordinate.
  min_y: f64,
  /// Maximum Y coordinate.
  max_y: f64,
  /// Minimum Z coordinate.
  min_z: f64,
  /// Maximum Z coordinate.
  max_z: f64,
  // Only the whole world has no bounding planes. An empty footprint still has six.
  planes: Option<Planes>,
}

#[derive(Clone, Debug)]
struct Planes {
  // Each plane faces the opposite limit on the same axis.
  /// Minimum X plane.
  min_x_plane: SidedPlane,
  /// Maximum X plane.
  max_x_plane: SidedPlane,
  /// Minimum Y plane.
  min_y_plane: SidedPlane,
  /// Maximum Y plane.
  max_y_plane: SidedPlane,
  /// Minimum Z plane.
  min_z_plane: SidedPlane,
  /// Maximum Z plane.
  max_z_plane: SidedPlane,
  // A face intersects the globe if it has a pairwise intersection or an
  // isolated sample from its own intersection with the planet.
  /// Whether the minimum X face meets the surface.
  min_x_plane_intersects: bool,
  /// Whether the maximum X face meets the surface.
  max_x_plane_intersects: bool,
  /// Whether the minimum Y face meets the surface.
  min_y_plane_intersects: bool,
  /// Whether the maximum Y face meets the surface.
  max_y_plane_intersects: bool,
  /// Whether the minimum Z face meets the surface.
  min_z_plane_intersects: bool,
  /// Whether the maximum Z face meets the surface.
  max_z_plane_intersects: bool,
  /// One or more samples on each component of the boundary, from pairwise
  /// intersections first and then from individual planes.
  edge_points: Vec<GeoPoint>,
  // Each face shares its notable points with its neighbors. The four adjacent
  // planes contribute at most two points each. Keep indices into edge_points.
  /// Indices of shared points on the minimum X face.
  notable_min_x_points: SmallVec<u8, 8>,
  /// Indices of shared points on the maximum X face.
  notable_max_x_points: SmallVec<u8, 8>,
  /// Indices of shared points on the minimum Y face.
  notable_min_y_points: SmallVec<u8, 8>,
  /// Indices of shared points on the maximum Y face.
  notable_max_y_points: SmallVec<u8, 8>,
  /// Indices of shared points on the minimum Z face.
  notable_min_z_points: SmallVec<u8, 8>,
  /// Indices of shared points on the maximum Z face.
  notable_max_z_points: SmallVec<u8, 8>,
}

impl StandardXYZSolid {
  /// Constructs the solid on `planet_model` from the coordinate intervals
  /// `min_x..=max_x`, `min_y..=max_y` and `min_z..=max_z`.
  ///
  /// # Errors
  ///
  /// Each upper limit must exceed its lower limit by at least
  /// [`Vector::MINIMUM_RESOLUTION`]. Plane construction and intersection
  /// errors are propagated in face order.
  pub fn new(
    planet_model: Arc<PlanetModel>,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    min_z: f64,
    max_z: f64,
  ) -> Result<Self> {
    let base = BasePlanetObject::new(planet_model);
    let planet_model = base.get_planet_model();
    // Check the three coordinate intervals in order.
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
    if max_z - min_z < Vector::MINIMUM_RESOLUTION {
      return Err(LuceneError::illegal_argument(
        "Z values in wrong order or identical",
      ));
    }
    let world_min_x = planet_model.get_minimum_x_value();
    let world_max_x = planet_model.get_maximum_x_value();
    let world_min_y = planet_model.get_minimum_y_value();
    let world_max_y = planet_model.get_maximum_y_value();
    let world_min_z = planet_model.get_minimum_z_value();
    let world_max_z = planet_model.get_maximum_z_value();
    // A solid enclosing the entire planet and one missing its surface both
    // lack boundary samples. Distinguish them using the planet's extrema.
    let is_whole_world = (min_x - world_min_x < -Vector::MINIMUM_RESOLUTION)
      && (max_x - world_max_x > Vector::MINIMUM_RESOLUTION)
      && (min_y - world_min_y < -Vector::MINIMUM_RESOLUTION)
      && (max_y - world_max_y > Vector::MINIMUM_RESOLUTION)
      && (min_z - world_min_z < -Vector::MINIMUM_RESOLUTION)
      && (max_z - world_max_z > Vector::MINIMUM_RESOLUTION);
    let planes = if is_whole_world {
      None
    } else {
      // Construct the planes
      let min_x_plane = SidedPlane::from_vector_xyz(max_x, 0.0, 0.0, &X_UNIT_VECTOR, -min_x)?;
      let max_x_plane = SidedPlane::from_vector_xyz(min_x, 0.0, 0.0, &X_UNIT_VECTOR, -max_x)?;
      let min_y_plane = SidedPlane::from_vector_xyz(0.0, max_y, 0.0, &Y_UNIT_VECTOR, -min_y)?;
      let max_y_plane = SidedPlane::from_vector_xyz(0.0, min_y, 0.0, &Y_UNIT_VECTOR, -max_y)?;
      let min_z_plane = SidedPlane::from_vector_xyz(0.0, 0.0, max_z, &Z_UNIT_VECTOR, -min_z)?;
      let max_z_plane = SidedPlane::from_vector_xyz(0.0, 0.0, min_z, &Z_UNIT_VECTOR, -max_z)?;

      // Each connected component needs a sample on the planet. Two components
      // can lie on opposite sides. Check all twelve pairs of adjacent planes
      // since each can meet the surface at zero, one or two points. This
      // typically requires twelve square roots.
      let min_x_min_y = min_x_plane
        .find_intersections(
          planet_model,
          &min_y_plane,
          &[&max_x_plane, &max_y_plane, &min_z_plane, &max_z_plane],
        )?
        .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
      let min_x_max_y = min_x_plane
        .find_intersections(
          planet_model,
          &max_y_plane,
          &[&max_x_plane, &min_y_plane, &min_z_plane, &max_z_plane],
        )?
        .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
      let min_x_min_z = min_x_plane
        .find_intersections(
          planet_model,
          &min_z_plane,
          &[&max_x_plane, &max_z_plane, &min_y_plane, &max_y_plane],
        )?
        .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
      let min_x_max_z = min_x_plane
        .find_intersections(
          planet_model,
          &max_z_plane,
          &[&max_x_plane, &min_z_plane, &min_y_plane, &max_y_plane],
        )?
        .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
      let max_x_min_y = max_x_plane
        .find_intersections(
          planet_model,
          &min_y_plane,
          &[&min_x_plane, &max_y_plane, &min_z_plane, &max_z_plane],
        )?
        .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
      let max_x_max_y = max_x_plane
        .find_intersections(
          planet_model,
          &max_y_plane,
          &[&min_x_plane, &min_y_plane, &min_z_plane, &max_z_plane],
        )?
        .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
      let max_x_min_z = max_x_plane
        .find_intersections(
          planet_model,
          &min_z_plane,
          &[&min_x_plane, &max_z_plane, &min_y_plane, &max_y_plane],
        )?
        .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
      let max_x_max_z = max_x_plane
        .find_intersections(
          planet_model,
          &max_z_plane,
          &[&min_x_plane, &min_z_plane, &min_y_plane, &max_y_plane],
        )?
        .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
      let min_y_min_z = min_y_plane
        .find_intersections(
          planet_model,
          &min_z_plane,
          &[&max_y_plane, &max_z_plane, &min_x_plane, &max_x_plane],
        )?
        .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
      let min_y_max_z = min_y_plane
        .find_intersections(
          planet_model,
          &max_z_plane,
          &[&max_y_plane, &min_z_plane, &min_x_plane, &max_x_plane],
        )?
        .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
      let max_y_min_z = max_y_plane
        .find_intersections(
          planet_model,
          &min_z_plane,
          &[&min_y_plane, &max_z_plane, &min_x_plane, &max_x_plane],
        )?
        .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
      let max_y_max_z = max_y_plane
        .find_intersections(
          planet_model,
          &max_z_plane,
          &[&min_y_plane, &min_z_plane, &min_x_plane, &max_x_plane],
        )?
        .ok_or_else(|| LuceneError::illegal_state("Distinct coordinate planes cannot coincide"))?;
      // Use the final edge-point order to index the shared intersections.
      // Twelve pairs give at most 24 points, so every index fits in a byte.
      let intersections = [
        min_x_min_y,
        min_x_max_y,
        min_x_min_z,
        min_x_max_z,
        max_x_min_y,
        max_x_max_y,
        max_x_min_z,
        max_x_max_z,
        min_y_min_z,
        min_y_max_z,
        max_y_min_z,
        max_y_max_z,
      ];
      let mut offset = 0u8;
      let [
        min_x_min_y,
        min_x_max_y,
        min_x_min_z,
        min_x_max_z,
        max_x_min_y,
        max_x_max_y,
        max_x_min_z,
        max_x_max_z,
        min_y_min_z,
        min_y_max_z,
        max_y_min_z,
        max_y_max_z,
      ] = intersections.each_ref().map(|points| {
        let start = offset;
        offset += points.len() as u8;
        start..offset
      });
      let notable = |groups: [&Range<u8>; 4]| {
        groups
          .into_iter()
          .cloned()
          .flatten()
          .collect::<SmallVec<u8, 8>>()
      };
      let notable_min_x_points = notable([&min_x_min_y, &min_x_max_y, &min_x_min_z, &min_x_max_z]);
      let notable_max_x_points = notable([&max_x_min_y, &max_x_max_y, &max_x_min_z, &max_x_max_z]);
      let notable_min_y_points = notable([&min_x_min_y, &max_x_min_y, &min_y_min_z, &min_y_max_z]);
      let notable_max_y_points = notable([&min_x_max_y, &max_x_max_y, &max_y_min_z, &max_y_max_z]);
      let notable_min_z_points = notable([&min_x_min_z, &max_x_min_z, &min_y_min_z, &max_y_min_z]);
      let notable_max_z_points = notable([&min_x_max_z, &max_x_max_z, &min_y_max_z, &max_y_max_z]);

      // eprintln!("X samples {notable_min_x_points:?} {notable_max_x_points:?}");
      // eprintln!("Y samples {notable_min_y_points:?} {notable_max_y_points:?}");
      // eprintln!("Z samples {notable_min_z_points:?} {notable_max_z_points:?}");
      // A face may cut the planet in an ellipse that meets no other plane.
      // Each such boundary needs its own sample in addition to the pairwise
      // intersections. Check all eight corners to identify faces with all
      // four corners outside the planet.
      let min_x_min_y_min_z = planet_model.point_outside_xyz(min_x, min_y, min_z);
      let min_x_min_y_max_z = planet_model.point_outside_xyz(min_x, min_y, max_z);
      let min_x_max_y_min_z = planet_model.point_outside_xyz(min_x, max_y, min_z);
      let min_x_max_y_max_z = planet_model.point_outside_xyz(min_x, max_y, max_z);
      let max_x_min_y_min_z = planet_model.point_outside_xyz(max_x, min_y, min_z);
      let max_x_min_y_max_z = planet_model.point_outside_xyz(max_x, min_y, max_z);
      let max_x_max_y_min_z = planet_model.point_outside_xyz(max_x, max_y, min_z);
      let max_x_max_y_max_z = planet_model.point_outside_xyz(max_x, max_y, max_z);

      // eprintln!("Outside at min X: {min_x_min_y_min_z} {min_x_min_y_max_z} \
      //   {min_x_max_y_min_z} {min_x_max_y_max_z}");
      // eprintln!("Outside at max X: {max_x_min_y_min_z} {max_x_min_y_max_z} \
      //   {max_x_max_y_min_z} {max_x_max_y_max_z}");
      // A single face can meet the surface only within the planet's bounds
      // on that axis. The other two intervals must straddle the origin.
      let min_x_edges = if min_x - world_min_x >= -Vector::MINIMUM_RESOLUTION
        && min_x - world_max_x <= Vector::MINIMUM_RESOLUTION
        && min_y < 0.0
        && max_y > 0.0
        && min_z < 0.0
        && max_z > 0.0
        && min_x_min_y_min_z
        && min_x_min_y_max_z
        && min_x_max_y_min_z
        && min_x_max_y_max_z
      {
        // A perpendicular plane through the origin gives a sample, or None if they miss.
        // Sample the minX plane with the vertical plane containing the X axis.
        min_x_plane.get_sample_intersection_point(planet_model, &X_VERTICAL_PLANE)?
      } else {
        None
      };
      let max_x_edges = if max_x - world_min_x >= -Vector::MINIMUM_RESOLUTION
        && max_x - world_max_x <= Vector::MINIMUM_RESOLUTION
        && min_y < 0.0
        && max_y > 0.0
        && min_z < 0.0
        && max_z > 0.0
        && max_x_min_y_min_z
        && max_x_min_y_max_z
        && max_x_max_y_min_z
        && max_x_max_y_max_z
      {
        // Sample the maxX plane with the vertical plane containing the X axis.
        max_x_plane.get_sample_intersection_point(planet_model, &X_VERTICAL_PLANE)?
      } else {
        None
      };
      let min_y_edges = if min_y - world_min_y >= -Vector::MINIMUM_RESOLUTION
        && min_y - world_max_y <= Vector::MINIMUM_RESOLUTION
        && min_x < 0.0
        && max_x > 0.0
        && min_z < 0.0
        && max_z > 0.0
        && min_x_min_y_min_z
        && min_x_min_y_max_z
        && max_x_min_y_min_z
        && max_x_min_y_max_z
      {
        // Sample the minY plane with the vertical plane containing the Y axis.
        min_y_plane.get_sample_intersection_point(planet_model, &Y_VERTICAL_PLANE)?
      } else {
        None
      };
      let max_y_edges = if max_y - world_min_y >= -Vector::MINIMUM_RESOLUTION
        && max_y - world_max_y <= Vector::MINIMUM_RESOLUTION
        && min_x < 0.0
        && max_x > 0.0
        && min_z < 0.0
        && max_z > 0.0
        && min_x_max_y_min_z
        && min_x_max_y_max_z
        && max_x_max_y_min_z
        && max_x_max_y_max_z
      {
        // Sample the maxY plane with the vertical plane containing the Y axis.
        max_y_plane.get_sample_intersection_point(planet_model, &Y_VERTICAL_PLANE)?
      } else {
        None
      };
      let min_z_edges = if min_z - world_min_z >= -Vector::MINIMUM_RESOLUTION
        && min_z - world_max_z <= Vector::MINIMUM_RESOLUTION
        && min_x < 0.0
        && max_x > 0.0
        && min_y < 0.0
        && max_y > 0.0
        && min_x_min_y_min_z
        && min_x_max_y_min_z
        && max_x_min_y_min_z
        && max_x_max_y_min_z
      {
        // Sample the minZ plane with the vertical plane containing the X axis.
        min_z_plane.get_sample_intersection_point(planet_model, &X_VERTICAL_PLANE)?
      } else {
        None
      };
      let max_z_edges = if max_z - world_min_z >= -Vector::MINIMUM_RESOLUTION
        && max_z - world_max_z <= Vector::MINIMUM_RESOLUTION
        && min_x < 0.0
        && max_x > 0.0
        && min_y < 0.0
        && max_y > 0.0
        && min_x_min_y_max_z
        && min_x_max_y_max_z
        && max_x_min_y_max_z
        && max_x_max_y_max_z
      {
        // Any vertical orientation through the origin works for a horizontal face.
        // Sample the maxZ plane with the vertical plane containing the X axis.
        max_z_plane.get_sample_intersection_point(planet_model, &X_VERTICAL_PLANE)?
      } else {
        None
      };
      let min_x_plane_intersects = !notable_min_x_points.is_empty() || min_x_edges.is_some();
      let max_x_plane_intersects = !notable_max_x_points.is_empty() || max_x_edges.is_some();
      let min_y_plane_intersects = !notable_min_y_points.is_empty() || min_y_edges.is_some();
      let max_y_plane_intersects = !notable_max_y_points.is_empty() || max_y_edges.is_some();
      let min_z_plane_intersects = !notable_min_z_points.is_empty() || min_z_edges.is_some();
      let max_z_plane_intersects = !notable_max_z_points.is_empty() || max_z_edges.is_some();

      // eprintln!("X edges {min_x_edges:?} {max_x_edges:?}");
      // eprintln!("Y edges {min_y_edges:?} {max_y_edges:?}");
      // eprintln!("Z edges {min_z_edges:?} {max_z_edges:?}");
      // The complete set of samples need not be minimal. Preserve the order
      // of all pairwise intersections, followed by the single-plane samples.
      let mut edge_points = glue_together(intersections);
      edge_points.extend(
        [
          min_x_edges,
          max_x_edges,
          min_y_edges,
          max_y_edges,
          min_z_edges,
          max_z_edges,
        ]
        .into_iter()
        .flatten(),
      );
      Some(Planes {
        min_x_plane,
        max_x_plane,
        min_y_plane,
        max_y_plane,
        min_z_plane,
        max_z_plane,
        min_x_plane_intersects,
        max_x_plane_intersects,
        min_y_plane_intersects,
        max_y_plane_intersects,
        min_z_plane_intersects,
        max_z_plane_intersects,
        edge_points,
        notable_min_x_points,
        notable_max_x_points,
        notable_min_y_points,
        notable_max_y_points,
        notable_min_z_points,
        notable_max_z_points,
      })
    };
    Ok(Self {
      base,
      min_x,
      max_x,
      min_y,
      max_y,
      min_z,
      max_z,
      planes,
    })
  }

  /// Reads all six limits from `input` before constructing the solid on `planet_model`.
  pub fn read<R: Read + ?Sized>(planet_model: Arc<PlanetModel>, input: &mut R) -> Result<Self> {
    Self::new(
      planet_model,
      read_double(input)?,
      read_double(input)?,
      read_double(input)?,
      read_double(input)?,
      read_double(input)?,
      read_double(input)?,
    )
  }
}

impl SerializableObject for StandardXYZSolid {
  /// Writes the minimum and maximum coordinates for each axis in turn.
  fn write<W: Write + ?Sized>(&self, out: &mut W) -> Result<()> {
    write_double(out, self.min_x)?;
    write_double(out, self.max_x)?;
    write_double(out, self.min_y)?;
    write_double(out, self.max_y)?;
    write_double(out, self.min_z)?;
    write_double(out, self.max_z)
  }
}

impl PlanetObject for StandardXYZSolid {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl XYZSolid for StandardXYZSolid {}

impl BaseXYZSolid for StandardXYZSolid {
  /// Returns all boundary samples. The whole world has no boundary.
  fn get_edge_points(&self) -> &[GeoPoint] {
    self
      .planes
      .as_ref()
      .map_or(EMPTY_POINTS, |p| p.edge_points.as_slice())
  }
}

impl Membership for StandardXYZSolid {
  /// Checks the six bounding half-spaces, stopping at the first failed test.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    let Some(planes) = &self.planes else {
      return Ok(true);
    };
    Ok(
      planes.min_x_plane.is_within(x, y, z)?
        && planes.max_x_plane.is_within(x, y, z)?
        && planes.min_y_plane.is_within(x, y, z)?
        && planes.max_y_plane.is_within(x, y, z)?
        && planes.min_z_plane.is_within(x, y, z)?
        && planes.max_z_plane.is_within(x, y, z)?,
    )
  }
}

impl GeoArea for StandardXYZSolid {
  /// Compares both sets of edge points, then checks the faces that touch
  /// the planet before deciding containment or disjointness.
  fn get_relationship<S: GeoShape>(&self, path: &S) -> Result<i32> {
    let Some(planes) = &self.planes else {
      if !path.get_edge_points().is_empty() {
        return Ok(WITHIN);
      }
      return Ok(OVERLAPS);
    };
    // for point in self.get_edge_points() {
    //   eprintln!("Edge point {point}, in shape? {}", path.is_within_vector(point)?);
    // }
    // for point in path.get_edge_points().iter() {
    //   let values = [
    //     planes.min_x_plane.evaluate(point), planes.max_x_plane.evaluate(point),
    //     planes.min_y_plane.evaluate(point), planes.max_y_plane.evaluate(point),
    //     planes.min_z_plane.evaluate(point), planes.max_z_plane.evaluate(point),
    //   ];
    //   eprintln!("Shape point {point}, in solid? {}, planes={values:?}",
    //     self.is_within_vector(point)?);
    // }
    // eprintln!("{self} relationship with shape {:p}", path);
    let inside_rectangle = base_xyz_solid::is_shape_inside_area(self, path)?;
    if inside_rectangle == SOME_INSIDE {
      // eprintln!("Some shape points inside the solid");
      return Ok(OVERLAPS);
    }
    // Check the reverse containment using the solid's own samples.
    let inside_shape = base_xyz_solid::is_area_inside_shape(self, path)?;
    if inside_shape == SOME_INSIDE {
      // eprintln!("Some solid points inside the shape");
      return Ok(OVERLAPS);
    }
    if inside_rectangle == ALL_INSIDE && inside_shape == ALL_INSIDE {
      // eprintln!("All samples inside each other");
      return Ok(OVERLAPS);
    }
    // Only gather references to a face's shared points when testing that face.
    let notable = |indices: &[u8]| {
      indices
        .iter()
        .map(|&i| &planes.edge_points[usize::from(i)])
        .collect::<SmallVec<&GeoPoint, 8>>()
    };
    if (planes.min_x_plane_intersects
      && path.intersects(
        &planes.min_x_plane,
        &notable(&planes.notable_min_x_points),
        &[
          &planes.max_x_plane,
          &planes.min_y_plane,
          &planes.max_y_plane,
          &planes.min_z_plane,
          &planes.max_z_plane,
        ],
      )?)
      || (planes.max_x_plane_intersects
        && path.intersects(
          &planes.max_x_plane,
          &notable(&planes.notable_max_x_points),
          &[
            &planes.min_x_plane,
            &planes.min_y_plane,
            &planes.max_y_plane,
            &planes.min_z_plane,
            &planes.max_z_plane,
          ],
        )?)
      || (planes.min_y_plane_intersects
        && path.intersects(
          &planes.min_y_plane,
          &notable(&planes.notable_min_y_points),
          &[
            &planes.max_y_plane,
            &planes.min_x_plane,
            &planes.max_x_plane,
            &planes.min_z_plane,
            &planes.max_z_plane,
          ],
        )?)
      || (planes.max_y_plane_intersects
        && path.intersects(
          &planes.max_y_plane,
          &notable(&planes.notable_max_y_points),
          &[
            &planes.min_y_plane,
            &planes.min_x_plane,
            &planes.max_x_plane,
            &planes.min_z_plane,
            &planes.max_z_plane,
          ],
        )?)
      || (planes.min_z_plane_intersects
        && path.intersects(
          &planes.min_z_plane,
          &notable(&planes.notable_min_z_points),
          &[
            &planes.max_z_plane,
            &planes.min_x_plane,
            &planes.max_x_plane,
            &planes.min_y_plane,
            &planes.max_y_plane,
          ],
        )?)
      || (planes.max_z_plane_intersects
        && path.intersects(
          &planes.max_z_plane,
          &notable(&planes.notable_max_z_points),
          &[
            &planes.min_z_plane,
            &planes.min_x_plane,
            &planes.max_x_plane,
            &planes.min_y_plane,
            &planes.max_y_plane,
          ],
        )?)
    {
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

impl PartialEq for StandardXYZSolid {
  fn eq(&self, other: &Self) -> bool {
    if !base_xyz_solid::equals(self, other) || other.planes.is_none() != self.planes.is_none() {
      return false;
    }
    if let (Some(planes), Some(other)) = (&self.planes, &other.planes) {
      return other.min_x_plane == planes.min_x_plane
        && other.max_x_plane == planes.max_x_plane
        && other.min_y_plane == planes.min_y_plane
        && other.max_y_plane == planes.max_y_plane
        && other.min_z_plane == planes.min_z_plane
        && other.max_z_plane == planes.max_z_plane;
    }
    true
  }
}

impl StandardXYZSolid {
  /// Combines the model, the whole-world flag and the six planes in axis order.
  pub fn hash_code(&self) -> i32 {
    let mut result = base_xyz_solid::hash_code(self);
    result = result
      .wrapping_mul(31)
      .wrapping_add(i32::from(self.planes.is_none()));
    if let Some(planes) = &self.planes {
      result = result
        .wrapping_mul(31)
        .wrapping_add(planes.min_x_plane.hash_code());
      result = result
        .wrapping_mul(31)
        .wrapping_add(planes.max_x_plane.hash_code());
      result = result
        .wrapping_mul(31)
        .wrapping_add(planes.min_y_plane.hash_code());
      result = result
        .wrapping_mul(31)
        .wrapping_add(planes.max_y_plane.hash_code());
      result = result
        .wrapping_mul(31)
        .wrapping_add(planes.min_z_plane.hash_code());
      result = result
        .wrapping_mul(31)
        .wrapping_add(planes.max_z_plane.hash_code());
    }
    result
  }
}

impl Hash for StandardXYZSolid {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.planes.is_none().hash(state);
    if let Some(planes) = &self.planes {
      planes.min_x_plane.hash(state);
      planes.max_x_plane.hash(state);
      planes.min_y_plane.hash(state);
      planes.max_y_plane.hash(state);
      planes.min_z_plane.hash(state);
      planes.max_z_plane.hash(state);
    }
  }
}

impl Display for StandardXYZSolid {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "StandardXYZSolid: {{planetmodel={}, isWholeWorld={}",
      self.base.planet_model,
      self.planes.is_none()
    )?;
    if let Some(planes) = &self.planes {
      write!(
        f,
        ", minXplane={}, maxXplane={}, minYplane={}, maxYplane={}, minZplane={}, maxZplane={}",
        planes.min_x_plane,
        planes.max_x_plane,
        planes.min_y_plane,
        planes.max_y_plane,
        planes.min_z_plane,
        planes.max_z_plane
      )?;
    } else {
      f.write_str(", minXplane=null, maxXplane=null, minYplane=null, maxYplane=null, minZplane=null, maxZplane=null")?;
    }
    f.write_str("}")
  }
}
