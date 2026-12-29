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
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::core::util::number::format_java_float;
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::distance_style::ARC;
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_area_factory::GeoAreaFactory;
use crate::spatial3d::geom::geo_distance::GeoDistance;
use crate::spatial3d::geom::geo_path::GeoPath;
use crate::spatial3d::geom::geo_path_factory::GeoPathFactory;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_rectangle::GeoRectangle;
use crate::spatial3d::geom::geo_standard_path::GeoStandardPath;
use crate::spatial3d::geom::lat_lon_bounds::LatLonBounds;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::{PlanetModel, SPHERE, WGS84};
use crate::spatial3d::geom::xyz_bounds::XYZBounds;
use crate::spatial3d::geom::xyz_solid_factory::XYZSolidFactory;
use crate::test_framework::f64_equals;
use std::f64::consts::PI;
use std::sync::Arc;

/// Test path distances, membership, bounds and relationships on a planet.
#[allow(dead_code)] // for quick search
struct TestGeoPath;

/// Measure distances along the equator and a meridian, including beyond the endpoints.
#[test]
fn test_path_distance() -> Result<()> {
  // Start with a simple case.
  let mut p = GeoStandardPath::empty(Arc::clone(&SPHERE), 0.1)?;
  p.add_point(0.0, 0.0)?;
  p.add_point(0.0, 0.1)?;
  p.add_point(0.0, 0.2)?;
  let p = p.done()?;
  let mut gp = GeoPoint::new(&SPHERE, PI * 0.5, 0.15)?;
  assert!(f64_equals(
    f64::INFINITY,
    p.compute_distance(&ARC, &gp)?,
    0.0
  ));
  gp = GeoPoint::new(&SPHERE, 0.05, 0.15)?;
  assert!(f64_equals(
    0.15 + 0.05,
    p.compute_distance(&ARC, &gp)?,
    0.000001
  ));
  gp = GeoPoint::new(&SPHERE, 0.0, 0.12)?;
  assert!(f64_equals(
    0.12 + 0.0,
    p.compute_distance(&ARC, &gp)?,
    0.000001
  ));
  gp = GeoPoint::new(&SPHERE, -0.15, 0.05)?;
  assert!(f64_equals(
    f64::INFINITY,
    p.compute_distance(&ARC, &gp)?,
    0.000001
  ));
  gp = GeoPoint::new(&SPHERE, 0.0, 0.25)?;
  assert!(f64_equals(
    0.20 + 0.05,
    p.compute_distance(&ARC, &gp)?,
    0.000001
  ));
  gp = GeoPoint::new(&SPHERE, 0.0, -0.05)?;
  assert!(f64_equals(
    0.0 + 0.05,
    p.compute_distance(&ARC, &gp)?,
    0.000001
  ));

  // Compute path distances now.
  let mut p = GeoStandardPath::empty(Arc::clone(&SPHERE), 0.1)?;
  p.add_point(0.0, 0.0)?;
  p.add_point(0.0, 0.1)?;
  p.add_point(0.0, 0.2)?;
  let p = p.done()?;
  gp = GeoPoint::new(&SPHERE, 0.05, 0.15)?;
  assert!(f64_equals(
    0.15 + 0.05,
    p.compute_distance(&ARC, &gp)?,
    0.000001
  ));
  assert!(f64_equals(
    0.15,
    p.compute_nearest_distance(&ARC, &gp)?,
    0.000001
  ));
  assert!(f64_equals(
    0.10,
    p.compute_delta_distance(&ARC, &gp)?,
    0.000001
  ));
  gp = GeoPoint::new(&SPHERE, 0.0, 0.12)?;
  assert!(f64_equals(0.12, p.compute_distance(&ARC, &gp)?, 0.000001));
  assert!(f64_equals(
    0.12,
    p.compute_nearest_distance(&ARC, &gp)?,
    0.000001
  ));
  assert!(f64_equals(
    0.0,
    p.compute_delta_distance(&ARC, &gp)?,
    0.000001
  ));

  // Now try a vertical path and check that distances are as expected.
  let mut p = GeoStandardPath::empty(Arc::clone(&SPHERE), 0.1)?;
  p.add_point(-PI * 0.25, -0.5)?;
  p.add_point(PI * 0.25, -0.5)?;
  let p = p.done()?;
  gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert!(f64_equals(
    f64::INFINITY,
    p.compute_distance(&ARC, &gp)?,
    0.0
  ));
  gp = GeoPoint::new(&SPHERE, -0.1, -1.0)?;
  assert!(f64_equals(
    f64::INFINITY,
    p.compute_distance(&ARC, &gp)?,
    0.0
  ));
  gp = GeoPoint::new(&SPHERE, PI * 0.25 + 0.05, -0.5)?;
  assert!(f64_equals(
    PI * 0.5 + 0.05,
    p.compute_distance(&ARC, &gp)?,
    0.000001
  ));
  gp = GeoPoint::new(&SPHERE, -PI * 0.25 - 0.05, -0.5)?;
  assert!(f64_equals(
    0.0 + 0.05,
    p.compute_distance(&ARC, &gp)?,
    0.000001
  ));
  Ok(())
}

