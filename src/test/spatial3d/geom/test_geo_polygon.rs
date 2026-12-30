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
use super::geo_3d_util::Geo3DUtil;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::geo_area::{DISJOINT, GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_area_factory::GeoAreaFactory;
use crate::spatial3d::geom::geo_area_shape::GeoAreaShape;
use crate::spatial3d::geom::geo_complex_polygon::GeoComplexPolygon;
use crate::spatial3d::geom::geo_composite_membership_shape::GeoCompositeMembershipShape;
use crate::spatial3d::geom::geo_composite_polygon::GeoCompositePolygon;
use crate::spatial3d::geom::geo_concave_polygon::GeoConcavePolygon;
use crate::spatial3d::geom::geo_convex_polygon::GeoConvexPolygon;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_polygon_factory::{GeoPolygonFactory, PolygonDescription};
use crate::spatial3d::geom::lat_lon_bounds::LatLonBounds;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::{PlanetModel, SPHERE, WGS84};
use crate::spatial3d::geom::sided_plane::SidedPlane;
use crate::spatial3d::geom::standard_objects::GeoPolygonEnum;
use crate::spatial3d::geom::xyz_bounds::XYZBounds;
use crate::spatial3d::geom::xyz_solid_factory::XYZSolidFactory;
use crate::test_framework::f64_equals;
use std::f64::consts::PI;
use std::sync::Arc;

/// Tests polygon tiling, point membership, intersections and bounds.
#[allow(dead_code)]
struct TestGeoPolygon;

/// Close but disjoint H3 cells must not intersect.
#[test]
fn test_h3_cells_wrong_intersection() -> Result<()> {
  let mut points1 = Vec::new();
  add_to_list(&mut points1, &SPHERE, -64.2102198418716, -39.14233318389477)?;
  add_to_list(
    &mut points1,
    &SPHERE,
    -64.21016450005413,
    -39.142267144439614,
  )?;
  add_to_list(&mut points1, &SPHERE, -64.21021077465937, -39.1421844504783)?;
  add_to_list(
    &mut points1,
    &SPHERE,
    -64.21031239098929,
    -39.142167795785085,
  )?;
  add_to_list(&mut points1, &SPHERE, -64.2103677330169, -39.14223383513698)?;
  add_to_list(
    &mut points1,
    &SPHERE,
    -64.21032145850448,
    -39.14231652928534,
  )?;
  let mut points2 = Vec::new();
  add_to_list(
    &mut points2,
    &SPHERE,
    -64.20991499254879,
    -39.14238314705201,
  )?;
  add_to_list(
    &mut points2,
    &SPHERE,
    -64.20985965132967,
    -39.14231710755475,
  )?;
  add_to_list(
    &mut points2,
    &SPHERE,
    -64.20990592624541,
    -39.142234413886875,
  )?;
  add_to_list(
    &mut points2,
    &SPHERE,
    -64.21000754228744,
    -39.142217759529174,
  )?;
  add_to_list(
    &mut points2,
    &SPHERE,
    -64.21006288371667,
    -39.14228379892317,
  )?;
  add_to_list(
    &mut points2,
    &SPHERE,
    -64.21001660889377,
    -39.14236649277811,
  )?;
  let polygon1 = GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points1)?.unwrap();
  let polygon2 = GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points2)?.unwrap();
  assert!(!polygon1.intersects_shape(&polygon2)?);
  Ok(())
}

/// Convert the longitude-first cell coordinates to latitude and longitude in radians.
fn add_to_list(
  points: &mut Vec<GeoPoint>,
  planet_model: &PlanetModel,
  lon: f64,
  lat: f64,
) -> Result<()> {
  points.push(GeoPoint::new(
    planet_model,
    Geo3DUtil::from_degrees(lat),
    Geo3DUtil::from_degrees(lon),
  )?);
  Ok(())
}

/// Filter duplicate points and coplanar runs, including runs across the closing edge.
#[test]
fn test_polygon_point_filtering() -> Result<()> {
  let point1 = GeoPoint::new(&WGS84, 1.0, 2.0)?;
  let point2 = GeoPoint::new(&WGS84, 0.5, 2.5)?;
  let point3 = GeoPoint::new(&WGS84, 0.0, 0.0)?;
  let point4 = GeoPoint::new(&WGS84, PI * 0.5, 0.0)?;
  let point5 = GeoPoint::new(&WGS84, 1.0, 0.0)?;
  {
    // Repeated point in the middle of the ring.
    let original_points = vec![
      point1.clone(),
      point2.clone(),
      point2.clone(),
      point3.clone(),
    ];
    let filtered_points = GeoPolygonFactory::filter_edges(
      &GeoPolygonFactory::filter_points(&original_points)?.unwrap(),
      0.0,
    )?
    .unwrap();
    assert_eq!(3, filtered_points.len());
    assert_eq!(point1, filtered_points[0]);
    assert_eq!(point2, filtered_points[1]);
    assert_eq!(point3, filtered_points[2]);
  }
  {
    // Repeated point across the closing edge.
    let original_points = vec![
      point2.clone(),
      point1.clone(),
      point3.clone(),
      point2.clone(),
    ];
    let filtered_points = GeoPolygonFactory::filter_edges(
      &GeoPolygonFactory::filter_points(&original_points)?.unwrap(),
      0.0,
    )?
    .unwrap();
    assert_eq!(3, filtered_points.len());
    assert_eq!(point2, filtered_points[0]);
    assert_eq!(point1, filtered_points[1]);
    assert_eq!(point3, filtered_points[2]);
  }
  {
    // Collapse a run of coplanar edges.
    let original_points = vec![
      point1.clone(),
      point3.clone(),
      point4.clone(),
      point5.clone(),
    ];
    let filtered_points = GeoPolygonFactory::filter_edges(
      &GeoPolygonFactory::filter_points(&original_points)?.unwrap(),
      0.0,
    )?
    .unwrap();
    assert_eq!(3, filtered_points.len());
    assert_eq!(point1, filtered_points[0]);
    assert_eq!(point3, filtered_points[1]);
    assert_eq!(point5, filtered_points[2]);
  }
  {
    // Collapse a coplanar run across the closing edge.
    let original_points = vec![
      point5.clone(),
      point1.clone(),
      point3.clone(),
      point4.clone(),
    ];
    let filtered_points = GeoPolygonFactory::filter_edges(
      &GeoPolygonFactory::filter_points(&original_points)?.unwrap(),
      0.0,
    )?
    .unwrap();
    assert_eq!(3, filtered_points.len());
    assert_eq!(point5, filtered_points[0]);
    assert_eq!(point1, filtered_points[1]);
    assert_eq!(point3, filtered_points[2]);
  }
  Ok(())
}

/// All three vertices lie on one plane, so no polygon remains.
#[test]
fn test_polygon_point_filtering2() -> Result<()> {
  let point1 = GeoPoint::new(&SPHERE, 1.1264101919629863, -0.9108307879480759)?;
  let point2 = GeoPoint::new(&SPHERE, 1.1264147298190414, -0.9108309624810013)?;
  let point3 = GeoPoint::new(&SPHERE, 1.1264056541069312, -0.9108306134151508)?;
  let original_points = vec![point1, point2, point3];
  let filtered_points = GeoPolygonFactory::filter_edges(
    &GeoPolygonFactory::filter_points(&original_points)?.unwrap(),
    0.0,
  )?;
  assert!(filtered_points.is_none());
  Ok(())
}

/// Reversing the ring swaps which side contains the middle point.
#[test]
fn test_polygon_clockwise() -> Result<()> {
  // Counterclockwise winding excludes the middle point.
  let points = vec![
    GeoPoint::new(&SPHERE, -0.1, -0.5)?,
    GeoPoint::new(&SPHERE, 0.0, -0.6)?,
    GeoPoint::new(&SPHERE, 0.1, -0.5)?,
    GeoPoint::new(&SPHERE, 0.0, -0.4)?,
  ];
  let pd = PolygonDescription::new(points);
  let c = GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &pd)?.unwrap();
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.5)?;
  assert!(!c.is_within_vector(&gp)?);
  let shapes = vec![pd];
  let c = GeoPolygonFactory::make_large_geo_polygon(Arc::clone(&SPHERE), &shapes)?;
  assert!(!c.is_within_vector(&gp)?);
  // Clockwise winding includes the middle point.
  let points = vec![
    GeoPoint::new(&SPHERE, 0.0, -0.4)?,
    GeoPoint::new(&SPHERE, 0.1, -0.5)?,
    GeoPoint::new(&SPHERE, 0.0, -0.6)?,
    GeoPoint::new(&SPHERE, -0.1, -0.5)?,
  ];
  let pd = PolygonDescription::new(points);
  let c = GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &pd)?.unwrap();
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  let shapes = vec![pd];
  let c = GeoPolygonFactory::make_large_geo_polygon(Arc::clone(&SPHERE), &shapes)?;
  assert!(c.is_within_vector(&gp)?);
  Ok(())
}

