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
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_area_factory::GeoAreaFactory;
use crate::spatial3d::geom::geo_bbox_factory::GeoBBoxFactory;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_standard_circle::GeoStandardCircle;
use crate::spatial3d::geom::geo_world::GeoWorld;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::{SPHERE, WGS84};
use crate::spatial3d::geom::standard_xyz_solid::StandardXYZSolid;
use crate::spatial3d::geom::xyz_bounds::XYZBounds;
use crate::spatial3d::geom::xyz_solid_factory::XYZSolidFactory;
use std::f64::consts::PI;
use std::sync::Arc;

/// Test how the intersection of a Cartesian solid and the planet's surface relates to other shapes.
#[allow(dead_code)] // for quick search
struct TestXYZSolid;

/// Compare solids covering the entire surface, half of it and none of it.
#[test]
fn test_non_degenerate_relationships() -> Result<()> {
  // A solid larger than the world.
  let mut s = StandardXYZSolid::new(Arc::clone(&SPHERE), -2.0, 2.0, -2.0, 2.0, -2.0, 2.0)?;
  // Every shape other than the whole world should be within.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(WITHIN, s.get_relationship(&shape)?);
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  // A solid larger than the planet covers the entire surface and overlaps the world.
  assert_eq!(OVERLAPS, s.get_relationship(&shape)?);

  // The solid covers just one side of the world.
  s = StandardXYZSolid::new(Arc::clone(&SPHERE), -2.0, 0.0, -2.0, 2.0, -2.0, 2.0)?;
  // A circle on the opposite side should be disjoint.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(DISJOINT, s.get_relationship(&shape)?);
  // A circle on the covered side should be within.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, PI, 0.1)?;
  assert_eq!(WITHIN, s.get_relationship(&shape)?);
  // A circle across the boundary should overlap.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, PI * 0.5, 0.1)?;
  assert_eq!(OVERLAPS, s.get_relationship(&shape)?);

  // GeoWorld should contain this half of the planet.
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  assert_eq!(CONTAINS, s.get_relationship(&shape)?);

  // A solid entirely inside the sphere misses the surface.
  s = StandardXYZSolid::new(Arc::clone(&SPHERE), -0.1, 0.1, -0.1, 0.1, -0.1, 0.1)?;
  // All shapes should be disjoint.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(DISJOINT, s.get_relationship(&shape)?);
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  assert_eq!(DISJOINT, s.get_relationship(&shape)?);
  Ok(())
}

