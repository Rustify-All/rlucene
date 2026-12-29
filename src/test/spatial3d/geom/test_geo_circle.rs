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
use crate::spatial3d::geom::distance_style::{ARC, LINEAR, NORMAL};
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_area_factory::GeoAreaFactory;
use crate::spatial3d::geom::geo_circle_factory::GeoCircleFactory;
use crate::spatial3d::geom::geo_distance::GeoDistance;
use crate::spatial3d::geom::geo_outside_distance::GeoOutsideDistance;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::lat_lon_bounds::LatLonBounds;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::{SPHERE, WGS84};
use crate::spatial3d::geom::xyz_bounds::XYZBounds;
use crate::spatial3d::geom::xyz_solid_factory::XYZSolidFactory;
use crate::test_framework::f64_equals;
use std::f64::consts::PI;
use std::sync::Arc;

/// Test membership, distances and bounds for circles on a planet.
#[allow(dead_code)] // for quick search
struct TestGeoCircle;

/// Internal distance is infinite outside the circle and zero at its center.
#[test]
fn test_circle_distance() -> Result<()> {
  let c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.0, -0.5, 0.1)?;
  let mut gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert!(f64_equals(
    f64::INFINITY,
    c.compute_distance(&ARC, &gp)?,
    0.0
  ));
  assert!(f64_equals(
    f64::INFINITY,
    c.compute_distance(&NORMAL, &gp)?,
    0.0
  ));
  assert!(f64_equals(
    f64::INFINITY,
    c.compute_distance(&NORMAL, &gp)?,
    0.0
  ));
  gp = GeoPoint::new(&SPHERE, 0.0, -0.5)?;
  assert!(f64_equals(0.0, c.compute_distance(&ARC, &gp)?, 0.000001));
  assert!(f64_equals(0.0, c.compute_distance(&NORMAL, &gp)?, 0.000001));
  assert!(f64_equals(0.0, c.compute_distance(&NORMAL, &gp)?, 0.000001));
  gp = GeoPoint::new(&SPHERE, 0.05, -0.5)?;
  assert!(f64_equals(0.05, c.compute_distance(&ARC, &gp)?, 0.000001));
  assert!(f64_equals(
    0.049995,
    c.compute_distance(&LINEAR, &gp)?,
    0.000001
  ));
  assert!(f64_equals(
    0.049979,
    c.compute_distance(&NORMAL, &gp)?,
    0.000001
  ));
  Ok(())
}

/// A radius of π covers the sphere without any longitude or latitude bound.
#[test]
fn test_circle_full_world() -> Result<()> {
  let c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.0, -0.5, PI)?;
  let mut gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, -0.55)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, -0.45)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, PI * 0.5, 0.0)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, PI)?;
  assert!(c.is_within_vector(&gp)?);
  let mut b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(b.check_no_longitude_bound());
  assert!(b.check_no_top_latitude_bound());
  assert!(b.check_no_bottom_latitude_bound());
  Ok(())
}

/// Test three outside distances and membership on both sides of the center.
#[test]
fn test_circle_point_within() -> Result<()> {
  let c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.0, -0.5, 0.1)?;
  let mut gp = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  assert!(f64_equals(
    0.4,
    c.compute_outside_distance(&ARC, &gp)?,
    1e-12
  ));
  assert!(f64_equals(
    0.12,
    c.compute_outside_distance(&NORMAL, &gp)?,
    0.01
  ));
  assert!(f64_equals(
    0.4,
    c.compute_outside_distance(&LINEAR, &gp)?,
    0.01
  ));
  gp = GeoPoint::new(&SPHERE, 0.0, -0.5)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, -0.55)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, -0.45)?;
  assert!(c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, PI * 0.5, 0.0)?;
  assert!(!c.is_within_vector(&gp)?);
  gp = GeoPoint::new(&SPHERE, 0.0, PI)?;
  assert!(!c.is_within_vector(&gp)?);
  Ok(())
}