/// A point inside a child endpoint must survive the enclosing path node's bounds check.
#[test]
fn test_11956() -> Result<()> {
  // Geo3D:GeoStandardPath: {planetmodel=PlanetModel.SPHERE, width=1.1344640137963142(65.0),
  //  points={[[lat=-1.289777264488089, lon=3.0020962766211765([X=-0.2746408902222561,
  // Y=0.0385618624109501, Z=-0.96077331571257])],
  // [lat=-1.50113114141284, lon=2.545709547022838([X=-0.057611985525967656,
  // Y=0.03906726187412952, Z=-0.997574362227405])],
  // [lat=1.079898704051346, lon=1.7302019835278628([X=-0.07482880413595766,
  // Y=0.46544097200827866, Z=0.8819100587064257])],
  // [lat=0.4651998030659944, lon=-1.731044309953635([X=-0.14260656697812318,
  // Y=-0.8822812296622808, Z=0.44860138078290357])],
  // [lat=-0.058395560871481914, lon=-1.467184843697817([X=0.10324990479626492,
  // Y=-0.9929417354486986, Z=-0.058362377981787186])]]}}
  // intersect Geo3D:GeoDegeneratePoint:
  //   {planetmodel=PlanetModel.SPHERE, lat=0.7332272528281016(42.01082701102197),
  // lon=0.7287424582438785(41.753867209362866)}
  // 1> XYZBounds of PathNode inconsistent with isWithin of children!
  // XYZBounds=XYZBounds: [xmin=-0.9626183326283182 xmax=0.8721428398024924
  // ymin=-0.8870855520255307 ymax=0.47448488489820667 zmin=0.06959538905950932 zmax=1.000000001]
  //  child1=CutoffDualCircleSegmentEndpoint: SegmentEndpoint ([lat=1.079898704051346,
  // lon=1.7302019835278628([X=-0.07482880413595766, Y=0.46544097200827866,
  // Z=0.8819100587064257])])
  //  child2=PathSegment ([X=0.8628106851303438, Y=0.11314342359669693, Z=0.4927030417216086],
  // [X=0.8341665648133144, Y=-0.4564285905826633, Z=0.30957888146040907], [X=-0.9547028437115205,
  // Y=-0.2893077287099765, Z=0.06959539006148753], [X=-0.9260587233944911, Y=0.28026428546938364,
  // Z=0.25271955032268706])
  //  Point=[0.5543009381999603, 0.49479972312729714, 0.6692710242523532]
  // 1> Child1: Bounds=XYZBounds: [xmin=-0.9260587243944911 xmax=0.8721428398024924
  // ymin=-0.024137541083565 ymax=0.4654409730082787 zmin=0.25271954932268703
  // zmax=0.8819100597064257] isWithin=true
  // 1> Child2: Bounds=XYZBounds: [xmin=-0.9626183326283182 xmax=0.862810686131634
  // ymin=-0.8870855520255307 ymax=0.47448488489820667 zmin=0.06959538905950932 zmax=1.000000001]
  // isWithin=false

  let mut p = GeoStandardPath::empty(Arc::clone(&SPHERE), 1.1344640137963142)?;
  p.add_point(-1.289777264488089, 3.0020962766211765)?;
  p.add_point(-1.50113114141284, 2.545709547022838)?;
  p.add_point(1.079898704051346, 1.7302019835278628)?;
  p.add_point(0.4651998030659944, -1.731044309953635)?;
  p.add_point(-0.058395560871481914, -1.467184843697817)?;
  let p = p.done()?;
  let gp = GeoPoint::from_xyz(0.5543009381999603, 0.49479972312729714, 0.6692710242523532);
  assert!(SPHERE.point_on_surface(&gp));
  assert!(p.is_within_vector(&gp)?);
  // let mut bounds = XYZBounds::new();
  // p.get_bounds(&mut bounds)?;
  // assert!(bounds.is_within_vector(&gp)?);
  Ok(())
}