/// Both polygon implementations fit the original XYZ bounds and reject permuted axes.
#[test]
fn test_polygon_intersects() -> Result<()> {
  let points = vec![
    GeoPoint::new(&SPHERE, 0.0, -0.4)?,
    GeoPoint::new(&SPHERE, 0.1, -0.5)?,
    GeoPoint::new(&SPHERE, 0.0, -0.6)?,
    GeoPoint::new(&SPHERE, -0.1, -0.5)?,
  ];
  let pd = PolygonDescription::new(points);
  let c = GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &pd)?.unwrap();
  let mut xyz_bounds = XYZBounds::new();
  c.get_bounds(&mut xyz_bounds)?;
  let xyz_solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&SPHERE),
    xyz_bounds.get_minimum_x().unwrap(),
    xyz_bounds.get_maximum_x().unwrap(),
    xyz_bounds.get_minimum_y().unwrap(),
    xyz_bounds.get_maximum_y().unwrap(),
    xyz_bounds.get_minimum_z().unwrap(),
    xyz_bounds.get_maximum_z().unwrap(),
  )?;
  assert_eq!(WITHIN, xyz_solid.get_relationship(&c)?);
  let xyz_solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&SPHERE),
    xyz_bounds.get_minimum_y().unwrap(),
    xyz_bounds.get_maximum_y().unwrap(),
    xyz_bounds.get_minimum_z().unwrap(),
    xyz_bounds.get_maximum_z().unwrap(),
    xyz_bounds.get_minimum_x().unwrap(),
    xyz_bounds.get_maximum_x().unwrap(),
  )?;
  assert_eq!(DISJOINT, xyz_solid.get_relationship(&c)?);
  let shapes = vec![pd];
  let c = GeoPolygonFactory::make_large_geo_polygon(Arc::clone(&SPHERE), &shapes)?;
  // Reuse the bounds from the tiled polygon. They must also contain the indexed
  // ring, while permuting the coordinate axes still gives a disjoint solid.
  let xyz_solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&SPHERE),
    xyz_bounds.get_minimum_x().unwrap(),
    xyz_bounds.get_maximum_x().unwrap(),
    xyz_bounds.get_minimum_y().unwrap(),
    xyz_bounds.get_maximum_y().unwrap(),
    xyz_bounds.get_minimum_z().unwrap(),
    xyz_bounds.get_maximum_z().unwrap(),
  )?;
  assert_eq!(WITHIN, xyz_solid.get_relationship(&c)?);
  let xyz_solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&SPHERE),
    xyz_bounds.get_minimum_y().unwrap(),
    xyz_bounds.get_maximum_y().unwrap(),
    xyz_bounds.get_minimum_z().unwrap(),
    xyz_bounds.get_maximum_z().unwrap(),
    xyz_bounds.get_minimum_x().unwrap(),
    xyz_bounds.get_maximum_x().unwrap(),
  )?;
  assert_eq!(DISJOINT, xyz_solid.get_relationship(&c)?);
  // Repeat both checks using the bounds computed by the large polygon itself.
  let mut xyz_bounds = XYZBounds::new();
  c.get_bounds(&mut xyz_bounds)?;
  let xyz_solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&SPHERE),
    xyz_bounds.get_minimum_x().unwrap(),
    xyz_bounds.get_maximum_x().unwrap(),
    xyz_bounds.get_minimum_y().unwrap(),
    xyz_bounds.get_maximum_y().unwrap(),
    xyz_bounds.get_minimum_z().unwrap(),
    xyz_bounds.get_maximum_z().unwrap(),
  )?;
  assert_eq!(WITHIN, xyz_solid.get_relationship(&c)?);
  let xyz_solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&SPHERE),
    xyz_bounds.get_minimum_y().unwrap(),
    xyz_bounds.get_maximum_y().unwrap(),
    xyz_bounds.get_minimum_z().unwrap(),
    xyz_bounds.get_maximum_z().unwrap(),
    xyz_bounds.get_minimum_x().unwrap(),
    xyz_bounds.get_maximum_x().unwrap(),
  )?;
  assert_eq!(DISJOINT, xyz_solid.get_relationship(&c)?);
  Ok(())
}

/// Compare interior, nearby exterior and distant points for both kinds of ring.
#[test]
fn test_polygon_point_within() -> Result<()> {
  let points = vec![
    GeoPoint::new(&SPHERE, 0.0, -0.4)?,
    GeoPoint::new(&SPHERE, 0.1, -0.5)?,
    GeoPoint::new(&SPHERE, 0.0, -0.6)?,
    GeoPoint::new(&SPHERE, -0.1, -0.5)?,
  ];
  let c = GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points.clone())?.unwrap();
  // Sample points inside the ring.
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.55)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.45)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, -0.05, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.05, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  // Check nearby points outside the ring.
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.65)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.35)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, -0.15, -0.5)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.15, -0.5)?;
  assert!(!c.is_within_vector(&gp)?);
  // Check more distant points.
  let gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, PI * 0.5, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, PI)?;
  assert!(!c.is_within_vector(&gp)?);
  // Run the same membership probes against the indexed edges of the first ring.
  let pd = PolygonDescription::new(points);
  let shapes = vec![pd];
  let c = GeoPolygonFactory::make_large_geo_polygon(Arc::clone(&SPHERE), &shapes)?;
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.45)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.55)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, -0.05, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.05, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  // Just beyond the four sides of the ring.
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.65)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.35)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, -0.15, -0.5)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.15, -0.5)?;
  assert!(!c.is_within_vector(&gp)?);
  // Farther away, including the north pole and the date line.
  let gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, PI * 0.5, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, PI)?;
  assert!(!c.is_within_vector(&gp)?);
  // Add a second lobe with a narrow neck at longitude -0.6.
  let points = vec![
    GeoPoint::new(&SPHERE, 0.0, -0.4)?,
    GeoPoint::new(&SPHERE, 0.1, -0.5)?,
    GeoPoint::new(&SPHERE, 0.01, -0.6)?,
    GeoPoint::new(&SPHERE, 0.1, -0.7)?,
    GeoPoint::new(&SPHERE, 0.0, -0.8)?,
    GeoPoint::new(&SPHERE, -0.1, -0.7)?,
    GeoPoint::new(&SPHERE, -0.01, -0.6)?,
    GeoPoint::new(&SPHERE, -0.1, -0.5)?,
  ];
  let pd = PolygonDescription::new(points);
  let c = GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &pd)?.unwrap();
  // Sample both lobes, including their centers at longitudes -0.5 and -0.7.
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.55)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.45)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, -0.05, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.05, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.7)?;
  assert!(c.is_within_vector(&gp)?);
  // Check points just beyond the eastern, southern and northern sides.
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.35)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, -0.15, -0.5)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.15, -0.5)?;
  assert!(!c.is_within_vector(&gp)?);
  // The distant probes must still lie outside.
  let gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, PI * 0.5, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, PI)?;
  assert!(!c.is_within_vector(&gp)?);
  // Use the same two-lobed ring with the large polygon builder.
  let shapes = vec![pd];
  let c = GeoPolygonFactory::make_large_geo_polygon(Arc::clone(&SPHERE), &shapes)?;
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.55)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.45)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, -0.05, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.05, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.7)?;
  assert!(c.is_within_vector(&gp)?);
  // Check the nearby exterior points again.
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.35)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, -0.15, -0.5)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.15, -0.5)?;
  assert!(!c.is_within_vector(&gp)?);
  // Check the distant exterior points again.
  let gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, PI * 0.5, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  let gp = GeoPoint::new(&SPHERE, 0.0, PI)?;
  assert!(!c.is_within_vector(&gp)?);
  Ok(())
}

/// Verify Cartesian bounds for a BKD query, then the latitude and longitude limits.
#[test]
fn test_polygon_bounds() -> Result<()> {
  let points = vec![
    GeoPoint::new(&WGS84, -0.36716183577912814, 1.4836349969188696)?,
    GeoPoint::new(&WGS84, 0.7846038240742979, -0.02743348424931823)?,
    GeoPoint::new(&WGS84, -0.7376479402362607, -0.5072961758807019)?,
    GeoPoint::new(&WGS84, -0.3760415907667887, 1.4970455334565513)?,
  ];
  let c = GeoPolygonFactory::make_geo_polygon(Arc::clone(&WGS84), points)?.unwrap();
  let point = GeoPoint::new(&WGS84, -0.01580760332365284, -0.03956004622490505)?;
  assert!(c.is_within_vector(&point)?);
  let mut xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  let area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&WGS84),
    xyzb.get_minimum_x().unwrap(),
    xyzb.get_maximum_x().unwrap(),
    xyzb.get_minimum_y().unwrap(),
    xyzb.get_maximum_y().unwrap(),
    xyzb.get_minimum_z().unwrap(),
    xyzb.get_maximum_z().unwrap(),
  )?;
  assert!(area.is_within_vector(&point)?);
  let points = vec![
    GeoPoint::new(&SPHERE, 0.0, -0.4)?,
    GeoPoint::new(&SPHERE, 0.1, -0.5)?,
    GeoPoint::new(&SPHERE, 0.0, -0.6)?,
    GeoPoint::new(&SPHERE, -0.1, -0.5)?,
  ];
  let c = GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points)?.unwrap();
  let mut b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(-0.6, b.get_left_longitude().unwrap(), 0.000001));
  assert!(f64_equals(-0.4, b.get_right_longitude().unwrap(), 0.000001));
  assert!(f64_equals(-0.1, b.get_min_latitude().unwrap(), 0.000001));
  assert!(f64_equals(0.1, b.get_max_latitude().unwrap(), 0.000001));
  Ok(())
}

/// The original and quantized points must both fit inside the XYZ bounds.
#[test]
fn test_polygon_bounds_case1() -> Result<()> {
  let points = vec![
    GeoPoint::new(&WGS84, 0.7769776943105245, -2.157536559188766)?,
    GeoPoint::new(&WGS84, -0.9796549195552824, -0.25078026625235256)?,
    GeoPoint::new(&WGS84, 0.17644522781457245, 2.4225312555674967)?,
    GeoPoint::new(&WGS84, -1.4459804612164617, -1.2970934639728127)?,
  ];
  let c = GeoPolygonFactory::make_geo_polygon(Arc::clone(&WGS84), points)?.unwrap();
  let point1 = GeoPoint::new(&WGS84, -1.2013743680763862, 0.48458963747230094)?;
  let point2 = GeoPoint::from_xyz(0.3189285805649921, 0.16790264636909197, -0.9308557496413026);
  assert!(c.is_within_vector(&point1)?);
  assert!(c.is_within_vector(&point2)?);
  let mut xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  let area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&WGS84),
    xyzb.get_minimum_x().unwrap(),
    xyzb.get_maximum_x().unwrap(),
    xyzb.get_minimum_y().unwrap(),
    xyzb.get_maximum_y().unwrap(),
    xyzb.get_minimum_z().unwrap(),
    xyzb.get_maximum_z().unwrap(),
  )?;
  assert!(area.is_within_vector(&point1)?);
  assert!(area.is_within_vector(&point2)?);
  Ok(())
}