/// Check BKD cell relationships and the angular and Cartesian bounds of circles.
#[test]
fn test_circle_bounds() -> Result<()> {
  // A shared point rules out a disjoint relationship.
  let mut c = GeoCircleFactory::make_geo_circle(
    Arc::clone(&WGS84),
    -0.005931145568901605,
    -0.001942031539653079,
    1.2991918568260272E-4,
  )?;
  let mut area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&WGS84),
    1.001098377143621,
    1.001100011578687,
    -0.00207467080358696,
    -0.0018136665346280983,
    -0.006067808248760161,
    -0.005807683665759485,
  )?;
  let mut p1 = GeoPoint::new(&WGS84, -0.00591253844632244, -0.0020069187259065093)?;
  let _p2 = GeoPoint::from_xyz(
    1.001099185736782,
    -0.0020091272069679327,
    -0.005919118245803968,
  );
  assert!(c.is_within_vector(&p1)?);
  assert!(area.is_within_vector(&p1)?);
  let mut relationship = area.get_relationship(&c)?;
  assert!(relationship != DISJOINT);

  // Twelfth failure found by the BKD tests.
  c = GeoCircleFactory::make_geo_circle(
    Arc::clone(&WGS84),
    -0.00824379317765984,
    -0.0011677469001838581,
    0.0011530035396910402,
  )?;
  p1 = GeoPoint::new(&WGS84, -0.006505092992723671, 0.007654282718327381)?;
  let p2 = GeoPoint::from_xyz(
    1.0010681673665647,
    0.007662608264336381,
    -0.006512324005914593,
  );
  assert!(!c.is_within_vector(&p1)?);
  assert!(!c.is_within_vector(&p2)?);
  let mut xyzb = XYZBounds::new();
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
  relationship = area.get_relationship(&c)?;
  assert!(relationship == OVERLAPS || relationship == WITHIN);

  // Eleventh failure found by the BKD tests.
  c = GeoCircleFactory::make_geo_circle(
    Arc::clone(&SPHERE),
    -0.004431288600558495,
    -0.003687846671278374,
    1.704543429364245E-8,
  )?;
  xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&SPHERE),
    xyzb.get_minimum_x().expect("minimum X"),
    xyzb.get_maximum_x().expect("maximum X"),
    xyzb.get_minimum_y().expect("minimum Y"),
    xyzb.get_maximum_y().expect("maximum Y"),
    xyzb.get_minimum_z().expect("minimum Z"),
    xyzb.get_maximum_z().expect("maximum Z"),
  )?;
  // eprintln!("{area}");
  relationship = area.get_relationship(&c)?;
  assert!(WITHIN == relationship || OVERLAPS == relationship);

  // Tenth failure found by the BKD tests.
  c = GeoCircleFactory::make_geo_circle(
    Arc::clone(&WGS84),
    -0.0018829770647349636,
    -0.001969499061382591,
    1.3045439293158305E-5,
  )?;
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
  // eprintln!("{area}");
  relationship = area.get_relationship(&c)?;
  assert!(WITHIN == relationship || OVERLAPS == relationship);

  // Ninth failure found by the BKD tests.
  c = GeoCircleFactory::make_geo_circle(
    Arc::clone(&SPHERE),
    -4.211990380885122E-5,
    -0.0022958453508173044,
    1.4318475623498535E-5,
  )?;
  xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&SPHERE),
    xyzb.get_minimum_x().expect("minimum X"),
    xyzb.get_maximum_x().expect("maximum X"),
    xyzb.get_minimum_y().expect("minimum Y"),
    xyzb.get_maximum_y().expect("maximum Y"),
    xyzb.get_minimum_z().expect("minimum Z"),
    xyzb.get_maximum_z().expect("maximum Z"),
  )?;
  // eprintln!("{area}");
  relationship = area.get_relationship(&c)?;
  assert!(WITHIN == relationship || OVERLAPS == relationship);

  // Eighth failure found by the BKD tests.
  c = GeoCircleFactory::make_geo_circle(
    Arc::clone(&SPHERE),
    0.005321278689117842,
    -0.00216937368755372,
    1.5306034422500785E-4,
  )?;
  xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&SPHERE),
    xyzb.get_minimum_x().expect("minimum X"),
    xyzb.get_maximum_x().expect("maximum X"),
    xyzb.get_minimum_y().expect("minimum Y"),
    xyzb.get_maximum_y().expect("maximum Y"),
    xyzb.get_minimum_z().expect("minimum Z"),
    xyzb.get_maximum_z().expect("maximum Z"),
  )?;
  // eprintln!("{area}");
  relationship = area.get_relationship(&c)?;
  assert!(WITHIN == relationship || OVERLAPS == relationship);

  // Seventh failure found by the BKD tests.
  c = GeoCircleFactory::make_geo_circle(
    Arc::clone(&SPHERE),
    -0.0021627146783861745,
    -0.0017298167021592304,
    2.0818312293195752E-4,
  )?;
  xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&SPHERE),
    xyzb.get_minimum_x().expect("minimum X"),
    xyzb.get_maximum_x().expect("maximum X"),
    xyzb.get_minimum_y().expect("minimum Y"),
    xyzb.get_maximum_y().expect("maximum Y"),
    xyzb.get_minimum_z().expect("minimum Z"),
    xyzb.get_maximum_z().expect("maximum Z"),
  )?;
  // eprintln!("{area}");
  relationship = area.get_relationship(&c)?;
  assert!(WITHIN == relationship || OVERLAPS == relationship);

  // Sixth failure found by the BKD tests.
  c = GeoCircleFactory::make_geo_circle(
    Arc::clone(&WGS84),
    -0.006450320645814321,
    0.004660694205115142,
    0.00489710732634323,
  )?;
  // Retain the original BKD cell. Computing the bounds of the circle gives a different box.
  // xyzb = XYZBounds::new();
  // c.get_bounds(&mut xyzb)?;
  // eprintln!("{xyzb}");
  // xmin=1.0010356621420726, xmax=1.0011141249179447
  // ymin=-2.5326643901354566E-4, ymax=0.009584741915757169
  // zmin=-0.011359874956269283, zmax=-0.0015549504447452225
  area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&WGS84),
    1.0010822580620098,
    1.0010945779732867,
    0.007079167343247293,
    0.007541006774427837,
    -0.0021855011220022575,
    -0.001896122718181518,
  )?;
  // p1 = GeoPoint::from_xyz(1.0010893045436076, 0.007380935180644008, -0.002140671370616495);
  // This point has a different bounding box, so we cannot use it.
  // let p2 = GeoPoint::new(&WGS84, -0.002164069780096702, 0.007505617500830066)?;
  // let p2 = GeoPoint::new(&WGS84, p1.get_latitude(), p1.get_longitude())?;
  // assert!(WGS84.point_on_surface(&p2));
  // assert!(!c.is_within_vector(&p2)?);
  // assert!(!area.is_within_vector(&p2)?);
  // assert!(!c.is_within_vector(&p1)?);
  // assert!(WGS84.point_on_surface(&p1)); // This failed.
  // assert!(!area.is_within_vector(&p1)?); // This failed.
  assert!(CONTAINS != area.get_relationship(&c)?);

  // Fifth failure found by the BKD tests.
  c = GeoCircleFactory::make_geo_circle(
    Arc::clone(&SPHERE),
    -0.004282454525970269,
    -1.6739831367422277E-4,
    1.959639723134033E-6,
  )?;
  assert!(c.is_within_vector(&c.get_edge_points()[0])?);
  xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&SPHERE),
    xyzb.get_minimum_x().expect("minimum X"),
    xyzb.get_maximum_x().expect("maximum X"),
    xyzb.get_minimum_y().expect("minimum Y"),
    xyzb.get_maximum_y().expect("maximum Y"),
    xyzb.get_minimum_z().expect("minimum Z"),
    xyzb.get_maximum_z().expect("maximum Z"),
  )?;
  assert!(WITHIN == area.get_relationship(&c)? || OVERLAPS == area.get_relationship(&c)?);

  // Fourth failure found by the BKD tests.
  c = GeoCircleFactory::make_geo_circle(
    Arc::clone(&SPHERE),
    -0.0048795517261255,
    0.004053904306995974,
    5.93699764258874E-6,
  )?;
  xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&SPHERE),
    xyzb.get_minimum_x().expect("minimum X"),
    xyzb.get_maximum_x().expect("maximum X"),
    xyzb.get_minimum_y().expect("minimum Y"),
    xyzb.get_maximum_y().expect("maximum Y"),
    xyzb.get_minimum_z().expect("minimum Z"),
    xyzb.get_maximum_z().expect("maximum Z"),
  )?;
  assert!(WITHIN == area.get_relationship(&c)? || OVERLAPS == area.get_relationship(&c)?);

  // Another test case from BKD
  c = GeoCircleFactory::make_geo_circle(
    Arc::clone(&SPHERE),
    -0.005955031040627789,
    -0.0029274772647399153,
    1.601488279374338E-5,
  )?;
  xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  area = GeoAreaFactory::make_geo_area_xyz(
    Arc::clone(&SPHERE),
    xyzb.get_minimum_x().expect("minimum X"),
    xyzb.get_maximum_x().expect("maximum X"),
    xyzb.get_minimum_y().expect("minimum Y"),
    xyzb.get_maximum_y().expect("maximum Y"),
    xyzb.get_minimum_z().expect("minimum Z"),
    xyzb.get_maximum_z().expect("maximum Z"),
  )?;

  relationship = area.get_relationship(&c)?;
  assert!(relationship == WITHIN || relationship == OVERLAPS);

  // Test case from BKD
  c = GeoCircleFactory::make_geo_circle(
    Arc::clone(&SPHERE),
    -0.765816119338,
    0.991848766844,
    0.8153163226330487,
  )?;
  p1 = GeoPoint::from_xyz(
    0.7692262265236023,
    -0.055089298115534646,
    -0.6365973465711254,
  );
  assert!(c.is_within_vector(&p1)?);
  xyzb = XYZBounds::new();
  c.get_bounds(&mut xyzb)?;
  assert!(
    p1.x >= xyzb.get_minimum_x().expect("minimum X")
      && p1.x <= xyzb.get_maximum_x().expect("maximum X")
  );
  assert!(
    p1.y >= xyzb.get_minimum_y().expect("minimum Y")
      && p1.y <= xyzb.get_maximum_y().expect("maximum Y")
  );
  assert!(
    p1.z >= xyzb.get_minimum_z().expect("minimum Z")
      && p1.z <= xyzb.get_maximum_z().expect("maximum Z")
  );

  // Vertical circle cases.
  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.0, -0.5, 0.1)?;
  let mut b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    -0.6,
    b.get_left_longitude().expect("left longitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.4,
    b.get_right_longitude().expect("right longitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.1,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    0.1,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.0, 0.5, 0.1)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    0.4,
    b.get_left_longitude().expect("left longitude"),
    0.000001
  ));
  assert!(f64_equals(
    0.6,
    b.get_right_longitude().expect("right longitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.1,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    0.1,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.0, 0.0, 0.1)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    -0.1,
    b.get_left_longitude().expect("left longitude"),
    0.000001
  ));
  assert!(f64_equals(
    0.1,
    b.get_right_longitude().expect("right longitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.1,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    0.1,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.0, PI, 0.1)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    PI - 0.1,
    b.get_left_longitude().expect("left longitude"),
    0.000001
  ));
  assert!(f64_equals(
    -PI + 0.1,
    b.get_right_longitude().expect("right longitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.1,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    0.1,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  // Horizontal circle cases.
  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), PI * 0.5, 0.0, 0.1)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(b.check_no_longitude_bound());
  assert!(b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    PI * 0.5 - 0.1,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), -PI * 0.5, 0.0, 0.1)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    -PI * 0.5 + 0.1,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));

  // Now do a somewhat tilted plane, facing different directions.
  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.01, 0.0, 0.1)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    0.11,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.09,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.1,
    b.get_left_longitude().expect("left longitude"),
    0.00001
  ));
  assert!(f64_equals(
    0.1,
    b.get_right_longitude().expect("right longitude"),
    0.00001
  ));

  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.01, PI, 0.1)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    0.11,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.09,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    PI - 0.1,
    b.get_left_longitude().expect("left longitude"),
    0.00001
  ));
  assert!(f64_equals(
    -PI + 0.1,
    b.get_right_longitude().expect("right longitude"),
    0.00001
  ));

  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.01, PI * 0.5, 0.1)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    0.11,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.09,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    PI * 0.5 - 0.1,
    b.get_left_longitude().expect("left longitude"),
    0.00001
  ));
  assert!(f64_equals(
    PI * 0.5 + 0.1,
    b.get_right_longitude().expect("right longitude"),
    0.00001
  ));

  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.01, -PI * 0.5, 0.1)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    0.11,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.09,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -PI * 0.5 - 0.1,
    b.get_left_longitude().expect("left longitude"),
    0.00001
  ));
  assert!(f64_equals(
    -PI * 0.5 + 0.1,
    b.get_right_longitude().expect("right longitude"),
    0.00001
  ));

  // Slightly tilted, PI/4 direction.
  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.01, PI * 0.25, 0.1)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    0.11,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.09,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    PI * 0.25 - 0.1,
    b.get_left_longitude().expect("left longitude"),
    0.00001
  ));
  assert!(f64_equals(
    PI * 0.25 + 0.1,
    b.get_right_longitude().expect("right longitude"),
    0.00001
  ));

  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.01, -PI * 0.25, 0.1)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    0.11,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.09,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -PI * 0.25 - 0.1,
    b.get_left_longitude().expect("left longitude"),
    0.00001
  ));
  assert!(f64_equals(
    -PI * 0.25 + 0.1,
    b.get_right_longitude().expect("right longitude"),
    0.00001
  ));

  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), -0.01, PI * 0.25, 0.1)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    0.09,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.11,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    PI * 0.25 - 0.1,
    b.get_left_longitude().expect("left longitude"),
    0.00001
  ));
  assert!(f64_equals(
    PI * 0.25 + 0.1,
    b.get_right_longitude().expect("right longitude"),
    0.00001
  ));

  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), -0.01, -PI * 0.25, 0.1)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    0.09,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.11,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -PI * 0.25 - 0.1,
    b.get_left_longitude().expect("left longitude"),
    0.00001
  ));
  assert!(f64_equals(
    -PI * 0.25 + 0.1,
    b.get_right_longitude().expect("right longitude"),
    0.00001
  ));

  // Now do a somewhat tilted plane.
  c = GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.01, -0.5, 0.1)?;
  b = LatLonBounds::new();
  c.get_bounds(&mut b)?;
  assert!(!b.check_no_longitude_bound());
  assert!(!b.check_no_top_latitude_bound());
  assert!(!b.check_no_bottom_latitude_bound());
  assert!(f64_equals(
    0.11,
    b.get_max_latitude().expect("maximum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.09,
    b.get_min_latitude().expect("minimum latitude"),
    0.000001
  ));
  assert!(f64_equals(
    -0.6,
    b.get_left_longitude().expect("left longitude"),
    0.00001
  ));
  assert!(f64_equals(
    -0.4,
    b.get_right_longitude().expect("right longitude"),
    0.00001
  ));
  Ok(())
}

