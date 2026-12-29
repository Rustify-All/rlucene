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
use crate::core::util::number::format_java_float;
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::bounds::Bounds;
use crate::spatial3d::geom::distance_style::DistanceStyle;
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, GeoArea};
use crate::spatial3d::geom::geo_area_shape::GeoAreaShape;
use crate::spatial3d::geom::geo_bbox::{GeoBBox, GeoBBoxEnum};
use crate::spatial3d::geom::geo_bbox_factory::GeoBBoxFactory;
use crate::spatial3d::geom::geo_bounds::GeoBounds;
use crate::spatial3d::geom::geo_circle::GeoCircle;
use crate::spatial3d::geom::geo_distance::GeoDistance;
use crate::spatial3d::geom::geo_distance_shape::GeoDistanceShape;
use crate::spatial3d::geom::geo_membership_shape::GeoMembershipShape;
use crate::spatial3d::geom::geo_outside_distance::GeoOutsideDistance;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_point_shape::GeoPointShape;
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::geo_sizeable::GeoSizeable;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::planet_object::PlanetObject;
use crate::spatial3d::geom::serializable_object::SerializableObject;
use crate::spatial3d::geom::vector::{Vector, VectorBase};
use std::borrow::Cow;
use std::f64::consts::PI;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::ops::Deref;
use std::sync::Arc;

/// A single point used as a degenerate bounding box or circle.
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug)]
pub struct GeoDegeneratePoint {
  /// The only edge point is the point itself.
  point: GeoPoint,
  /// The planet model stored alongside the point.
  planet_model: Arc<PlanetModel>,
}

impl Deref for GeoDegeneratePoint {
  type Target = GeoPoint;

  fn deref(&self) -> &Self::Target {
    &self.point
  }
}

impl AsRef<GeoPoint> for GeoDegeneratePoint {
  fn as_ref(&self) -> &GeoPoint {
    &self.point
  }
}

impl VectorBase for GeoDegeneratePoint {
  fn vector(&self) -> &Vector {
    self.point.vector()
  }

  fn magnitude(&self) -> f64 {
    self.point.magnitude()
  }
}

impl GeoDegeneratePoint {
  /// Constructs a point at the given latitude and longitude in radians.
  pub fn new(planet_model: Arc<PlanetModel>, lat: f64, lon: f64) -> Result<Self> {
    let point = GeoPoint::new(&planet_model, lat, lon)?;
    Ok(Self {
      point,
      planet_model,
    })
  }

  /// Reads the point's angles and coordinates using the supplied planet model.
  pub fn read<R: Read + ?Sized>(
    planet_model: Arc<PlanetModel>,
    input_stream: &mut R,
  ) -> Result<Self> {
    let point = GeoPoint::read_with_planet_model(&planet_model, input_stream)?;
    Ok(Self {
      point,
      planet_model,
    })
  }
}

impl PlanetObject for GeoDegeneratePoint {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    &self.planet_model
  }
}

impl SerializableObject for GeoDegeneratePoint {
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    self.point.write(output_stream)
  }
}

impl GeoBounds for GeoDegeneratePoint {}
impl GeoMembershipShape for GeoDegeneratePoint {}
impl GeoCircle for GeoDegeneratePoint {}
impl GeoPointShape for GeoDegeneratePoint {}

impl GeoBBox for GeoDegeneratePoint {
  type Expanded = GeoBBoxEnum;

  /// Expand the latitude and longitude equally on either side of the point.
  fn expand(&self, angle: f64) -> Result<Self::Expanded> {
    let new_top_lat = self.stored_latitude() + angle;
    let new_bottom_lat = self.stored_latitude() - angle;
    let new_left_lon = self.stored_longitude() - angle;
    let new_right_lon = self.stored_longitude() + angle;
    GeoBBoxFactory::make_geo_bbox(
      self.planet_model.clone(),
      new_top_lat,
      new_bottom_lat,
      new_left_lon,
      new_right_lon,
    )
  }
}

impl GeoShape for GeoDegeneratePoint {
  /// Borrow this point as the complete boundary without copying its coordinates.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Cow::Borrowed(std::slice::from_ref(&self.point))
  }

  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    plane: &Plane,
    _notable_points: &[P],
    bounds: &[&M],
  ) -> Result<bool> {
    // If not on the plane, no intersection
    if !plane.evaluate_is_zero(self) {
      return Ok(false);
    }
    for m in bounds {
      if !m.is_within_vector(self)? {
        return Ok(false);
      }
    }
    Ok(true)
  }
}

impl GeoAreaShape for GeoDegeneratePoint {
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool> {
    // For a single point the intersection contract allows a containment test. Ask whether the
    // other shape contains this point.
    geo_shape.is_within_vector(self)
  }
}

impl Bounded for GeoDegeneratePoint {
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    bounds.add_point(self);
    Ok(())
  }
}

impl GeoOutsideDistance for GeoDegeneratePoint {
  /// Measure from the point directly, even for a location within the identity tolerance.
  fn compute_outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    Ok(distance_style.compute_distance(self, point))
  }

  fn compute_outside_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    Ok(distance_style.compute_distance_xyz(self, x, y, z))
  }
}

impl PartialEq for GeoDegeneratePoint {
  fn eq(&self, other: &Self) -> bool {
    self.point == other.point
      && other.stored_latitude() == self.stored_latitude()
      && other.stored_longitude() == self.stored_longitude()
  }
}

impl Hash for GeoDegeneratePoint {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.point.hash(state);
  }
}

impl Display for GeoDegeneratePoint {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "GeoDegeneratePoint: {{planetmodel={}, lat={}({}), lon={}({})}}",
      self.planet_model,
      format_java_float(self.stored_latitude()),
      format_java_float(self.stored_latitude() * 180.0 / PI),
      format_java_float(self.stored_longitude()),
      format_java_float(self.stored_longitude() * 180.0 / PI)
    )
  }
}

impl Membership for GeoDegeneratePoint {
  fn is_within_vector(&self, point: &Vector) -> Result<bool> {
    self.is_within(point.x, point.y, point.z)
  }

  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool> {
    Ok(self.is_identical_xyz(x, y, z))
  }
}

impl GeoSizeable for GeoDegeneratePoint {
  type Center = Self;

  fn get_radius(&self) -> f64 {
    0.0
  }

  /// The point itself is the center of the zero-radius circle.
  fn get_center(&self) -> &Self::Center {
    self
  }
}

impl GeoArea for GeoDegeneratePoint {
  /// A shape containing this point contains the entire degenerate box.
  fn get_relationship<S: GeoShape>(&self, shape: &S) -> Result<i32> {
    if shape.is_within_vector(self)? {
      // eprintln!("Degenerate point {self} lies inside {shape:p}");
      return Ok(CONTAINS);
    }
    // eprintln!("Degenerate point {self} lies outside {shape:p}");
    Ok(DISJOINT)
  }
}

impl GeoDistance for GeoDegeneratePoint {
  /// The only finite distance inside this shape is zero.
  fn compute_distance_xyz<D: DistanceStyle>(
    &self,
    _distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    if self.is_within(x, y, z)? {
      return Ok(0.0);
    }
    Ok(f64::INFINITY)
  }
}

impl GeoDistanceShape for GeoDegeneratePoint {
  fn get_distance_bounds<B: Bounds, D: DistanceStyle>(
    &self,
    bounds: &mut B,
    _distance_style: &D,
    _distance_value: f64,
  ) -> Result<()> {
    self.get_bounds(bounds)
  }
}