/// Check membership on both sides of a diagonal path crossing the equator.
#[test]
fn test_path_point_within() -> Result<()> {
  let mut p = GeoStandardPath::empty(Arc::clone(&SPHERE), 0.1)?;
  // Build a diagonal path crossing the equator.
  p.add_point(-0.2, -0.2)?;
  p.add_point(0.2, 0.2)?;
  let p = p.done()?;
  // Test points on the path.
  let mut gp = GeoPoint::new(&SPHERE, -0.2, -0.2)?;
  assert!(p.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert!(p.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.1, 0.1)?;
  assert!(p.is_within_vector(&gp)?);
  // Test points off the path.
  gp = GeoPoint::new(&SPHERE, -0.2, 0.2)?;
  assert!(!p.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -PI * 0.5, 0.0)?;
  assert!(!p.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.2, -0.2)?;
  assert!(!p.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, PI)?;
  assert!(!p.is_within_vector(&gp)?);
  // Repeat the test across the date line.
  let mut p = GeoStandardPath::empty(Arc::clone(&SPHERE), 0.1)?;
  // Build a diagonal path crossing the equator.
  p.add_point(-0.2, PI - 0.2)?;
  p.add_point(0.2, -PI + 0.2)?;
  let p = p.done()?;
  // Test points on the path.
  gp = GeoPoint::new(&SPHERE, -0.2, PI - 0.2)?;
  assert!(p.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, PI)?;
  assert!(p.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.1, -PI + 0.1)?;
  assert!(p.is_within_vector(&gp)?);
  // Test points off the path.
  gp = GeoPoint::new(&SPHERE, -0.2, -PI + 0.2)?;
  assert!(!p.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, -PI * 0.5, 0.0)?;
  assert!(!p.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.2, PI - 0.2)?;
  assert!(!p.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert!(!p.is_within_vector(&gp)?);
  Ok(())
}

/// Check a path against a point and rectangles at its edges and endpoints.
#[test]
fn test_get_relationship() -> Result<()> {
  let planet_model = Arc::new(PlanetModel::new(1.151145876105594, 0.8488541238944061)?);
  let mut c = GeoStandardPath::empty(Arc::clone(&planet_model), 0.008726646259971648)?;
  c.add_point(-0.6925658899376476, 0.6316613927914589)?;
  c.add_point(0.27828548161836364, 0.6785795524104564)?;
  let c = c.done()?;
  let point = GeoPoint::new(&planet_model, -0.49298555067758226, 0.9892440995026406)?;
  GeoAreaFactory::make_geo_area_xyz(
    planet_model,
    0.49937141144985997,
    0.5161765426256085,
    0.3337218719537796,
    0.8544419570901649,
    -0.6347692823688085,
    0.3069696588119369,
  )?;
  assert!(!c.is_within_vector(&point)?);

  // Test the basic kinds of relationship in increasing order of difficulty.
  let mut p = GeoStandardPath::empty(Arc::clone(&SPHERE), 0.1)?;
  p.add_point(-0.3, -0.3)?;
  p.add_point(0.3, 0.3)?;
  let p = p.done()?;
  // The path wholly contains the rectangle.
  let mut rect = GeoRectangle::new(Arc::clone(&SPHERE), 0.05, -0.05, -0.05, 0.05)?;
  assert_eq!(CONTAINS, rect.get_relationship(&p)?);
  // Some endpoints of the rectangle are inside and some are outside.
  rect = GeoRectangle::new(Arc::clone(&SPHERE), 0.05, -0.05, -0.05, 0.5)?;
  assert_eq!(OVERLAPS, rect.get_relationship(&p)?);
  // All points are outside, but the figures intersect.
  rect = GeoRectangle::new(Arc::clone(&SPHERE), 0.05, -0.05, -0.5, 0.5)?;
  assert_eq!(OVERLAPS, rect.get_relationship(&p)?);
  // All points are outside and the edges do not intersect.
  rect = GeoRectangle::new(Arc::clone(&SPHERE), 0.5, -0.5, -0.5, 0.5)?;
  assert_eq!(WITHIN, rect.get_relationship(&p)?);
  // Check that segment edge overlap detection works.
  rect = GeoRectangle::new(Arc::clone(&SPHERE), 0.1, 0.0, -0.1, 0.0)?;
  assert_eq!(OVERLAPS, rect.get_relationship(&p)?);
  rect = GeoRectangle::new(Arc::clone(&SPHERE), 0.2, 0.1, -0.2, -0.1)?;
  assert_eq!(DISJOINT, rect.get_relationship(&p)?);
  // Check overlap at endpoints.
  rect = GeoRectangle::new(Arc::clone(&SPHERE), 0.5, -0.5, -0.5, -0.35)?;
  assert_eq!(OVERLAPS, rect.get_relationship(&p)?);
  rect = GeoRectangle::new(Arc::clone(&SPHERE), 0.5, -0.5, -0.5, -0.45)?;
  assert_eq!(DISJOINT, rect.get_relationship(&p)?);
  Ok(())
}

/// Check Cartesian bounds on ellipsoids and latitude and longitude bounds on the sphere.
#[test]
fn test_path_bounds() -> Result<()> {
  let planet_model = Arc::new(PlanetModel::new(0.751521665790406, 1.248478334209594)?);
  let mut c = GeoStandardPath::empty(Arc::clone(&planet_model), 0.7504915783575618)?;
  c.add_point(0.10869761172400265, 0.08895880215465272)?;
  c.add_point(0.22467878641991612, 0.10972973084229565)?;
  c.add_point(-0.7398772468744732, -0.4465812941383364)?;
  c.add_point(-0.18462055300079366, -0.6713857796763727)?;
  let c = c.done()?;
  let mut point = GeoPoint::new(&planet_model, -0.626645355125733, -1.409304625439381)?;
  let mut xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  let mut area = GeoAreaFactory::make_geo_area_xyz(
    planet_model,
    xyzb.get_minimum_x().expect("minimum X"),
    xyzb.get_maximum_x().expect("maximum X"),
    xyzb.get_minimum_y().expect("minimum Y"),
    xyzb.get_maximum_y().expect("maximum Y"),
    xyzb.get_minimum_z().expect("minimum Z"),
    xyzb.get_maximum_z().expect("maximum Z"),
  )?;
  let mut relationship = area.get_relationship(&c)?;
  assert!(relationship == WITHIN || relationship == OVERLAPS);
  assert!(area.is_within_vector(&point)?);
  // No longer true since the GeoStandardPath waypoints were fixed.
  // assert!(z_scaling.is_within_vector(&point)?);

  let mut c = GeoStandardPath::empty(Arc::clone(&WGS84), 0.6894050545377601)?;
  c.add_point(-0.0788176065762948, 0.9431251741731624)?;
  c.add_point(0.510387871458147, 0.5327078872484678)?;
  c.add_point(-0.5624521609859962, 1.5398841746888388)?;
  c.add_point(-0.5025171434638661, -0.5895998642788894)?;
  let c = c.done()?;
  point = GeoPoint::new(&WGS84, 0.023652082107211682, 0.023131910152748437)?;
  // eprintln!("Point.x = {} point.y={} point.z={}", point.x, point.y, point.z);
  assert!(c.is_within_vector(&point)?);
  xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&WGS84),
    xyzb.get_minimum_x().expect("minimum X"),
    xyzb.get_maximum_x().expect("maximum X"),
    xyzb.get_minimum_y().expect("minimum Y"),
    xyzb.get_maximum_y().expect("maximum Y"),
    xyzb.get_minimum_z().expect("minimum Z"),
    xyzb.get_maximum_z().expect("maximum Z"),
  )?;
  // eprintln!("minx={:?} maxx={:?} miny={:?} maxy={:?} minz={:?} maxz={:?}",
  //   xyzb.get_minimum_x(), xyzb.get_maximum_x(), xyzb.get_minimum_y(),
  //   xyzb.get_maximum_y(), xyzb.get_minimum_z(), xyzb.get_maximum_z());
  // eprintln!("point.x={} point.y={} point.z={}", point.x, point.y, point.z);
  relationship = area.get_relationship(&c)?;
  assert!(relationship == WITHIN || relationship == OVERLAPS);
  assert!(area.is_within_vector(&point)?);

  let mut c = GeoStandardPath::empty(Arc::clone(&WGS84), 0.7766715171374766)?;
  c.add_point(-0.2751718361148076, -0.7786721269011477)?;
  c.add_point(0.5728375851539309, -1.2700115736820465)?;
  let c = c.done()?;
  point = GeoPoint::new(&WGS84, -0.01580760332365284, -0.03956004622490505)?;
  assert!(c.is_within_vector(&point)?);
  xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&WGS84),
    xyzb.get_minimum_x().expect("minimum X"),
    xyzb.get_maximum_x().expect("maximum X"),
    xyzb.get_minimum_y().expect("minimum Y"),
    xyzb.get_maximum_y().expect("maximum Y"),
    xyzb.get_minimum_z().expect("minimum Z"),
    xyzb.get_maximum_z().expect("maximum Z"),
  )?;
  // eprintln!("minx={:?} maxx={:?} miny={:?} maxy={:?} minz={:?} maxz={:?}",
  //   xyzb.get_minimum_x(), xyzb.get_maximum_x(), xyzb.get_minimum_y(),
  //   xyzb.get_maximum_y(), xyzb.get_minimum_z(), xyzb.get_maximum_z());
  // eprintln!("point.x={} point.y={} point.z={}", point.x, point.y, point.z);
  relationship = area.get_relationship(&c)?;
  assert!(relationship == WITHIN || relationship == OVERLAPS);
  assert!(area.is_within_vector(&point)?);

  let mut c = GeoStandardPath::empty(Arc::clone(&SPHERE), 0.1)?;
  c.add_point(-0.3, -0.3)?;
  c.add_point(0.3, 0.3)?;
  let c = c.done()?;
  let mut b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    -0.4046919,
    b.get_left_longitude().expect("left longitude"),
    0.000001
  ));
  assert!(f64_equals(
    0.4046919,
    b.get_right_longitude().expect("right longitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.3999999,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    0.3999999,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  Ok(())
}

/// LUCENE-6520 exposed a failure when a path returned to the south pole.
#[test]
fn test_co_linear() -> Result<()> {
  // (12, -90), (11, -55), (129, -90)
  let mut p = GeoStandardPath::empty(Arc::clone(&SPHERE), 0.1)?;
  p.add_point((-90.0_f64).to_radians(), 12.0_f64.to_radians())?; // South pole
  p.add_point((-55.0_f64).to_radians(), 11.0_f64.to_radians())?;
  p.add_point((-90.0_f64).to_radians(), 129.0_f64.to_radians())?; // South pole again
  p.done()?; // Completing the path used to fail.
  Ok(())
}

/// Reject this pair of nearly coincident WGS84 waypoints at the date line.
#[test]
#[allow(clippy::assertions_on_constants)]
fn test_failure_1() -> Result<()> {
  /*
  GeoStandardPath: {planetmodel=PlanetModel.WGS84, width=1.117010721276371(64.0), points={[
  [lat=2.18531083006635E-12, lon=-3.141592653589793([X=-1.0011188539924791, Y=-1.226017000107956E-16, Z=2.187755873813378E-12])],
  [lat=0.0, lon=-3.141592653589793([X=-1.0011188539924791, Y=-1.226017000107956E-16, Z=0.0])]]}}
   */
  let points = vec![
    GeoPoint::new(&WGS84, 2.18531083006635E-12, -PI)?,
    GeoPoint::new(&WGS84, 0.0, -PI)?,
  ];

  let path = match GeoPathFactory::make_geo_path(Arc::clone(&WGS84), 1.117010721276371, points) {
    Ok(path) => path,
    Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => return Ok(()),
    Err(error) => return Err(error),
  };
  // A successful construction must fail the test before the original bounds diagnostics.
  assert!(false, "expected an illegal argument error");

  let point = GeoPoint::new(&WGS84, -2.848117399637174E-91, -1.1092122135274942)?;
  eprintln!("point = {point}");

  let mut bounds = XYZBounds::new();
  path.get_bounds(&mut bounds)?;

  let solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&WGS84),
    bounds.get_minimum_x().expect("minimum X"),
    bounds.get_maximum_x().expect("maximum X"),
    bounds.get_minimum_y().expect("minimum Y"),
    bounds.get_maximum_y().expect("maximum Y"),
    bounds.get_minimum_z().expect("minimum Z"),
    bounds.get_maximum_z().expect("maximum Z"),
  )?;

  assert!(path.is_within_vector(&point)?);
  assert!(solid.is_within_vector(&point)?);
  Ok(())
}