/// Check the enclosing solid near the date line before and after projection onto the ellipsoid.
#[test]
fn test_bounds_failure_case_1() -> Result<()> {
  // This WGS84 circle is centered almost on the equator at longitude -π.
  // Recorded center (-1.0011188539924791, -1.226017000107956E-16, 2.743015573303327E-13)
  // at latitude 2.7399499693409367E-13 and radius 2.1814042682464985.
  let gc = GeoCircleFactory::make_geo_circle(
    Arc::clone(&WGS84),
    2.7399499693409367E-13,
    -PI,
    2.1814042682464985,
  )?;
  // The Z limits should be symmetric and X should reach the planet minimum.
  let gp = GeoPoint::from_xyz(
    0.0054866241253590815,
    -0.004009749293376541,
    0.997739304376186,
  );
  let gp_on_surface = WGS84.create_surface_point(&gp);
  let mut bounds = XYZBounds::new();
  gc.get_bounds(&mut bounds)?;
  // println!("Bounds: {bounds}");
  let solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&WGS84),
    bounds.get_minimum_x().expect("minimum X"),
    bounds.get_maximum_x().expect("maximum X"),
    bounds.get_minimum_y().expect("minimum Y"),
    bounds.get_maximum_y().expect("maximum Y"),
    bounds.get_minimum_z().expect("minimum Z"),
    bounds.get_maximum_z().expect("maximum Z"),
  )?;
  assert!(gc.is_within_vector(&gp_on_surface)?);
  assert!(gc.is_within_vector(&gp)?);
  assert!(solid.is_within_vector(&gp_on_surface)?); // This assertion originally failed.
  assert!(solid.is_within_vector(&gp)?);
  Ok(())
}