/// Include both pieces of the polygon when bounding this non-spherical model.
#[test]
fn test_geo_polygon_bounds_case2() -> Result<()> {
  let pm = Arc::new(PlanetModel::new(0.7563871189161702, 1.2436128810838298)?);
  let mut c = GeoCompositeMembershipShape::new(Arc::clone(&pm));
  let points1 = vec![
    GeoPoint::new(&pm, 0.014071770744627236, 0.011030818292803128)?,
    GeoPoint::new(&pm, 0.006772117088906782, -0.0012531892445234592)?,
    GeoPoint::new(&pm, 0.0022201615609504792, 0.005941293187389326)?,
  ];
  let p1bits = Vec::new();
  c.add_shape(GeoConvexPolygon::with_internal_edges(
    Arc::clone(&pm),
    points1,
    p1bits,
    true,
  )?)?;
  let points2 = vec![
    GeoPoint::new(&pm, -0.005507100238396111, -0.008487706131259667)?,
    GeoPoint::new(&pm, 0.014071770744627236, 0.011030818292803128)?,
    GeoPoint::new(&pm, 0.0022201615609504792, 0.005941293187389326)?,
  ];
  let mut p2bits = Vec::new();
  p2bits.resize(2, false);
  p2bits[1] = true;
  c.add_shape(GeoConcavePolygon::with_internal_edges(
    Arc::clone(&pm),
    points2,
    p2bits,
    false,
  )?)?;
  let point = GeoPoint::new(&pm, 0.003540694517552105, -9.99517927901697E-4)?;
  let point_quantized = GeoPoint::from_xyz(
    0.7563849869428783,
    -7.560204674780763E-4,
    0.0026781405884151086,
  );
  let mut xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  let area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&pm),
    xyzb.get_minimum_x().unwrap(),
    xyzb.get_maximum_x().unwrap(),
    xyzb.get_minimum_y().unwrap(),
    xyzb.get_maximum_y().unwrap(),
    xyzb.get_minimum_z().unwrap(),
    xyzb.get_maximum_z().unwrap(),
  )?;
  assert!(c.is_within_vector(&point)?);
  assert!(c.is_within_vector(&point_quantized)?);
  assert!(area.is_within_vector(&point)?);
  assert!(area.is_within_vector(&point_quantized)?);
  Ok(())
}

/// The box intersects a composite containing a concave component.
#[test]
fn test_geo_concave_relationship_case1() -> Result<()> {
  let pm = Arc::new(PlanetModel::new(0.8568069516722363, 1.1431930483277637)?);
  let mut c = GeoCompositeMembershipShape::new(Arc::clone(&pm));
  let points1 = vec![
    GeoPoint::new(&pm, 1.1577814487635816, 1.6283601832010004)?,
    GeoPoint::new(&pm, 0.6664570999069251, 2.0855825542851574)?,
    GeoPoint::new(&pm, -0.23953537010974632, 1.8498724094352876)?,
  ];
  let p1bits = Vec::new();
  c.add_shape(GeoConvexPolygon::with_internal_edges(
    Arc::clone(&pm),
    points1,
    p1bits,
    true,
  )?)?;
  let points2 = vec![
    GeoPoint::new(&pm, 1.1577814487635816, 1.6283601832010004)?,
    GeoPoint::new(&pm, -0.23953537010974632, 1.8498724094352876)?,
    GeoPoint::new(&pm, -1.1766904875978805, -2.1346828411344436)?,
  ];
  let mut p2bits = Vec::new();
  p2bits.resize(2, false);
  p2bits[1] = true;
  c.add_shape(GeoConcavePolygon::with_internal_edges(
    Arc::clone(&pm),
    points2,
    p2bits,
    false,
  )?)?;
  let xyz_solid = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&pm),
    -0.6107484000858642,
    -0.39518364125756916,
    -0.8568069517709872,
    0.8568069517709872,
    -1.1431930485939341,
    1.1431930485939341,
  )?;
  assert_eq!(xyz_solid.get_relationship(&c)?, OVERLAPS);
  Ok(())
}

/// Reject intersecting edges when attempting to tile the ring.
#[test]
fn test_polygon_factory_case1() -> Result<()> {
  let points = vec![
    GeoPoint::from_xyz(0.17279348371564082, 0.24422965662722748, 0.9521675605930696),
    GeoPoint::from_xyz(-0.6385022730019092, -0.6294493901210775, 0.4438687423720006),
    GeoPoint::from_xyz(
      -0.9519561011293354,
      -0.05324061687857965,
      -0.30423702782227385,
    ),
    GeoPoint::from_xyz(
      -0.30329807815178533,
      -0.9447434167936289,
      0.13262941042055737,
    ),
    GeoPoint::from_xyz(-0.5367607140926697, 0.8179452639396644, 0.21163783898691005),
    GeoPoint::from_xyz(0.39285411191111597, 0.6369575362013932, 0.6627439307500357),
    GeoPoint::from_xyz(-0.44715655239362595, 0.8332957749253644, 0.3273923501593971),
    GeoPoint::from_xyz(0.33024322515264537, 0.6945246730529289, 0.6387986432043298),
    GeoPoint::from_xyz(-0.1699323603224724, 0.8516746480592872, 0.4963385521664198),
    GeoPoint::from_xyz(0.2654788898359613, 0.7380222309164597, 0.6200740473100581),
  ];
  let error =
    GeoPolygonFactory::make_geo_polygon_with_holes(Arc::clone(&WGS84), points, None).unwrap_err();
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}

/// Reject the second invalid ring after point filtering.
#[test]
fn test_polygon_factory_case2() -> Result<()> {
  let points = vec![
    GeoPoint::new(&WGS84, -0.48522750470337056, -1.7370471071224087)?,
    GeoPoint::new(&WGS84, -0.4252164254406539, -1.0929282311747601)?,
    GeoPoint::new(&WGS84, 0.2055150822737076, 0.8094775925193464)?,
    GeoPoint::new(&WGS84, -0.504360159046884, -1.27628468850318)?,
    GeoPoint::new(&WGS84, -0.11994023948700858, 0.07857194136150605)?,
    GeoPoint::new(&WGS84, 0.39346633764155237, 1.306697331415816)?,
    GeoPoint::new(&WGS84, -0.07741593942416389, 0.5334693210962216)?,
    GeoPoint::new(&WGS84, 0.4654236264787552, 1.3013260557429494)?,
    GeoPoint::new(&WGS84, -1.2964641581620537, -1.487600369139357)?,
  ];
  let error =
    GeoPolygonFactory::make_geo_polygon_with_holes(Arc::clone(&WGS84), points, None).unwrap_err();
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}

/// An internal triangle must be recognized as a convex tile.
#[test]
fn test_polygon_factory_case3() -> Result<()> {
  let p3 = GeoPoint::new(&WGS84, 0.39346633764155237, 1.306697331415816)?;
  let p2 = GeoPoint::new(&WGS84, -0.4252164254406539, -1.0929282311747601)?;
  let p1 = GeoPoint::new(&WGS84, 0.4654236264787552, 1.3013260557429494)?;
  let points = vec![p3.clone(), p2.clone(), p1.clone()];
  let internal = Vec::new();
  let mut rval = GeoCompositePolygon::new(Arc::clone(&WGS84));
  let mut seen_concave = false;
  GeoPolygonFactory::build_polygon_shape(
    &mut rval,
    &mut seen_concave,
    &WGS84,
    &points,
    &internal,
    0,
    1,
    SidedPlane::new(&p1, &p3, &p2)?,
    &Some(Arc::from([])),
    None,
  )
  .unwrap();
  assert!(!seen_concave);
  Ok(())
}

/// Closely spaced vertices still provide a usable reference pole for the large ring.
#[test]
fn test_polygon_factory_case4() -> Result<()> {
  let p1 = GeoPoint::new(&WGS84, 0.897812132711355, 0.0025364171887532795)?;
  let p2 = GeoPoint::new(&WGS84, 0.897812132711355, 0.0025363997354607595)?;
  let p3 = GeoPoint::new(&WGS84, 0.8978120628981849, 0.0025362601091206)?;
  let points = vec![p1, p2, p3];
  let mut shape_list = Vec::new();
  let desc = PolygonDescription::with_holes(points, Vec::new());
  shape_list.push(desc);
  GeoPolygonFactory::make_large_geo_polygon(Arc::clone(&WGS84), &shape_list)?;
  Ok(())
}

/// The Cartesian solid must include any polygon member near the date line.
#[test]
fn test_polygon_factory_case5() -> Result<()> {
  let p1 = GeoPoint::new(&WGS84, 0.0425265613312593, 0.0)?;
  let p2 = GeoPoint::new(&WGS84, 0.8894380320379947, -2.8993466885897496)?;
  let p3 = GeoPoint::new(&WGS84, -0.8298163536994994, -0.1462586594666574)?;
  let p4 = GeoPoint::new(&WGS84, 0.0, -1.7156310907312492E-12)?;
  let p5 = GeoPoint::new(&WGS84, -0.7766317703682181, PI)?;
  let poly_list = vec![p1, p2, p3, p4, p5];
  let p = GeoPolygonFactory::make_geo_polygon(Arc::clone(&WGS84), poly_list)?.unwrap();
  let mut bounds = XYZBounds::new();
  p.get_bounds(&mut bounds)?;
  let solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&WGS84),
    bounds.get_minimum_x().unwrap(),
    bounds.get_maximum_x().unwrap(),
    bounds.get_minimum_y().unwrap(),
    bounds.get_maximum_y().unwrap(),
    bounds.get_minimum_z().unwrap(),
    bounds.get_maximum_z().unwrap(),
  )?;
  let point = GeoPoint::new(&WGS84, -0.41518838180529244, PI)?;
  assert!(!p.is_within_vector(&point)? || solid.is_within_vector(&point)?);
  Ok(())
}