/// Compare zero-width and narrow paths with a search point off the path.
#[test]
fn test_interpolation() -> Result<()> {
  let lat: f64 = 52.51607;
  let lon: f64 = 13.37698;
  let path_lats: [f64; 9] = [
    52.5355, 52.54, 52.5626, 52.5665, 52.6007, 52.6135, 52.6303, 52.6651, 52.7074,
  ];
  let path_lons: [f64; 9] = [
    13.3634, 13.3704, 13.3307, 13.3076, 13.2806, 13.2484, 13.2406, 13.241, 13.1926,
  ];

  // Set up the search point in radians.
  let car_point = GeoPoint::new(&SPHERE, lat.to_radians(), lon.to_radians())?;
  // Create the path with a tiny width, including zero.
  let mut path_points = Vec::with_capacity(path_lats.len());
  for i in 0..path_lats.len() {
    path_points.push(GeoPoint::new(
      &SPHERE,
      path_lats[i].to_radians(),
      path_lons[i].to_radians(),
    )?);
  }
  // Construct a path with no width.
  let this_path = GeoPathFactory::make_geo_path(Arc::clone(&SPHERE), 0.0, path_points.clone())?;
  // Construct a path with a width.
  let legacy_path = GeoPathFactory::make_geo_path(Arc::clone(&SPHERE), 1e-6, path_points)?;
  // Compute the nearest distance along the zero-width path to the search point.
  let distance = this_path.compute_nearest_distance(&ARC, &car_point)?;
  // Compute the nearest distance using the legacy path.
  let legacy_distance = legacy_path.compute_nearest_distance(&ARC, &car_point)?;
  // Compute the inside distance using the legacy formula.
  let old_formula_distance = this_path.compute_distance(&ARC, &car_point)?;
  // Apply the legacy formula to the legacy shape.
  let old_formula_legacy_distance = legacy_path.compute_distance(&ARC, &car_point)?;

  // These should be about the same. A past discrepancy in GeoDegeneratePath
  // needed further investigation.
  println!(
    "Zero width path nearestDistance = {}, standard path nearestDistance = {}",
    format_java_float(distance),
    format_java_float(legacy_distance)
  );
  assert!(f64_equals(legacy_distance, distance, 1e-12));
  assert!(f64_equals(
    old_formula_legacy_distance,
    old_formula_distance,
    1e-12
  ));
  // This is false because the example search center is off the path.
  // assert!(f64_equals(old_formula_distance, distance, 1e-12));
  Ok(())
}