/// Compare points, line segments and planar sections of the sphere with surface shapes.
#[test]
fn test_degenerate_relationships() -> Result<()> {
  // First ask the factory for a non-degenerate solid.
  let mut solid =
    GeoAreaFactory::make_geo_area_xyz(Arc::clone(&SPHERE), -2.0, 2.0, -2.0, 2.0, -2.0, 2.0)?;
  // Every shape other than the whole world should be within.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(WITHIN, solid.get_relationship(&shape)?);
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  // A solid larger than the planet covers the entire surface and overlaps the world.
  assert_eq!(OVERLAPS, solid.get_relationship(&shape)?);

  // The degenerate point lies inside the sphere.
  solid = GeoAreaFactory::make_geo_area_xyz(Arc::clone(&SPHERE), 0.0, 0.0, 0.0, 0.0, 0.0, 0.0)?;
  // Without any points on the surface the solid is disjoint from every shape.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);

  // The degenerate point lies on the sphere.
  solid = GeoAreaFactory::make_geo_area_xyz(Arc::clone(&SPHERE), 1.0, 1.0, 0.0, 0.0, 0.0, 0.0)?;
  // A shape touching this single point contains the solid.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(CONTAINS, solid.get_relationship(&shape)?);
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  assert_eq!(CONTAINS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, PI, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);

  // The line with fixed X and Y misses the sphere.
  solid = GeoAreaFactory::make_geo_area_xyz(Arc::clone(&SPHERE), 0.0, 0.0, 0.0, 0.0, -0.1, 0.1)?;
  // Without any points on the surface the solid is disjoint from every shape.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);

  // The line with fixed X and Y meets the sphere at one point.
  solid = GeoAreaFactory::make_geo_area_xyz(Arc::clone(&SPHERE), 0.0, 0.0, 0.0, 0.0, -0.1, 1.1)?;
  // A shape touching this single point contains the solid.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  assert_eq!(CONTAINS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), PI * 0.5, 0.0, 0.1)?;
  assert_eq!(CONTAINS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), -PI * 0.5, 0.0, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);

  // The line with fixed X and Y meets the sphere at two points.
  solid = GeoAreaFactory::make_geo_area_xyz(Arc::clone(&SPHERE), 0.0, 0.0, 0.0, 0.0, -1.1, 1.1)?;
  // Covering both points gives containment. Covering only one gives overlap.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  assert_eq!(CONTAINS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), PI * 0.5, 0.0, 0.1)?;
  assert_eq!(OVERLAPS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), -PI * 0.5, 0.0, 0.1)?;
  assert_eq!(OVERLAPS, solid.get_relationship(&shape)?);

  // The line with fixed X and Z misses the sphere.
  solid = GeoAreaFactory::make_geo_area_xyz(Arc::clone(&SPHERE), 0.0, 0.0, -0.1, 0.1, 0.0, 0.0)?;
  // Without any points on the surface the solid is disjoint from every shape.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);

  // The line with fixed X and Z meets the sphere at one point.
  solid = GeoAreaFactory::make_geo_area_xyz(Arc::clone(&SPHERE), 0.0, 0.0, -0.1, 1.1, 0.0, 0.0)?;
  // A shape touching this single point contains the solid.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  assert_eq!(CONTAINS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, PI * 0.5, 0.1)?;
  assert_eq!(CONTAINS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, -PI * 0.5, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);

  // The line with fixed X and Z meets the sphere at two points.
  solid = GeoAreaFactory::make_geo_area_xyz(Arc::clone(&SPHERE), 0.0, 0.0, -1.1, 1.1, 0.0, 0.0)?;
  // Covering both points gives containment. Covering only one gives overlap.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  assert_eq!(CONTAINS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, PI * 0.5, 0.1)?;
  assert_eq!(OVERLAPS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, -PI * 0.5, 0.1)?;
  assert_eq!(OVERLAPS, solid.get_relationship(&shape)?);

  // The case with fixed Y and Z has no fixture yet.

  // This bounded region at X = 0 lies inside the sphere.
  solid = GeoAreaFactory::make_geo_area_xyz(Arc::clone(&SPHERE), 0.0, 0.0, -0.1, 0.1, -0.1, 0.1)?;
  // Without any points on the surface the solid is disjoint from every shape.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);

  // The second bounded region at X = 0 also misses the sphere.
  solid = GeoAreaFactory::make_geo_area_xyz(Arc::clone(&SPHERE), 0.0, 0.0, -0.1, 0.1, 1.1, 1.2)?;
  // Without any points on the surface the solid is disjoint from every shape.
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);

  // The plane X = 0 intersects the sphere in a complete circle.
  solid = GeoAreaFactory::make_geo_area_xyz(Arc::clone(&SPHERE), 0.0, 0.0, -1.1, 1.1, -1.1, 1.1)?;
  // Compare the circle with the world and circles on its boundary.
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  assert_eq!(CONTAINS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, PI, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, PI * 0.5, 0.1)?;
  assert_eq!(OVERLAPS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, -PI * 0.5, 0.1)?;
  assert_eq!(OVERLAPS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), PI * 0.5, 0.0, 0.1)?;
  assert_eq!(OVERLAPS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), -PI * 0.5, 0.0, 0.1)?;
  assert_eq!(OVERLAPS, solid.get_relationship(&shape)?);

  // Restricting Y to nonnegative values leaves a half-circle in the plane X = 0.
  solid = GeoAreaFactory::make_geo_area_xyz(Arc::clone(&SPHERE), 0.0, 0.0, 0.0, 1.1, -1.1, 1.1)?;
  // The cut excludes the circle on the negative Y side.
  let shape = GeoWorld::new(Arc::clone(&SPHERE));
  assert_eq!(CONTAINS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, PI, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, PI * 0.5, 0.1)?;
  assert_eq!(OVERLAPS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), 0.0, -PI * 0.5, 0.1)?;
  assert_eq!(DISJOINT, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), PI * 0.5, 0.0, 0.1)?;
  assert_eq!(OVERLAPS, solid.get_relationship(&shape)?);
  let shape = GeoStandardCircle::new(Arc::clone(&SPHERE), -PI * 0.5, 0.0, 0.1)?;
  assert_eq!(OVERLAPS, solid.get_relationship(&shape)?);

  // Degenerate Y remains to be covered.
  // Degenerate Z remains to be covered.
  Ok(())
}

/// A narrow polar rectangle must fit inside the solid built from its bounds.
#[test]
fn test_lucene_8457() -> Result<()> {
  let shape = GeoBBoxFactory::make_geo_bbox(
    Arc::clone(&WGS84),
    PI,
    1.2487354264870392,
    0.0,
    3.5181789305199657E-12,
  )?;
  // println!("shape = {shape}");
  let mut bounds = XYZBounds::new();
  shape.get_bounds(&mut bounds)?;
  let solid = XYZSolidFactory::make_xyz_solid_from_bounds(Arc::clone(&WGS84), &bounds)?;
  // println!("solid = {solid}");

  let point = GeoPoint::new(&WGS84, 1.4812439919751819, -PI)?;
  // println!("point = {point}");
  // A point within the shape must also lie inside its bounding solid.
  if shape.is_within_vector(&point)? {
    assert!(solid.is_within_vector(&point)?);
  }
  Ok(())
}