/// Compare a known outside reference point, edge crossings and Cartesian bounds.
#[test]
fn test_large_polygon_failure_case1() -> Result<()> {
  let test_point = GeoPoint::new(&WGS84, 1.3005550159098878, -2.4043250791032897)?;
  let test_point_in_set = false;
  let point_list = vec![
    GeoPoint::new(&WGS84, 0.972005250702484, -1.9776473855435277)?,
    GeoPoint::new(&WGS84, 0.5530477484903267, 2.5300578442038137)?,
    GeoPoint::new(&WGS84, 1.5185372097372358, -0.33848566616392867)?,
  ];
  let p_sanity =
    GeoPolygonFactory::make_geo_polygon(Arc::clone(&WGS84), point_list.clone())?.unwrap();
  assert_eq!(p_sanity.is_within_vector(&test_point)?, test_point_in_set);
  let shape_list = vec![point_list];
  let p = GeoComplexPolygon::new(
    Arc::clone(&WGS84),
    shape_list,
    test_point,
    test_point_in_set,
  )?;
  let intersection_point = GeoPoint::from_xyz(0.26643017529034996, 0.0, 0.9617794725902564);
  assert_eq!(
    p_sanity.is_within_vector(&intersection_point)?,
    p.is_within_vector(&intersection_point)?
  );
  assert!(p.is_within_vector(&intersection_point)?);
  let max_x_point = GeoPoint::new(&WGS84, 0.0, 0.0)?;
  assert_eq!(
    p_sanity.is_within_vector(&max_x_point)?,
    p.is_within_vector(&max_x_point)?
  );
  let check_point = GeoPoint::new(&WGS84, 1.166339260547107, 0.5797066870374205)?;
  assert_eq!(
    p_sanity.is_within_vector(&check_point)?,
    p.is_within_vector(&check_point)?
  );
  let mut reference_bounds = XYZBounds::new();
  p_sanity.get_bounds(&mut reference_bounds)?;
  let mut actual_bounds = XYZBounds::new();
  p.get_bounds(&mut actual_bounds)?;
  assert!(f64_equals(
    reference_bounds.get_minimum_x().unwrap(),
    actual_bounds.get_minimum_x().unwrap(),
    0.0000001
  ));
  assert!(f64_equals(
    reference_bounds.get_maximum_x().unwrap(),
    actual_bounds.get_maximum_x().unwrap(),
    0.0000001
  ));
  assert!(f64_equals(
    reference_bounds.get_minimum_y().unwrap(),
    actual_bounds.get_minimum_y().unwrap(),
    0.0000001
  ));
  assert!(f64_equals(
    reference_bounds.get_maximum_y().unwrap(),
    actual_bounds.get_maximum_y().unwrap(),
    0.0000001
  ));
  assert!(f64_equals(
    reference_bounds.get_minimum_z().unwrap(),
    actual_bounds.get_minimum_z().unwrap(),
    0.0000001
  ));
  assert!(f64_equals(
    reference_bounds.get_maximum_z().unwrap(),
    actual_bounds.get_maximum_z().unwrap(),
    0.0000001
  ));
  Ok(())
}

/// Keep the vertex order that exposes incorrect large-polygon bounds.
#[test]
fn test_large_polygon_failure_case2() -> Result<()> {
  let test_point = GeoPoint::new(&WGS84, 0.03170690566178683, 1.0862414976732029)?;
  let test_point_in_set = false;
  let point_list = vec![
    GeoPoint::new(&WGS84, 0.05101544777239065, 1.031558236908661)?,
    GeoPoint::new(&WGS84, -0.011222928649880962, 1.5851249038356199)?,
    GeoPoint::new(&WGS84, -0.02571365137215876, 0.5627875521419741)?,
    GeoPoint::new(&WGS84, 0.03833766792865358, 1.0082901344798614)?,
    GeoPoint::new(&WGS84, 0.1719054969347345, 0.9024290407832926)?,
    GeoPoint::new(&WGS84, 0.08180947807010808, 1.0107147265848113)?,
    // Moving this vertex to the start used to hide the bounds regression.
    GeoPoint::new(&WGS84, 1.0774842300167298, -0.11534121538553185)?,
  ];
  let p_sanity =
    GeoPolygonFactory::make_geo_polygon(Arc::clone(&WGS84), point_list.clone())?.unwrap();
  assert_eq!(p_sanity.is_within_vector(&test_point)?, test_point_in_set);
  let shape_list = vec![point_list];
  let p = GeoComplexPolygon::new(
    Arc::clone(&WGS84),
    shape_list,
    test_point,
    test_point_in_set,
  )?;
  let mut reference_bounds = XYZBounds::new();
  p_sanity.get_bounds(&mut reference_bounds)?;
  let mut actual_bounds = XYZBounds::new();
  p.get_bounds(&mut actual_bounds)?;
  assert!(f64_equals(
    reference_bounds.get_minimum_x().unwrap(),
    actual_bounds.get_minimum_x().unwrap(),
    0.0000001
  ));
  assert!(f64_equals(
    reference_bounds.get_maximum_x().unwrap(),
    actual_bounds.get_maximum_x().unwrap(),
    0.0000001
  ));
  assert!(f64_equals(
    reference_bounds.get_minimum_y().unwrap(),
    actual_bounds.get_minimum_y().unwrap(),
    0.0000001
  ));
  assert!(f64_equals(
    reference_bounds.get_maximum_y().unwrap(),
    actual_bounds.get_maximum_y().unwrap(),
    0.0000001
  ));
  assert!(f64_equals(
    reference_bounds.get_minimum_z().unwrap(),
    actual_bounds.get_minimum_z().unwrap(),
    0.0000001
  ));
  assert!(f64_equals(
    reference_bounds.get_maximum_z().unwrap(),
    actual_bounds.get_maximum_z().unwrap(),
    0.0000001
  ));
  let solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&WGS84),
    actual_bounds.get_minimum_x().unwrap(),
    actual_bounds.get_maximum_x().unwrap(),
    actual_bounds.get_minimum_y().unwrap(),
    actual_bounds.get_maximum_y().unwrap(),
    actual_bounds.get_minimum_z().unwrap(),
    actual_bounds.get_maximum_z().unwrap(),
  )?;
  let check_point = GeoPoint::new(&WGS84, -0.7073124559987376, 2.2509085326629887)?;
  assert_eq!(
    p_sanity.is_within_vector(&check_point)?,
    p.is_within_vector(&check_point)?
  );
  assert!(p.is_within_vector(&check_point)?);
  assert!(solid.is_within_vector(&check_point)?);
  Ok(())
}

/// Reject a convex edge spanning more than half a turn.
#[test]
fn test_polygon_failure_case1() -> Result<()> {
  let poly2_list = vec![
    GeoPoint::new(&WGS84, -0.6370451769779303, 2.5318373679431616)?,
    GeoPoint::new(&WGS84, PI * 0.5, -PI)?,
    GeoPoint::new(&WGS84, -1.0850383189690824, 2.4457272005608357E-47)?,
    GeoPoint::new(&WGS84, -0.5703530503197992, -PI)?,
  ];
  // The source creates this bit set and then calls the constructor without it.
  let mut _poly2_bitset = Vec::new();
  _poly2_bitset.resize(2, false);
  _poly2_bitset[1] = true;
  let error = GeoConvexPolygon::new(Arc::clone(&WGS84), poly2_list).unwrap_err();
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}

/// Bounding the polygon must include its members on the date line.
#[test]
fn test_polygon_failure_case2() -> Result<()> {
  let poly1_list = vec![
    GeoPoint::new(&WGS84, 1.079437865394857, -1.720224083538152E-11)?,
    GeoPoint::new(&WGS84, -PI * 0.5, 0.017453291479645996)?,
    GeoPoint::new(&WGS84, 0.017453291479645996, 2.4457272005608357E-47)?,
  ];
  let pd = PolygonDescription::new(poly1_list);
  let poly1 =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&WGS84), &pd)?.unwrap();
  let point = GeoPoint::new(&WGS84, -1.5316724989005415, PI)?;
  let mut actual_bounds1 = XYZBounds::new();
  poly1.get_bounds(&mut actual_bounds1)?;
  let solid = XYZSolidFactory::make_xyz_solid_from_bounds(Arc::clone(&WGS84), &actual_bounds1)?;
  assert!(!poly1.is_within_vector(&point)? || solid.is_within_vector(&point)?);
  Ok(())
}

/// The tiled ring consists of the same concave component as direct construction.
#[test]
fn test_concave_polygon() -> Result<()> {
  let points = vec![
    GeoPoint::new(&SPHERE, -0.1, -0.5)?,
    GeoPoint::new(&SPHERE, 0.0, -0.6)?,
    GeoPoint::new(&SPHERE, 0.1, -0.5)?,
    GeoPoint::new(&SPHERE, 0.0, -0.4)?,
  ];
  let Some(GeoPolygonEnum::GeoCompositePolygon(composite)) =
    GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points.clone())?
  else {
    panic!("expected a tiled polygon")
  };
  let polygon = composite.get_shape(0)?;
  let polygon_concave = GeoPolygonFactory::make_geo_concave_polygon(Arc::clone(&SPHERE), points)?;
  let GeoPolygonEnum::GeoConcavePolygon(polygon) = polygon else {
    panic!("expected a concave component")
  };
  assert_eq!(polygon, &polygon_concave);
  Ok(())
}