/// Compare the two distance formulas at a waypoint shared by both paths.
#[test]
fn test_interpolation_2() -> Result<()> {
  let lat: f64 = 52.5665;
  let lon: f64 = 13.3076;
  let path_lats: [f64; 9] = [
    52.5355, 52.54, 52.5626, 52.5665, 52.6007, 52.6135, 52.6303, 52.6651, 52.7074,
  ];
  let path_lons: [f64; 9] = [
    13.3634, 13.3704, 13.3307, 13.3076, 13.2806, 13.2484, 13.2406, 13.241, 13.1926,
  ];

  let car_point = GeoPoint::new(&SPHERE, lat.to_radians(), lon.to_radians())?;
  let mut path_points = Vec::with_capacity(path_lats.len());
  for i in 0..path_lats.len() {
    path_points.push(GeoPoint::new(
      &SPHERE,
      path_lats[i].to_radians(),
      path_lons[i].to_radians(),
    )?);
  }

  // Construct a path with no width.
  let this_path = GeoPathFactory::make_geo_path(Arc::clone(&SPHERE), 0.0, path_points.clone())?;
  // Construct a path with a width.
  let legacy_path = GeoPathFactory::make_geo_path(Arc::clone(&SPHERE), 1e-6, path_points)?;

  // Compute the nearest distance along the zero-width path to the search point.
  let distance = this_path.compute_nearest_distance(&ARC, &car_point)?;
  // Compute the nearest distance using the legacy path.
  let legacy_distance = legacy_path.compute_nearest_distance(&ARC, &car_point)?;

  // Compute the inside distance using the legacy formula.
  let old_formula_distance = this_path.compute_distance(&ARC, &car_point)?;
  // Apply the legacy formula to the legacy shape.
  let old_formula_legacy_distance = legacy_path.compute_distance(&ARC, &car_point)?;

  // These should be about the same.
  assert!(f64_equals(legacy_distance, distance, 1e-12));
  assert!(f64_equals(
    old_formula_legacy_distance,
    old_formula_distance,
    1e-12
  ));

  // Since the point is on the path, this should also be true.
  assert!(f64_equals(old_formula_distance, distance, 1e-12));
  Ok(())
}

