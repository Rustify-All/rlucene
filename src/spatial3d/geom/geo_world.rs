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
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::bounds::Bounds;
use crate::spatial3d::geom::distance_style::DistanceStyle;
use crate::spatial3d::geom::geo_area::{GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_area_shape::GeoAreaShape;
use crate::spatial3d::geom::geo_base_area_shape::GeoBaseAreaShape;
use crate::spatial3d::geom::geo_base_bbox::GeoBaseBBox;
use crate::spatial3d::geom::geo_base_bounds::{self, GeoBaseBounds};
use crate::spatial3d::geom::geo_base_membership_shape::{self, GeoBaseMembershipShape};
use crate::spatial3d::geom::geo_base_shape::GeoBaseShape;
use crate::spatial3d::geom::geo_bbox::GeoBBox;
use crate::spatial3d::geom::geo_bounds::GeoBounds;
use crate::spatial3d::geom::geo_membership_shape::GeoMembershipShape;
use crate::spatial3d::geom::geo_outside_distance::GeoOutsideDistance;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::geo_sizeable::GeoSizeable;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::planet_object::PlanetObject;
use crate::spatial3d::geom::serializable_object::SerializableObject;
use std::borrow::Cow;
use std::f64::consts::PI;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::sync::Arc;

/// Bounding box including the entire world.
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug)]
pub struct GeoWorld {
  base: BasePlanetObject,
  /// An arbitrary point on the equator used as the center.
  origin_point: GeoPoint,
}

impl GeoWorld {
  /// The whole world has no boundary points.
  const EDGE_POINTS: &'static [GeoPoint] = &[];

  /// Constructs the whole surface of the given planet.
  pub fn new(planet_model: Arc<PlanetModel>) -> Self {
    let base = BasePlanetObject::new(planet_model);
    let origin_point = GeoPoint::from_magnitude(base.planet_model.xy_scaling, 1.0, 0.0, 0.0);
    Self { base, origin_point }
  }

  /// Reconstructs the whole surface of `planet_model` without consuming any bytes.
  pub fn read<R: Read + ?Sized>(
    planet_model: Arc<PlanetModel>,
    _input_stream: &mut R,
  ) -> Result<Self> {
    Ok(Self::new(planet_model))
  }
}

impl PlanetObject for GeoWorld {
  fn get_planet_model(&self) -> &Arc<PlanetModel> {
    self.base.get_planet_model()
  }
}

impl GeoBounds for GeoWorld {}
impl GeoBaseBounds for GeoWorld {}
impl GeoBaseShape for GeoWorld {}
impl GeoMembershipShape for GeoWorld {}
impl GeoBaseAreaShape for GeoWorld {}
impl GeoBaseBBox for GeoWorld {}

impl SerializableObject for GeoWorld {
  fn write<W: Write + ?Sized>(&self, _output_stream: &mut W) -> Result<()> {
    // Nothing needed
    Ok(())
  }
}

impl GeoBBox for GeoWorld {
  type Expanded = Self;

  /// Expanding the entire surface leaves its extent unchanged.
  fn expand(&self, _angle: f64) -> Result<Self::Expanded> {
    Ok(self.clone())
  }
}

impl GeoSizeable for GeoWorld {
  type Center = GeoPoint;

  /// The antipode is half a turn from the chosen center.
  fn get_radius(&self) -> f64 {
    PI
  }

  fn get_center(&self) -> &Self::Center {
    // Totally arbitrary.
    &self.origin_point
  }
}

impl Membership for GeoWorld {
  fn is_within(&self, _x: f64, _y: f64, _z: f64) -> Result<bool> {
    Ok(true)
  }
}

impl GeoShape for GeoWorld {
  /// There is no edge against which a plane or a shape can intersect.
  fn get_edge_points(&self) -> Cow<'_, [GeoPoint]> {
    Cow::Borrowed(Self::EDGE_POINTS)
  }

  fn intersects<P: AsRef<GeoPoint>, M: Membership + ?Sized>(
    &self,
    _p: &Plane,
    _notable_points: &[P],
    _bounds: &[&M],
  ) -> Result<bool> {
    Ok(false)
  }
}

impl GeoAreaShape for GeoWorld {
  fn intersects_shape<S: GeoShape>(&self, _geo_shape: &S) -> Result<bool> {
    Ok(false)
  }
}

impl Bounded for GeoWorld {
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()> {
    // The poles already remove all latitude and longitude limits.
    geo_base_bounds::get_bounds(self, bounds)
  }
}

impl GeoArea for GeoWorld {
  /// Shapes with edges are inside the world. Two edgeless worlds overlap.
  fn get_relationship<S: GeoShape>(&self, path: &S) -> Result<i32> {
    if !path.get_edge_points().is_empty() {
      // Path is always within the world.
      return Ok(WITHIN);
    }
    Ok(OVERLAPS)
  }
}

impl GeoOutsideDistance for GeoWorld {
  fn compute_outside_distance<D: DistanceStyle>(
    &self,
    distance_style: &D,
    point: &GeoPoint,
  ) -> Result<f64> {
    geo_base_membership_shape::compute_outside_distance(self, distance_style, point)
  }

  fn compute_outside_distance_xyz<D: DistanceStyle>(
    &self,
    distance_style: &D,
    x: f64,
    y: f64,
    z: f64,
  ) -> Result<f64> {
    geo_base_membership_shape::compute_outside_distance_xyz(self, distance_style, x, y, z)
  }
}

impl GeoBaseMembershipShape for GeoWorld {
  fn outside_distance<D: DistanceStyle>(
    &self,
    _distance_style: &D,
    _x: f64,
    _y: f64,
    _z: f64,
  ) -> Result<f64> {
    Ok(0.0)
  }
}

impl PartialEq for GeoWorld {
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base
  }
}

impl GeoWorld {
  /// The planet model alone determines which world this is.
  pub fn hash_code(&self) -> i32 {
    self.base.hash_code()
  }
}

impl Hash for GeoWorld {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
  }
}

impl Display for GeoWorld {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "GeoWorld: {{planetmodel={}}}", self.base.planet_model)
  }
}