/// Compare nested rings using the simple and large polygon builders.
#[test]
fn test_polygon_with_hole() -> Result<()> {
  let points = vec![
    GeoPoint::new(&SPHERE, -1.1, -1.5)?,
    GeoPoint::new(&SPHERE, 1.0, -1.6)?,
    GeoPoint::new(&SPHERE, 1.1, -1.5)?,
    GeoPoint::new(&SPHERE, 1.0, -1.4)?,
  ];
  let hole_points = vec![
    GeoPoint::new(&SPHERE, -0.1, -0.5)?,
    GeoPoint::new(&SPHERE, 0.0, -0.6)?,
    GeoPoint::new(&SPHERE, 0.1, -0.5)?,
    GeoPoint::new(&SPHERE, 0.0, -0.4)?,
  ];
  let hole_description = PolygonDescription::new(hole_points);
  let holes = vec![hole_description];
  let polygon_description = PolygonDescription::with_holes(points, holes);
  let hole_simple_polygon = GeoPolygonFactory::make_geo_polygon_from_description(
    Arc::clone(&SPHERE),
    &polygon_description,
  )?
  .unwrap();
  let polys = vec![polygon_description];
  let hole_complex_polygon =
    GeoPolygonFactory::make_large_geo_polygon(Arc::clone(&SPHERE), &polys)?;
  // Compare the two implementations just outside the outer ring.
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.65)?;
  assert_eq!(
    hole_simple_polygon.is_within_vector(&gp)?,
    hole_complex_polygon.is_within_vector(&gp)?
  );
  let gp = GeoPoint::new(&SPHERE, 0.0, -0.35)?;
  assert_eq!(
    hole_simple_polygon.is_within_vector(&gp)?,
    hole_complex_polygon.is_within_vector(&gp)?
  );
  let gp = GeoPoint::new(&SPHERE, -0.15, -0.5)?;
  assert_eq!(
    hole_simple_polygon.is_within_vector(&gp)?,
    hole_complex_polygon.is_within_vector(&gp)?
  );
  let gp = GeoPoint::new(&SPHERE, 0.15, -0.5)?;
  assert_eq!(
    hole_simple_polygon.is_within_vector(&gp)?,
    hole_complex_polygon.is_within_vector(&gp)?
  );
  // Repeat the comparison farther away, including the pole and the date line.
  let gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert_eq!(
    hole_simple_polygon.is_within_vector(&gp)?,
    hole_complex_polygon.is_within_vector(&gp)?
  );
  let gp = GeoPoint::new(&SPHERE, PI * 0.5, 0.0)?;
  assert_eq!(
    hole_simple_polygon.is_within_vector(&gp)?,
    hole_complex_polygon.is_within_vector(&gp)?
  );
  let gp = GeoPoint::new(&SPHERE, 0.0, PI)?;
  assert_eq!(
    hole_simple_polygon.is_within_vector(&gp)?,
    hole_complex_polygon.is_within_vector(&gp)?
  );
  Ok(())
}

/// The tiled ring consists of the same convex component as direct construction.
#[test]
fn test_convex_polygon() -> Result<()> {
  let points = vec![
    GeoPoint::new(&SPHERE, 0.0, 0.0)?,
    GeoPoint::new(&SPHERE, 0.0, 0.5)?,
    GeoPoint::new(&SPHERE, 0.5, 0.5)?,
    GeoPoint::new(&SPHERE, 0.5, 0.0)?,
  ];
  let Some(GeoPolygonEnum::GeoCompositePolygon(composite)) =
    GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points.clone())?
  else {
    panic!("expected a tiled polygon")
  };
  let polygon = composite.get_shape(0)?;
  let polygon2 = GeoPolygonFactory::make_geo_convex_polygon(Arc::clone(&SPHERE), points)?;
  let GeoPolygonEnum::GeoConvexPolygon(polygon) = polygon else {
    panic!("expected a convex component")
  };
  assert_eq!(polygon, &polygon2);
  Ok(())
}

/// Both ways of constructing a convex component preserve the supplied hole.
#[test]
fn test_convex_polygon_with_hole() -> Result<()> {
  let points = vec![
    GeoPoint::new(&SPHERE, -1.0, -1.0)?,
    GeoPoint::new(&SPHERE, -1.0, 1.0)?,
    GeoPoint::new(&SPHERE, 1.0, 1.0)?,
    GeoPoint::new(&SPHERE, 1.0, -1.0)?,
  ];
  let hole_points = vec![
    GeoPoint::new(&SPHERE, -0.1, -0.5)?,
    GeoPoint::new(&SPHERE, 0.0, -0.6)?,
    GeoPoint::new(&SPHERE, 0.1, -0.5)?,
    GeoPoint::new(&SPHERE, 0.0, -0.4)?,
  ];
  let hole = GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), hole_points)?.unwrap();
  let Some(GeoPolygonEnum::GeoCompositePolygon(composite)) =
    GeoPolygonFactory::make_geo_polygon_with_holes(
      Arc::clone(&SPHERE),
      points.clone(),
      Some(vec![hole.clone()]),
    )?
  else {
    panic!("expected a tiled polygon")
  };
  let polygon = composite.get_shape(0)?;
  let polygon2 = GeoPolygonFactory::make_geo_convex_polygon_with_holes(
    Arc::clone(&SPHERE),
    points,
    Some(vec![hole]),
  )?;
  let GeoPolygonEnum::GeoConvexPolygon(polygon) = polygon else {
    panic!("expected a convex component")
  };
  assert_eq!(polygon, &polygon2);
  Ok(())
}

/// Check sidedness for a triple of almost coincident points before building its ring.
#[test]
fn test_lucene_8133() -> Result<()> {
  let point1 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-23.434456),
    Geo3DUtil::from_degrees(14.459204),
  )?;
  let point2 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-23.43394),
    Geo3DUtil::from_degrees(14.459206),
  )?;
  let check = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-23.434067),
    Geo3DUtil::from_degrees(14.458927),
  )?;
  if !point1.is_identical(&point2) && !check.is_identical(&point1) && !check.is_identical(&point2) {
    let plane = SidedPlane::new(&check, &point1, &point2)?;
    assert!(plane.is_within_vector(&check)?);
    assert!(plane.is_within_vector(&point1)?);
    assert!(plane.is_within_vector(&point2)?);
    let points = vec![
      GeoPoint::new(
        &SPHERE,
        Geo3DUtil::from_degrees(-23.434456),
        Geo3DUtil::from_degrees(14.459204),
      )?,
      GeoPoint::new(
        &SPHERE,
        Geo3DUtil::from_degrees(-23.43394),
        Geo3DUtil::from_degrees(14.459206),
      )?,
      GeoPoint::new(
        &SPHERE,
        Geo3DUtil::from_degrees(-23.434196),
        Geo3DUtil::from_degrees(14.458647),
      )?,
      GeoPoint::new(
        &SPHERE,
        Geo3DUtil::from_degrees(-23.434452),
        Geo3DUtil::from_degrees(14.458646),
      )?,
    ];
    GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points)?;
  }
  Ok(())
}

/// A coplanar intermediate point must not eliminate the polygon.
#[test]
fn test_lucene_8140() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(68.35069),
      Geo3DUtil::from_degrees(15.426411),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(68.35078),
      Geo3DUtil::from_degrees(15.4261),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(68.35078),
      Geo3DUtil::from_degrees(15.426026),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(68.35078),
      Geo3DUtil::from_degrees(15.425868),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(68.350746),
      Geo3DUtil::from_degrees(15.426411),
    )?,
  ];
  assert!(GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points)?.is_some());
  Ok(())
}

/// Handle points parallel to the reference vector and each reflected coordinate.
#[test]
fn test_lucene_8211() -> Result<()> {
  let points = vec![
    GeoPoint::new(&SPHERE, 0.0, 0.0)?,
    GeoPoint::new(&SPHERE, 0.0, 1.0)?,
    GeoPoint::new(&SPHERE, 1.0, 1.0)?,
    GeoPoint::new(&SPHERE, 1.0, 0.0)?,
  ];
  let test_point = GeoPoint::new(&SPHERE, 0.5, 0.5)?;
  let points_list = vec![points];
  let polygon = GeoComplexPolygon::new(Arc::clone(&SPHERE), points_list, test_point.clone(), true)?;
  assert!(polygon.is_within_vector(&SPHERE.create_surface_point_xyz(
    test_point.x,
    test_point.y,
    test_point.z
  ))?);
  assert!(!polygon.is_within_vector(&SPHERE.create_surface_point_xyz(
    -test_point.x,
    -test_point.y,
    -test_point.z
  ))?);
  assert!(!polygon.is_within_vector(&SPHERE.create_surface_point_xyz(
    test_point.x,
    -test_point.y,
    -test_point.z
  ))?);
  assert!(!polygon.is_within_vector(&SPHERE.create_surface_point_xyz(
    -test_point.x,
    test_point.y,
    -test_point.z
  ))?);
  assert!(!polygon.is_within_vector(&SPHERE.create_surface_point_xyz(
    -test_point.x,
    -test_point.y,
    test_point.z
  ))?);
  Ok(())
}

/// Exercise convex tiling for a ring that may cross itself.
#[test]
fn test_coplanarity_tile_convex() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.77519),
      Geo3DUtil::from_degrees(24.39398),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.77498),
      Geo3DUtil::from_degrees(24.3941),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.77497),
      Geo3DUtil::from_degrees(24.394024),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.77495),
      Geo3DUtil::from_degrees(24.393976),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.77493),
      Geo3DUtil::from_degrees(24.393963),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.774925),
      Geo3DUtil::from_degrees(24.394068),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.77495),
      Geo3DUtil::from_degrees(24.394156),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.77495),
      Geo3DUtil::from_degrees(24.394201),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.77496),
      Geo3DUtil::from_degrees(24.394234),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.77498),
      Geo3DUtil::from_degrees(24.394266),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.77498),
      Geo3DUtil::from_degrees(24.394318),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.774956),
      Geo3DUtil::from_degrees(24.39434),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.77495),
      Geo3DUtil::from_degrees(24.394377),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.77494),
      Geo3DUtil::from_degrees(24.394451),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.77495),
      Geo3DUtil::from_degrees(24.394476),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(65.77498),
      Geo3DUtil::from_degrees(24.394457),
    )?,
  ];
  let polygon = GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points)?;
  assert!(polygon.is_some());
  Ok(())
}