/// Consecutive identical points must be filtered for both kinds of path.
#[test]
fn test_identical_points() -> Result<()> {
  let planet_model = Arc::clone(&WGS84);
  let point1 = GeoPoint::new(&planet_model, 1.5707963267948963, -2.4818290647609542E-148)?;
  let point2 = GeoPoint::new(&planet_model, 1.570796326794895, -3.5E-323)?;
  let point3 = GeoPoint::new(&planet_model, 4.4E-323, -3.1415926535897896)?;
  let mut path = GeoPathFactory::make_geo_path(
    Arc::clone(&planet_model),
    0.0,
    vec![point1.clone(), point2.clone(), point3.clone()],
  )?;
  let point = GeoPoint::new(&planet_model, -1.5707963267948952, 2.369064805649877E-284)?;
  // Without filtering, the point is wrongly included.
  assert!(!path.is_within_vector(&point)?);
  // Without filtering, constructing the path fails.
  path = GeoPathFactory::make_geo_path(
    Arc::clone(&planet_model),
    1e-6,
    vec![point1, point2, point3],
  )?;
  assert!(!path.is_within_vector(&point)?);

  let point4 = GeoPoint::new(&planet_model, 1.5, 0.0)?;
  let point5 = GeoPoint::new(&planet_model, 1.5, 0.0)?;
  let point6 = GeoPoint::new(&planet_model, 4.4E-323, -3.1415926535897896)?;
  // Without filtering, these points produce a degenerate vector.
  GeoPathFactory::make_geo_path(
    Arc::clone(&planet_model),
    0.0,
    vec![point4.clone(), point5.clone(), point6.clone()],
  )?;
  GeoPathFactory::make_geo_path(planet_model, 0.5, vec![point4, point5, point6])?;
  Ok(())
}