/// A point in the circle must also be in the bounding solid.
#[test]
fn test_bounds_failure_case_2() -> Result<()> {
  let gc = GeoCircleFactory::make_geo_circle(
    Arc::clone(&WGS84),
    -2.7574435614238194E-13,
    0.0,
    1.5887859182593391,
  )?;
  let gp = GeoPoint::new(&WGS84, 0.7980359504429014, 1.5964981068121482)?;
  let mut bounds = XYZBounds::new();
  gc.get_bounds(&mut bounds)?;
  println!("Bounds = {bounds}");
  println!("Point = {gp}");
  let solid = XYZSolidFactory::make_xyz_solid(
    Arc::clone(&WGS84),
    bounds.get_minimum_x().expect("minimum X"),
    bounds.get_maximum_x().expect("maximum X"),
    bounds.get_minimum_y().expect("minimum Y"),
    bounds.get_maximum_y().expect("maximum Y"),
    bounds.get_minimum_z().expect("minimum Z"),
    bounds.get_maximum_z().expect("maximum Z"),
  )?;

  assert!(!gc.is_within_vector(&gp)? || solid.is_within_vector(&gp)?);
  Ok(())
}

/// Two circles whose radii are just below π both cover the whole sphere.
#[test]
fn test_whole_world() -> Result<()> {
  let circle1 =
    GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), 0.0, 0.0, 3.1415926535897913)?;
  let circle2 =
    GeoCircleFactory::make_geo_circle(Arc::clone(&SPHERE), PI * 0.5, PI, 3.141592653589792)?;
  assert!(circle1.get_relationship(&circle2)? == OVERLAPS);
  Ok(())
}