/// Try both orientations when simplifying a concave ring with coplanar edges.
#[test]
fn test_coplanarity_concave() -> Result<()> {
  let mut points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(64.53777),
      Geo3DUtil::from_degrees(-52.18851),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(64.53828),
      Geo3DUtil::from_degrees(-52.18853),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(64.53829),
      Geo3DUtil::from_degrees(-52.18675),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(64.53855),
      Geo3DUtil::from_degrees(-52.18676),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(64.53855),
      Geo3DUtil::from_degrees(-52.18736),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(64.53881),
      Geo3DUtil::from_degrees(-52.18737),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(64.53881),
      Geo3DUtil::from_degrees(-52.18677),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(64.54009),
      Geo3DUtil::from_degrees(-52.18683),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(64.53981),
      Geo3DUtil::from_degrees(-52.18919),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(64.53905),
      Geo3DUtil::from_degrees(-52.18916),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(64.53878),
      Geo3DUtil::from_degrees(-52.19093),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(64.53775),
      Geo3DUtil::from_degrees(-52.19148),
    )?,
  ];
  GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points.clone())?;
  points.reverse();
  GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points)?;
  Ok(())
}

/// Try both orientations of this second convex coplanarity case.
#[test]
fn test_coplanarity_convex2() -> Result<()> {
  let mut points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.45564),
      Geo3DUtil::from_degrees(-3.488658),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.455627),
      Geo3DUtil::from_degrees(-3.4898987),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.455585),
      Geo3DUtil::from_degrees(-3.489865),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.45551),
      Geo3DUtil::from_degrees(-3.489833),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.455433),
      Geo3DUtil::from_degrees(-3.489808),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.455406),
      Geo3DUtil::from_degrees(-3.489806),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.45525),
      Geo3DUtil::from_degrees(-3.4898643),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.455162),
      Geo3DUtil::from_degrees(-3.4892037),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.455166),
      Geo3DUtil::from_degrees(-3.4891756),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.455147),
      Geo3DUtil::from_degrees(-3.4891088),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.455166),
      Geo3DUtil::from_degrees(-3.4890108),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.455166),
      Geo3DUtil::from_degrees(-3.4889853),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.45516),
      Geo3DUtil::from_degrees(-3.48895),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.455166),
      Geo3DUtil::from_degrees(-3.488912),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.455177),
      Geo3DUtil::from_degrees(-3.4889014),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.455185),
      Geo3DUtil::from_degrees(-3.488893),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.45523),
      Geo3DUtil::from_degrees(-3.488927),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.455456),
      Geo3DUtil::from_degrees(-3.4890666),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(50.455467),
      Geo3DUtil::from_degrees(-3.48905),
    )?,
  ];
  GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points.clone())?;
  points.reverse();
  GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points)?;
  Ok(())
}

/// Check the negative X pole and the bounds of a ring that falls back to large-polygon indexing.
#[test]
fn test_lucene_8227() -> Result<()> {
  let points = vec![
    GeoPoint::new(&WGS84, -0.63542308910253, 0.9853722928232957)?,
    GeoPoint::new(&WGS84, 0.0, 0.0)?,
    GeoPoint::new(&WGS84, 0.45435018176633574, PI)?,
    GeoPoint::new(&WGS84, -0.375870856827283, 2.9129132647718414)?,
    GeoPoint::new(&WGS84, -1.2205765069413237, PI)?,
  ];
  let pd = PolygonDescription::new(points);
  let unquantized = GeoPoint::new(&WGS84, -3.1780051348770987E-74, -3.032608859187692)?;
  let standard =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&WGS84), &pd)?.unwrap();
  // The negative X pole must contribute to the Cartesian bounds.
  assert!(standard.is_within_vector(&WGS84.min_x_pole)?);
  let mut standard_bounds = XYZBounds::new();
  standard.get_bounds(&mut standard_bounds)?;
  let standard_solid =
    XYZSolidFactory::make_xyz_solid_from_bounds(Arc::clone(&WGS84), &standard_bounds)?;
  assert!(
    !standard.is_within_vector(&unquantized)? || standard_solid.is_within_vector(&unquantized)?
  );
  Ok(())
}

/// Check the pole, edge points and bounds before and after quantization.
#[test]
fn test_lucene_8227_case2() -> Result<()> {
  let points = vec![
    GeoPoint::new(&WGS84, -PI * 0.5, -1.0755217966112058)?,
    GeoPoint::new(&WGS84, -1.327365682666958, -2.9674513704178316)?,
    GeoPoint::new(&WGS84, 0.32288591161895097, PI)?,
    GeoPoint::new(&WGS84, 0.0, 0.0)?,
    GeoPoint::new(&WGS84, 0.2839194570254642, -1.2434404554202965)?,
  ];
  let pd = PolygonDescription::new(points);
  let unquantized = GeoPoint::new(&WGS84, 2.4457272005608357E-47, -3.1404077424936307)?;
  let quantized = GeoPoint::from_xyz(
    -1.0011181510675629,
    -0.001186236379718708,
    2.3309121299774915E-10,
  );
  let north_pole = GeoPoint::new(&WGS84, PI * 0.5, 0.0)?;
  let negative_x = GeoPoint::new(&WGS84, 0.0, PI)?;
  let positive_y = GeoPoint::new(&WGS84, 0.0, PI * 0.5)?;
  let test_point = GeoPoint::from_xyz(-0.074161727332972, 0.5686488061123504, 0.8178445379383386);
  let standard =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&WGS84), &pd)?.unwrap();
  // Check the poles and the reference point. For each of the original and
  // quantized samples, membership in the polygon must imply membership in its bounds.
  assert!(standard.is_within_vector(&negative_x)?);
  assert!(standard.is_within_vector(&test_point)?);
  assert!(standard.is_within_vector(&north_pole)?);
  assert!(standard.is_within_vector(&positive_y)?);
  let mut standard_bounds = XYZBounds::new();
  standard.get_bounds(&mut standard_bounds)?;
  let standard_solid =
    XYZSolidFactory::make_xyz_solid_from_bounds(Arc::clone(&WGS84), &standard_bounds)?;
  assert!(
    !standard.is_within_vector(&unquantized)? || standard_solid.is_within_vector(&unquantized)?
  );
  assert!(!standard.is_within_vector(&quantized)? || standard_solid.is_within_vector(&quantized)?);
  Ok(())
}

/// Compare edge membership and the Cartesian solid's relationship with both polygon representations.
#[test]
fn test_lucene_7642() -> Result<()> {
  let solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&WGS84),
    0.1845405855034623,
    0.2730694323646922,
    -1.398547277986495E-9,
    0.020766291030223535,
    0.7703937553371503,
    0.9977622932859774,
  )?;
  let edge1 = GeoPoint::from_xyz(
    0.1845405855034623,
    -1.398547277986495E-9,
    0.9806642352600131,
  );
  let edge2 = GeoPoint::from_xyz(0.1845405855034623, 0.020766291030223535, 0.9804458120424796);
  let edge3 = GeoPoint::from_xyz(0.2730694323646922, -1.398547277986495E-9, 0.959928047174481);
  let edge4 = GeoPoint::from_xyz(0.2730694323646922, 0.020766291030223535, 0.9597049045335464);
  let points = vec![
    GeoPoint::new(&WGS84, -1.2267098126036888, PI)?,
    GeoPoint::new(&WGS84, 0.2892272352400239, 0.017453291479645996)?,
    GeoPoint::new(&WGS84, -PI * 0.5, 1.6247683074702402E-201)?,
    GeoPoint::new(&WGS84, 0.6723906085905078, -3.0261581679831E-12)?,
  ];
  let pd = PolygonDescription::new(points);
  let shape =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&WGS84), &pd)?.unwrap();
  let pd_list = vec![pd];
  let large_shape = GeoPolygonFactory::make_large_geo_polygon(Arc::clone(&WGS84), &pd_list)?;
  let quantized = GeoPoint::from_xyz(
    0.24162356556559528,
    2.3309121299774915E-10,
    0.9682657049003708,
  );
  let unquantized = GeoPoint::new(&WGS84, 1.3262481806651818, 2.4457272005608357E-47)?;
  // The solid contains the sample even though the nearly parallel edges of
  // the polygon exclude it. Check the original and quantized coordinates.
  assert!(solid.is_within_vector(&unquantized)?);
  assert!(!large_shape.is_within_vector(&unquantized)?);
  assert!(!shape.is_within_vector(&unquantized)?);
  assert!(!shape.is_within_vector(&quantized)?);
  assert_eq!(
    shape.is_within_vector(&edge1)?,
    large_shape.is_within_vector(&edge1)?
  );
  assert_eq!(
    shape.is_within_vector(&edge2)?,
    large_shape.is_within_vector(&edge2)?
  );
  assert_eq!(
    shape.is_within_vector(&edge3)?,
    large_shape.is_within_vector(&edge3)?
  );
  assert_eq!(
    shape.is_within_vector(&edge4)?,
    large_shape.is_within_vector(&edge4)?
  );
  // Both decompositions must classify the solid the same way.
  let intersection = solid.get_relationship(&shape)?;
  let large_intersection = solid.get_relationship(&large_shape)?;
  assert_eq!(intersection, large_intersection);
  Ok(())
}

/// Compare crossings near the plane through an arbitrary interior test point.
#[test]
fn test_complex_polygon_plane_outside_world() -> Result<()> {
  let points = vec![
    GeoPoint::new(&SPHERE, -0.5, -0.5)?,
    GeoPoint::new(&SPHERE, -0.5, 0.5)?,
    GeoPoint::new(&SPHERE, 0.5, 0.5)?,
    GeoPoint::new(&SPHERE, 0.5, -0.5)?,
  ];
  let polygon = GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points.clone())?.unwrap();
  let large_polygon = GeoComplexPolygon::new(
    Arc::clone(&SPHERE),
    vec![points],
    GeoPoint::new(&SPHERE, 0.25, 0.0)?,
    true,
  )?;
  let point1 = GeoPoint::new(&SPHERE, 0.0, 1e-8)?;
  assert_eq!(
    polygon.is_within_vector(&point1)?,
    large_polygon.is_within_vector(&point1)?
  );
  let point1 = GeoPoint::new(&SPHERE, 0.0, 1e-5)?;
  assert_eq!(
    polygon.is_within_vector(&point1)?,
    large_polygon.is_within_vector(&point1)?
  );
  // The intermediate offset exposed the crossing error with this reference pole.
  let point1 = GeoPoint::new(&SPHERE, 0.0, 1e-7)?;
  assert_eq!(
    polygon.is_within_vector(&point1)?,
    large_polygon.is_within_vector(&point1)?
  );
  Ok(())
}