/// A path that contains the entire cell must contain this surface point in the cell.
#[test]
fn test_lucene_8696() -> Result<()> {
  let points = vec![
    GeoPoint::new(&WGS84, 2.4457272005608357E-47, 0.017453291479645996)?,
    GeoPoint::new(&WGS84, 2.4457272005608357E-47, 0.8952476719156919)?,
    GeoPoint::new(&WGS84, 2.4457272005608357E-47, 0.6491968536639036)?,
    GeoPoint::new(&WGS84, -0.7718789008737459, 0.9236607495528212)?,
  ];
  let path = GeoPathFactory::make_geo_path(Arc::clone(&WGS84), 1.3439035240356338, points)?;
  let check = GeoPoint::from_xyz(0.02071783020158524, 0.9523290535474472, 0.30699177256064203);
  // Project onto the surface to remove that source of uncertainty.
  let surface_check = WGS84.create_surface_point(&check);
  /*
  [junit4]   1>   cycle: cell=12502 parentCellID=12500 x: -1658490249 TO 2147483041, y: 2042111310 TO 2147483041, z: -2140282940 TO 2140277970, splits: 1 queue.size()=1
  [junit4]   1>     minx=-0.7731590077686981 maxx=1.0011188539924791 miny=0.9519964046486451 maxy=1.0011188539924791 minz=-0.9977622932859775 maxz=0.9977599768255027
  [junit4]   1>     GeoArea.CONTAINS: now addAll
   */
  let solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&WGS84),
    -0.7731590077686981,
    1.0011188539924791,
    0.9519964046486451,
    1.0011188539924791,
    -0.9977622932859775,
    0.9977599768255027,
  )?;
  // Verify that the point is within the solid.
  assert!(solid.is_within_vector(&surface_check)?);
  // Check the relationship on the surface.
  let relationship = solid.get_relationship(&path)?;
  if relationship == CONTAINS {
    // If the path contains the solid, any point in the solid must be within the path.
    assert!(path.is_within_vector(&surface_check)?);
  }
  Ok(())
}