/// Check the Z plane, a numerically identical point and the X plane.
#[test]
fn test_complex_polygon_degenerated_vector() -> Result<()> {
  let points = vec![
    GeoPoint::new(&SPHERE, -0.5, -0.5)?,
    GeoPoint::new(&SPHERE, -0.5, 0.5)?,
    GeoPoint::new(&SPHERE, 0.5, 0.5)?,
    GeoPoint::new(&SPHERE, 0.5, -0.5)?,
  ];
  let polygon = GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points.clone())?.unwrap();
  let large_polygon = GeoComplexPolygon::new(
    Arc::clone(&SPHERE),
    vec![points],
    GeoPoint::new(&SPHERE, 0.0, 0.0)?,
    true,
  )?;
  // This offset allows travel in the equatorial plane.
  let point1 = GeoPoint::new(&SPHERE, 0.0, 1e-5)?;
  assert_eq!(
    polygon.is_within_vector(&point1)?,
    large_polygon.is_within_vector(&point1)?
  );
  // At this separation the point is numerically identical to the reference.
  let point2 = GeoPoint::new(&SPHERE, 0.0, 1e-13)?;
  assert_eq!(
    polygon.is_within_vector(&point2)?,
    large_polygon.is_within_vector(&point2)?
  );
  // The nearly equal X coordinates exercise the fixed-X traversal.
  let point3 = GeoPoint::new(&SPHERE, 0.0, 1e-6)?;
  assert_eq!(
    polygon.is_within_vector(&point3)?,
    large_polygon.is_within_vector(&point3)?
  );
  Ok(())
}

/// Count above and below crossings that occur on different edges.
#[test]
fn test_above_below_crossing_different_edges() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-5.066128831305991),
      Geo3DUtil::from_degrees(130.846821906638),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(21.75703481126756),
      Geo3DUtil::from_degrees(134.5635278421427),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(44.5755831677161),
      Geo3DUtil::from_degrees(156.31803093908155),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(8.860146581178396E-33),
      Geo3DUtil::from_degrees(0.0),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&SPHERE),
    std::slice::from_ref(&description),
  )?;
  let point1 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(1.3353777223310798E-11),
    Geo3DUtil::from_degrees(-15.37308034708334),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point1)?,
    large_polygon.is_within_vector(&point1)?
  );
  Ok(())
}

/// Count a below crossing at a shared vertex only once.
#[test]
fn test_below_crossing_twice_edge_point() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.17652184258966092),
      Geo3DUtil::from_degrees(162.9024012378976),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.009075185910497524),
      Geo3DUtil::from_degrees(162.56882659034474),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(1.6235907240799453E-189),
      Geo3DUtil::from_degrees(162.52932263918404),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.2154890860855618),
      Geo3DUtil::from_degrees(162.17731099253956),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&SPHERE),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-6.782152464351765E-11),
    Geo3DUtil::from_degrees(91.60559215160585),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}

// Compare simple and large polygon membership for the following regression rings.
// Each test keeps the original vertex order and point precision.
/// Compare the two representations near the prime meridian for a ring reaching high southern latitudes.
#[test]
fn test_lucene_8245() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-83.117346007187),
      Geo3DUtil::from_degrees(-70.19447784626787),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(2.8E-322),
      Geo3DUtil::from_degrees(0.0),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(7.994601469571884),
      Geo3DUtil::from_degrees(-139.99870438810106),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-18.500141088122664),
      Geo3DUtil::from_degrees(-143.14292702670522),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-35.42942085357812),
      Geo3DUtil::from_degrees(-158.7373186858464),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&SPHERE),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(12.282452091883385),
    Geo3DUtil::from_degrees(-1.91633079336513E-11),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}

/// Probe a point near both the equator and the prime meridian.
#[test]
fn test_lucene_8245_case2() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-26.833721534785912),
      Geo3DUtil::from_degrees(5.512285089810178),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-16.085163683089583),
      Geo3DUtil::from_degrees(12.13983320542565),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-9.167423203860656),
      Geo3DUtil::from_degrees(4.868755337835201),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-5.261747514529465),
      Geo3DUtil::from_degrees(0.0),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-21.362181191487718),
      Geo3DUtil::from_degrees(-15.696549288211289),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&SPHERE),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-1.6915596606526662E-292),
    Geo3DUtil::from_degrees(-6.994273817216168E-11),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}

/// Check the opposite side of the globe just west of the date line.
#[test]
fn test_lucene_8245_case3() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(8.828705232593283),
      Geo3DUtil::from_degrees(144.76249846857021),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-8.5E-322),
      Geo3DUtil::from_degrees(166.00162989841027),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(64.92565566857392),
      Geo3DUtil::from_degrees(157.03429484830787),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(39.10241638996957),
      Geo3DUtil::from_degrees(108.64696979831984),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(20.471658760034586),
      Geo3DUtil::from_degrees(102.54234512410089),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&SPHERE),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(7.627654408067997E-11),
    Geo3DUtil::from_degrees(179.9999999999998),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}

/// Check the southern hemisphere with a longitude just below zero.
#[test]
fn test_lucene_8245_case4() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-10.354090605548162),
      Geo3DUtil::from_degrees(-3.728795716978514),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(0.05602723926521642),
      Geo3DUtil::from_degrees(-137.97868338527985),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-76.2471400450585),
      Geo3DUtil::from_degrees(-113.87317441507611),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-89.9999999991684),
      Geo3DUtil::from_degrees(-162.64032677742279),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-89.99999999999997),
      Geo3DUtil::from_degrees(179.9999999999998),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&SPHERE),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-39.178517830976105),
    Geo3DUtil::from_degrees(-1.2862855990004445E-10),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}

/// Use a subnormal latitude to exercise the equatorial boundary.
#[test]
fn test_lucene_8251() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-51.43541696593334),
      Geo3DUtil::from_degrees(135.63207358036593),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-58.984559858566556),
      Geo3DUtil::from_degrees(113.00782694696038),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-3.68E-321),
      Geo3DUtil::from_degrees(0.0),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-7.382056816201731),
      Geo3DUtil::from_degrees(-66.33598777585381),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-51.43541696593334),
      Geo3DUtil::from_degrees(135.63207358036593),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&WGS84), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&WGS84),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &WGS84,
    Geo3DUtil::from_degrees(1.98E-321),
    Geo3DUtil::from_degrees(0.005183505059185348),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}

/// Compare membership just east of the date line and south of the equator.
#[test]
fn test_lucene_8257() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-8.35317290232106),
      Geo3DUtil::from_degrees(12.9610296281349),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-3.990004427754539),
      Geo3DUtil::from_degrees(15.448601008878832),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(0.2308875600810982),
      Geo3DUtil::from_degrees(22.375905319231205),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(30.10483127471788),
      Geo3DUtil::from_degrees(-13.473550791109867),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(33.07441476406424),
      Geo3DUtil::from_degrees(-17.854443360411242),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(4.688559453373203E-11),
      Geo3DUtil::from_degrees(-3.928621142543736E-11),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-5.546974900361278E-104),
      Geo3DUtil::from_degrees(0.0),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&WGS84), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&WGS84),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &WGS84,
    Geo3DUtil::from_degrees(-9.638811778842766E-12),
    Geo3DUtil::from_degrees(-179.99999999999997),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}

/// Check a subnormal longitude just north of the equator.
#[test]
fn test_lucene_8258() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(2.457524007073783E-4),
      Geo3DUtil::from_degrees(0.004541088101890366),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(0.0011493732122651466),
      Geo3DUtil::from_degrees(0.003771467014711204),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(0.002208372357731988),
      Geo3DUtil::from_degrees(0.003975546116981415),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(0.0014120274287707404),
      Geo3DUtil::from_degrees(0.0010780690991920934),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(2.8E-322),
      Geo3DUtil::from_degrees(0.0),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-3.4191957123300967E-4),
      Geo3DUtil::from_degrees(7.486881020702663E-4),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.0032334745041058812),
      Geo3DUtil::from_degrees(-8.981008225032098E-4),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&SPHERE),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(2.104316138623836E-4),
    Geo3DUtil::from_degrees(1.413E-321),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}

/// Both representations must exclude this point near the date line.
#[test]
fn test_lucene_8266_case1() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-4.965517818537545E-11),
      Geo3DUtil::from_degrees(-6.35093158794635E-11),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(3.113E-321),
      Geo3DUtil::from_degrees(0.0),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(18.46706692248612),
      Geo3DUtil::from_degrees(-60.23538585411111),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-25.988383239097754),
      Geo3DUtil::from_degrees(162.37100340450482),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&SPHERE),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(2.4432260684194717E-11),
    Geo3DUtil::from_degrees(-179.99999999999974),
  )?;
  assert!(!polygon.is_within_vector(&point)?);
  assert!(!large_polygon.is_within_vector(&point)?);
  Ok(())
}

/// Check exclusion on the southern side of the equator near the date line.
#[test]
fn test_lucene_8266_case2() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-42.25131029665893),
      Geo3DUtil::from_degrees(7.885596306952593),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-6.829581354691802),
      Geo3DUtil::from_degrees(1.5412637897085604),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(27.583811665797796),
      Geo3DUtil::from_degrees(34.03338913004999),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(5.7E-322),
      Geo3DUtil::from_degrees(0.0),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(7.132883127401669E-11),
      Geo3DUtil::from_degrees(-8.854664233194431E-12),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(15.679563923063258),
      Geo3DUtil::from_degrees(-40.20723013296905),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&WGS84), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&WGS84),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &WGS84,
    Geo3DUtil::from_degrees(-8.474427850967216E-12),
    Geo3DUtil::from_degrees(-179.99999999999983),
  )?;
  assert!(!polygon.is_within_vector(&point)?);
  assert!(!large_polygon.is_within_vector(&point)?);
  Ok(())
}

/// Both representations must exclude the point close to the origin.
#[test]
fn test_lucene_8266_case3() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(7.286530349760722),
      Geo3DUtil::from_degrees(-98.38897266664411),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-7.410435277740526),
      Geo3DUtil::from_degrees(-169.07259176302364),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-8.136646215781618E-123),
      Geo3DUtil::from_degrees(-180.0),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-1.298973436027626E-10),
      Geo3DUtil::from_degrees(-179.9999999999438),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-52.84327866278771),
      Geo3DUtil::from_degrees(66.2759716901292),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&WGS84), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&WGS84),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &WGS84,
    Geo3DUtil::from_degrees(2.694960611439045E-11),
    Geo3DUtil::from_degrees(3.4279315107728157E-122),
  )?;
  assert!(!polygon.is_within_vector(&point)?);
  assert!(!large_polygon.is_within_vector(&point)?);
  Ok(())
}

/// Both coordinates of the test point are the same negative subnormal value.
#[test]
fn test_lucene_8276_case1() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-1.592702733911458E-5),
      Geo3DUtil::from_degrees(1.0517792672527197E-4),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(2.5741558803919037E-5),
      Geo3DUtil::from_degrees(1.0324192726355287E-4),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(7.192932029677136E-5),
      Geo3DUtil::from_degrees(7.879018764391666E-5),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(9.400459451570553E-24),
      Geo3DUtil::from_degrees(0.0),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-6.508699856255637E-5),
      Geo3DUtil::from_degrees(3.50020551583809E-5),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&SPHERE),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-1.13E-321),
    Geo3DUtil::from_degrees(-1.13E-321),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}

/// Check a small ring with the test point just below the equator.
#[test]
fn test_lucene_8276_case2() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.08922986460239596),
      Geo3DUtil::from_degrees(0.05925400271049228),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.07813330646578831),
      Geo3DUtil::from_degrees(0.07309863706879852),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.07715685640120272),
      Geo3DUtil::from_degrees(0.07411491387725304),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-2.8E-322),
      Geo3DUtil::from_degrees(0.0),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(0.06774540608427036),
      Geo3DUtil::from_degrees(-0.005013788374470427),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(0.051577774969906794),
      Geo3DUtil::from_degrees(-0.09349862417147398),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.02537375818592368),
      Geo3DUtil::from_degrees(-0.10359306491815146),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&SPHERE),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-2.5357127427108625E-98),
    Geo3DUtil::from_degrees(9.020991048228685E-4),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}

/// Compare membership with a positive subnormal latitude.
#[test]
fn test_lucene_8276_case3() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-0.001073608118084019),
      Geo3DUtil::from_degrees(2.693381024483753E-4),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-2.6378130512803985E-4),
      Geo3DUtil::from_degrees(1.5848404608659423E-4),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-6.4697719116416E-4),
      Geo3DUtil::from_degrees(8.981079660799132E-4),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(4.193687767358618E-4),
      Geo3DUtil::from_degrees(-7.934854852157693E-5),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(8.013660459916381E-131),
      Geo3DUtil::from_degrees(0.0),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(3.2057826073172334E-4),
      Geo3DUtil::from_degrees(-3.968797970346633E-4),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&SPHERE),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(5.7E-322),
    Geo3DUtil::from_degrees(-2.394808631784144E-4),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}

/// Check the ellipsoid with a subnormal longitude and a small positive latitude.
#[test]
fn test_lucene_8281() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-2.2317525568506174E-4),
      Geo3DUtil::from_degrees(3.7802835214482185E-4),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-1.6165398092423463E-4),
      Geo3DUtil::from_degrees(9.213211597434869E-4),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(2.233228342998425E-4),
      Geo3DUtil::from_degrees(0.0011294949688719308),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(0.0011348087623821073),
      Geo3DUtil::from_degrees(2.3315178103634778E-4),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(4.244E-321),
      Geo3DUtil::from_degrees(0.0),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-7.22912116319714E-4),
      Geo3DUtil::from_degrees(-8.996322151054578E-4),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-2.2317525568506174E-4),
      Geo3DUtil::from_degrees(3.7802835214482185E-4),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&WGS84), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&WGS84),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &WGS84,
    Geo3DUtil::from_degrees(2.855059835503825E-4),
    Geo3DUtil::from_degrees(-1.7E-321),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}

/// The bounds were checked separately. This regression isolates membership on the date line.
#[test]
fn test_lucene_8280() -> Result<()> {
  let points = vec![
    GeoPoint::new(&WGS84, -0.914670478121684, 2.4457272005608357E-47)?,
    GeoPoint::new(&WGS84, -0.737919215699403, -1.0814374159521924)?,
    GeoPoint::new(&WGS84, -0.2581712131420987, -PI)?,
    GeoPoint::new(&WGS84, -0.40516490647074055, 2.4457272005608357E-47)?,
    GeoPoint::new(&WGS84, 2.4457272005608357E-47, -0.6244585784444767)?,
  ];
  let description = PolygonDescription::new(points);
  // This ring may cross itself near latitude -0.91 and longitude 0.
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&WGS84),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(&WGS84, 0.16367268756896675, -PI)?;
  assert!(!large_polygon.is_within_vector(&point)?);
  Ok(())
}

/// Check a ring near the date line against a point far outside its longitude range.
#[test]
fn test_lucene_8337() -> Result<()> {
  let points = vec![
    GeoPoint::new(&WGS84, 1.4379241972924144E-5, -3.141520309370815)?,
    GeoPoint::new(&WGS84, -1.858900171939205E-5, -3.1415059739464217)?,
    GeoPoint::new(&WGS84, 2.7071641284581073E-5, -3.141469177092562)?,
    GeoPoint::new(&WGS84, 8.285235549000288E-5, -3.1414967545451287)?,
    GeoPoint::new(&WGS84, -8.956596846349593E-303, -3.1415926535897922)?,
  ];
  let description = PolygonDescription::new(points);
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&WGS84),
    std::slice::from_ref(&description),
  )?;
  let small_polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&WGS84), &description)?
      .unwrap();
  let the_point = GeoPoint::new(&WGS84, -6.499661194605612E-10, -2.0286460544410216)?;
  println!(
    "large inset: {}",
    large_polygon.is_within_vector(&the_point)?
  );
  assert_eq!(
    large_polygon.is_within_vector(&the_point)?,
    small_polygon.is_within_vector(&the_point)?
  );
  Ok(())
}

/// The large polygon alone must exclude this point at longitude 180 degrees.
#[test]
fn test_lucene_8444() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-67.68132244526963),
      Geo3DUtil::from_degrees(0.0),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(-88.11137674490907),
      Geo3DUtil::from_degrees(-1.2477695347678826E-95),
    )?,
    GeoPoint::new(
      &WGS84,
      Geo3DUtil::from_degrees(7.009654350320916),
      Geo3DUtil::from_degrees(1.7059188343238906E-9),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&WGS84),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &WGS84,
    Geo3DUtil::from_degrees(-61.73229670194638),
    Geo3DUtil::from_degrees(180.0),
  )?;
  assert!(!large_polygon.is_within_vector(&point)?);
  Ok(())
}

/// Compare membership near the date line with a ring lying near the origin.
#[test]
fn test_lucene_8445() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-17.397683785381247),
      Geo3DUtil::from_degrees(32.18017946378854),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-9.870219317504647),
      Geo3DUtil::from_degrees(49.51018758330871),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(33.90553510354402),
      Geo3DUtil::from_degrees(58.77903721991479),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(9.363173880050821),
      Geo3DUtil::from_degrees(2.640604559432277),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(8.853669066894417E-11),
      Geo3DUtil::from_degrees(3.1673235739886286E-10),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-5.7E-322),
      Geo3DUtil::from_degrees(0.0),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(5.99784517213369E-7),
      Geo3DUtil::from_degrees(4.820339742500488E-5),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&SPHERE),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-5.021400461974724E-11),
    Geo3DUtil::from_degrees(179.99999999999983),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}

/// Compare membership near the date line with several vertices close to the origin.
#[test]
fn test_lucene_8451() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-24.093993739745027),
      Geo3DUtil::from_degrees(-2.5185339401969213),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(8.828539494442529E-27),
      Geo3DUtil::from_degrees(0.0),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-8.321407453133E-11),
      Geo3DUtil::from_degrees(5.495998489568957E-11),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(1.0260761462208114E-10),
      Geo3DUtil::from_degrees(2.7174659198424288E-11),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(16.934529875343244),
      Geo3DUtil::from_degrees(88.32137548549387),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(39.919704493657484),
      Geo3DUtil::from_degrees(-87.97237709688223),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(34.91204903885665),
      Geo3DUtil::from_degrees(-88.0876897472551),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&SPHERE),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-5.021400461974724E-11),
    Geo3DUtil::from_degrees(179.99999999999983),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}

/// Check that a tiny ring and its large-polygon representation agree far from the ring.
#[test]
fn test_lucene_8512() -> Result<()> {
  let points = vec![
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-67.85799140154762),
      Geo3DUtil::from_degrees(35.4190030282028),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-67.85786846162631),
      Geo3DUtil::from_degrees(35.420218772379776),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-67.85786846168897),
      Geo3DUtil::from_degrees(35.42021877254679),
    )?,
    GeoPoint::new(
      &SPHERE,
      Geo3DUtil::from_degrees(-67.85786846168025),
      Geo3DUtil::from_degrees(35.420218772734266),
    )?,
  ];
  let description = PolygonDescription::new(points);
  let polygon =
    GeoPolygonFactory::make_geo_polygon_from_description(Arc::clone(&SPHERE), &description)?
      .unwrap();
  let large_polygon = GeoPolygonFactory::make_large_geo_polygon(
    Arc::clone(&SPHERE),
    std::slice::from_ref(&description),
  )?;
  let point = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-5.021400461974724E-11),
    Geo3DUtil::from_degrees(179.99999999999983),
  )?;
  assert_eq!(
    polygon.is_within_vector(&point)?,
    large_polygon.is_within_vector(&point)?
  );
  Ok(())
}
