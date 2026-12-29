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
use crate::core::util::error::lucene_error::Result;
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_area_shape::GeoAreaShape;
use crate::spatial3d::geom::geo_complex_polygon::GeoComplexPolygon;
use crate::spatial3d::geom::geo_composite_membership_shape::GeoCompositeMembershipShape;
use crate::spatial3d::geom::geo_concave_polygon::GeoConcavePolygon;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_polygon_factory::{GeoPolygonFactory, PolygonDescription};
use crate::spatial3d::geom::planet_model::SPHERE;
use crate::spatial3d::geom::standard_objects::GeoPolygonEnum;
use std::sync::Arc;

/// Check relationships between composite polygons and other shapes. Use both
/// the tiled polygon, when possible, and the complex polygon for the same ring.
#[allow(dead_code)] // for quick search
struct TestCompositeGeoPolygonRelationships;

/// Compare both orientations of a polygon with a disjoint rectangle.
#[test]
fn test_geo_composite_polygon1() -> Result<()> {
  // POLYGON ((19.845091 -60.452631, 20.119948 -61.655652, 23.207901 -61.453298, 22.820804
  // -60.257713, 21 -61,19.845091 -60.452631))
  let original_convex_pol = build_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
    21.0, -61.0,
  )?;

  // POLYGON ((19.845091 -60.452631, 21 -61,22.820804 -60.257713,23.207901 -61.453298, 20.119948
  // -61.655652, 19.845091 -60.452631))
  let original_concave_pol = build_geo_polygon(
    19.84509, -60.452631, 21.0, -61.0, 22.820804, -60.257713, 23.207901, -61.453298, 20.119948,
    -61.655652,
  )?;

  let pol_convex = build_geo_polygon(
    20.0, -60.4, 20.1, -60.4, 20.1, -60.3, 20.0, -60.3, 20.0, -60.3,
  )?;

  let pol_concave = build_concave_geo_polygon(20.0, -60.4, 20.1, -60.4, 20.1, -60.3, 20.0, -60.3)?;

  // convex
  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(DISJOINT, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(CONTAINS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(WITHIN, rel);

  // concave
  let rel = original_concave_pol.get_relationship(&pol_convex)?;
  assert_eq!(WITHIN, rel);
  let rel = pol_convex.get_relationship(&original_concave_pol)?;
  assert_eq!(CONTAINS, rel);

  let rel = original_concave_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_concave_pol)?;
  assert_eq!(OVERLAPS, rel);
  Ok(())
}

/// The rectangle lies outside the polygon in the indentation of the ring.
#[test]
fn test_geo_composite_polygon2() -> Result<()> {
  // POLYGON ((19.845091 -60.452631, 20.119948 -61.655652, 23.207901 -61.453298, 22.820804
  // -60.257713, 21 -61,19.845091 -60.452631))
  let original_convex_pol = build_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
    21.0, -61.0,
  )?;

  // POLYGON ((19.845091 -60.452631, 21 -61,22.820804 -60.257713,23.207901 -61.453298, 20.119948
  // -61.655652, 19.845091 -60.452631))
  let original_concave_pol = build_geo_polygon(
    19.84509, -60.452631, 21.0, -61.0, 22.820804, -60.257713, 23.207901, -61.453298, 20.119948,
    -61.655652,
  )?;

  // POLYGON ((20.9 -60.8, 21.1 -60.8, 21.1 -60.6, 20.9  -60.6,20.9 -60.8))
  let pol_convex = build_geo_polygon(
    20.9, -60.8, 21.1, -60.8, 21.1, -60.6, 20.9, -60.6, 20.9, -60.6,
  )?;

  let pol_concave = build_concave_geo_polygon(20.9, -60.8, 21.1, -60.8, 21.1, -60.6, 20.9, -60.6)?;

  // convex
  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(DISJOINT, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(CONTAINS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(WITHIN, rel);

  // concave
  let rel = original_concave_pol.get_relationship(&pol_convex)?;
  assert_eq!(WITHIN, rel);
  let rel = pol_convex.get_relationship(&original_concave_pol)?;
  assert_eq!(CONTAINS, rel);

  let rel = original_concave_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_concave_pol)?;
  assert_eq!(OVERLAPS, rel);
  Ok(())
}

/// The rectangle crosses the boundary at the inward vertex.
#[test]
fn test_geo_composite_polygon3() -> Result<()> {
  // POLYGON ((19.845091 -60.452631, 20.119948 -61.655652, 23.207901 -61.453298, 22.820804
  // -60.257713, 21 -61,19.845091 -60.452631))
  let original_convex_pol = build_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
    21.0, -61.0,
  )?;

  // POLYGON ((19.845091 -60.452631, 21 -61,22.820804 -60.257713,23.207901 -61.453298, 20.119948
  // -61.655652, 19.845091 -60.452631))
  let original_concave_pol = build_geo_polygon(
    19.84509, -60.452631, 21.0, -61.0, 22.820804, -60.257713, 23.207901, -61.453298, 20.119948,
    -61.655652,
  )?;

  // POLYGON ((20.9 -61.1, 21.1 -61.1, 21.1 -60.9, 20.9  -60.9,20.9 -61.1))
  let pol_convex = build_geo_polygon(
    20.9, -61.1, 21.1, -61.1, 21.1, -60.9, 20.9, -60.9, 20.9, -60.9,
  )?;

  let pol_concave = build_concave_geo_polygon(20.9, -61.1, 21.1, -61.1, 21.1, -60.9, 20.9, -60.9)?;

  // convex
  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  // concave
  let rel = original_concave_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_concave_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_concave_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_concave_pol)?;
  assert_eq!(OVERLAPS, rel);
  Ok(())
}

/// The rectangle lies below the inward vertex, inside the polygon.
#[test]
fn test_geo_composite_polygon4() -> Result<()> {
  // POLYGON ((19.845091 -60.452631, 20.119948 -61.655652, 23.207901 -61.453298, 22.820804
  // -60.257713, 21 -61,19.845091 -60.452631))
  let original_convex_pol = build_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
    21.0, -61.0,
  )?;

  // POLYGON ((19.845091 -60.452631, 21 -61,22.820804 -60.257713,23.207901 -61.453298, 20.119948
  // -61.655652, 19.845091 -60.452631))
  let original_concave_pol = build_geo_polygon(
    19.84509, -60.452631, 21.0, -61.0, 22.820804, -60.257713, 23.207901, -61.453298, 20.119948,
    -61.655652,
  )?;

  // POLYGON ((20.9 -61.4, 21.1 -61.4, 21.1 -61.2, 20.9  -61.2,20.9 -61.4))
  let pol_convex = build_geo_polygon(
    20.9, -61.4, 21.1, -61.4, 21.1, -61.2, 20.9, -61.2, 20.9, -61.2,
  )?;

  let pol_concave = build_concave_geo_polygon(20.9, -61.4, 21.1, -61.4, 21.1, -61.2, 20.9, -61.2)?;

  // convex
  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(WITHIN, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(CONTAINS, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  // concave
  let rel = original_concave_pol.get_relationship(&pol_convex)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_convex.get_relationship(&original_concave_pol)?;
  assert_eq!(DISJOINT, rel);

  let rel = original_concave_pol.get_relationship(&pol_concave)?;
  assert_eq!(CONTAINS, rel);
  let rel = pol_concave.get_relationship(&original_concave_pol)?;
  assert_eq!(WITHIN, rel);
  Ok(())
}

/// The rectangle cuts off the eastern edge of the polygon.
#[test]
fn test_geo_composite_polygon5() -> Result<()> {
  // POLYGON ((19.845091 -60.452631, 20.119948 -61.655652, 23.207901 -61.453298, 22.820804
  // -60.257713, 21 -61,19.845091 -60.452631))
  let original_convex_pol = build_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
    21.0, -61.0,
  )?;

  // POLYGON ((19.845091 -60.452631, 21 -61,22.820804 -60.257713,23.207901 -61.453298, 20.119948
  // -61.655652, 19.845091 -60.452631))
  let original_concave_pol = build_geo_polygon(
    19.84509, -60.452631, 21.0, -61.0, 22.820804, -60.257713, 23.207901, -61.453298, 20.119948,
    -61.655652,
  )?;

  // POLYGON ((19 -62, 23 -62, 23 -60, 19 -60,19 -62))
  let pol_convex = build_geo_polygon(
    19.0, -62.0, 23.0, -62.0, 23.0, -60.0, 19.0, -60.0, 19.0, -60.0,
  )?;

  let pol_concave = build_concave_geo_polygon(19.0, -62.0, 23.0, -62.0, 23.0, -60.0, 19.0, -60.0)?;

  // convex
  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  // concave
  let rel = original_concave_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_concave_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_concave_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_concave_pol)?;
  assert_eq!(OVERLAPS, rel);
  Ok(())
}

/// The rectangle encloses the whole polygon.
#[test]
fn test_geo_composite_polygon6() -> Result<()> {
  // POLYGON ((19.845091 -60.452631, 20.119948 -61.655652, 23.207901 -61.453298, 22.820804
  // -60.257713, 21 -61,19.845091 -60.452631))
  let original_convex_pol = build_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
    21.0, -61.0,
  )?;

  // POLYGON ((19.845091 -60.452631, 21 -61,22.820804 -60.257713,23.207901 -61.453298, 20.119948
  // -61.655652, 19.845091 -60.452631))
  let original_concave_pol = build_geo_polygon(
    19.84509, -60.452631, 21.0, -61.0, 22.820804, -60.257713, 23.207901, -61.453298, 20.119948,
    -61.655652,
  )?;

  // POLYGON ((19 -62, 24 -62, 24 -60, 19 -60,19 -62))
  let pol_convex = build_geo_polygon(
    19.0, -62.0, 24.0, -62.0, 24.0, -60.0, 19.0, -60.0, 19.0, -60.0,
  )?;

  let pol_concave = build_concave_geo_polygon(19.0, -62.0, 24.0, -62.0, 24.0, -60.0, 19.0, -60.0)?;

  // convex
  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(CONTAINS, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(WITHIN, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(DISJOINT, rel);

  // concave
  let rel = original_concave_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_concave_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_concave_pol.get_relationship(&pol_concave)?;
  assert_eq!(WITHIN, rel);
  let rel = pol_concave.get_relationship(&original_concave_pol)?;
  assert_eq!(CONTAINS, rel);
  Ok(())
}

/// Check a rectangle spanning the boundaries between tiles inside the polygon.
#[test]
fn test_geo_composite_polygon7() -> Result<()> {
  // POLYGON ((19.845091 -60.452631, 20.119948 -61.655652, 23.207901 -61.453298, 22.820804
  // -60.257713, 21 -61,19.845091 -60.452631))
  let original_convex_pol = build_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
    21.0, -61.0,
  )?;

  // POLYGON ((19.845091 -60.452631, 21 -61,22.820804 -60.257713,23.207901 -61.453298, 20.119948
  // -61.655652, 19.845091 -60.452631))
  let original_concave_pol = build_geo_polygon(
    19.84509, -60.452631, 21.0, -61.0, 22.820804, -60.257713, 23.207901, -61.453298, 20.119948,
    -61.655652,
  )?;

  // POLYGON ((20.2 -61.4, 20.5 -61.4, 20.5 -60.8, 20.2 -60.8,20.2  -61.4))
  let pol_convex = build_geo_polygon(
    20.2, -61.4, 20.5, -61.4, 20.5, -60.8, 20.2, -60.8, 20.2, -60.8,
  )?;

  let pol_concave = build_concave_geo_polygon(20.2, -61.4, 20.5, -61.4, 20.5, -60.8, 20.2, -60.8)?;

  // convex
  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(WITHIN, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(CONTAINS, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  // concave
  let rel = original_concave_pol.get_relationship(&pol_convex)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(CONTAINS, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);
  Ok(())
}

/// Both components of a membership shape lie inside the polygon.
#[test]
fn test_geo_composite_polygon8() -> Result<()> {
  // POLYGON ((19.845091 -60.452631, 20.119948 -61.655652, 23.207901 -61.453298, 22.820804
  // -60.257713,21 -61, 19.845091 -60.452631))
  let original_pol = build_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
    21.0, -61.0,
  )?;

  let shape = get_inside_composite_shape()?;

  let rel = original_pol.get_relationship(&shape)?;
  assert_eq!(WITHIN, rel);
  Ok(())
}

/// The test polygon lies far from the north polar ring.
#[test]
fn test_geo_polygon_pole1() -> Result<()> {
  // POLYGON((0 80, 45 85 ,90 80,135 85,180 80, -135 85, -90 80, -45 85,0 80))
  let composite_pol = get_composite_polygon()?;
  let complex_pol = get_complex_polygon()?;

  // POLYGON ((20.9 -61.4, 21.1 -61.4, 21.1 -61.2, 20.9  -61.2,20.9 -61.4))
  let pol_convex = build_geo_polygon(
    20.9, -61.4, 21.1, -61.4, 21.1, -61.2, 20.9, -61.2, 20.9, -61.2,
  )?;

  let pol_concave = build_concave_geo_polygon(20.9, -61.4, 21.1, -61.4, 21.1, -61.2, 20.9, -61.2)?;

  let rel = composite_pol.get_relationship(&pol_convex)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_convex.get_relationship(&composite_pol)?;
  assert_eq!(DISJOINT, rel);

  let rel = composite_pol.get_relationship(&pol_concave)?;
  assert_eq!(CONTAINS, rel);
  let rel = pol_concave.get_relationship(&composite_pol)?;
  assert_eq!(WITHIN, rel);

  let rel = complex_pol.get_relationship(&pol_convex)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_convex.get_relationship(&complex_pol)?;
  assert_eq!(DISJOINT, rel);

  let rel = complex_pol.get_relationship(&pol_concave)?;
  assert_eq!(CONTAINS, rel);
  let rel = pol_concave.get_relationship(&complex_pol)?;
  assert_eq!(WITHIN, rel);
  Ok(())
}

/// The test polygon crosses the boundary of the polar ring.
#[test]
fn test_geo_polygon_pole2() -> Result<()> {
  // POLYGON((0 80, 45 85 ,90 80,135 85,180 80, -135 85, -90 80, -45 85,0 80))
  let composite_pol = get_composite_polygon()?;
  let complex_pol = get_complex_polygon()?;

  // POLYGON((-1 81, -1 79,1 79,1 81, -1 81))
  let pol_convex = build_geo_polygon(-1.0, 81.0, -1.0, 79.0, 1.0, 79.0, 1.0, 81.0, 1.0, 81.0)?;

  let pol_concave = build_concave_geo_polygon(-1.0, 81.0, -1.0, 79.0, 1.0, 79.0, 1.0, 81.0)?;

  let rel = composite_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&composite_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = composite_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&composite_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = complex_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&complex_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = complex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&complex_pol)?;
  assert_eq!(OVERLAPS, rel);
  Ok(())
}

/// The test polygon lies inside the polar ring.
#[test]
fn test_geo_polygon_pole3() -> Result<()> {
  // POLYGON((0 80, 45 85 ,90 80,135 85,180 80, -135 85, -90 80, -45 85,0 80))
  let composite_pol = get_composite_polygon()?;
  let complex_pol = get_complex_polygon()?;

  // POLYGON((-1 86, -1 84,1 84,1 86, -1 86))
  let pol_convex = build_geo_polygon(-1.0, 86.0, -1.0, 84.0, 1.0, 84.0, 1.0, 86.0, 1.0, 86.0)?;

  let pol_concave = build_concave_geo_polygon(-1.0, 86.0, -1.0, 84.0, 1.0, 84.0, 1.0, 86.0)?;

  let rel = composite_pol.get_relationship(&pol_convex)?;
  assert_eq!(WITHIN, rel);
  let rel = pol_convex.get_relationship(&composite_pol)?;
  assert_eq!(CONTAINS, rel);

  let rel = composite_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&composite_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = complex_pol.get_relationship(&pol_convex)?;
  assert_eq!(WITHIN, rel);
  let rel = pol_convex.get_relationship(&complex_pol)?;
  assert_eq!(CONTAINS, rel);

  let rel = complex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&complex_pol)?;
  assert_eq!(OVERLAPS, rel);
  Ok(())
}

/// The test polygon lies between the two components.
#[test]
fn test_multi_polygon1() -> Result<()> {
  // MULTIPOLYGON(((-145.790967486 -5.17543698881, -145.790854979 -5.11348060995, -145.853073512
  // -5.11339421216, -145.853192037 -5.17535061936, -145.790967486 -5.17543698881)),
  // ((-145.8563923 -5.17527125408, -145.856222168 -5.11332154814, -145.918433943 -5.11317773171,
  // -145.918610092 -5.17512738429, -145.8563923 -5.17527125408)))
  let multi_pol = get_multi_polygon()?;

  // POLYGON((-145.8555 -5.13, -145.8540 -5.13, -145.8540 -5.12, -145.8555 -5.12, -145.8555
  // -5.13))
  let pol_convex = build_geo_polygon(
    -145.8555, -5.13, -145.8540, -5.13, -145.8540, -5.12, -145.8555, -5.12, -145.8555, -5.12,
  )?;

  let pol_concave = build_concave_geo_polygon(
    -145.8555, -5.13, -145.8540, -5.13, -145.8540, -5.12, -145.8555, -5.12,
  )?;

  let rel = multi_pol.get_relationship(&pol_convex)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_convex.get_relationship(&multi_pol)?;
  assert_eq!(DISJOINT, rel);
  assert!(!multi_pol.intersects_shape(&pol_convex)?);
  assert!(!pol_convex.intersects_shape(&multi_pol)?);

  let rel = multi_pol.get_relationship(&pol_concave)?;
  assert_eq!(CONTAINS, rel);
  let rel = pol_concave.get_relationship(&multi_pol)?;
  assert_eq!(WITHIN, rel);
  assert!(!multi_pol.intersects_shape(&pol_concave)?);
  assert!(!pol_concave.intersects_shape(&multi_pol)?);
  Ok(())
}

/// The test polygon crosses the boundary of one component.
#[test]
fn test_multi_polygon2() -> Result<()> {
  // MULTIPOLYGON(((-145.790967486 -5.17543698881, -145.790854979 -5.11348060995, -145.853073512
  // -5.11339421216, -145.853192037 -5.17535061936, -145.790967486 -5.17543698881)),
  // ((-145.8563923 -5.17527125408, -145.856222168 -5.11332154814, -145.918433943 -5.11317773171,
  // -145.918610092 -5.17512738429, -145.8563923 -5.17527125408)))
  let multi_pol = get_multi_polygon()?;

  // POLYGON((-145.8555 -5.13, -145.85 -5.13, -145.85 -5.12, -145.8555 -5.12, -145.8555 -5.13))
  let pol_convex = build_geo_polygon(
    -145.8555, -5.13, -145.85, -5.13, -145.85, -5.12, -145.8555, -5.12, -145.8555, -5.12,
  )?;

  let pol_concave = build_concave_geo_polygon(
    -145.8555, -5.13, -145.85, -5.13, -145.85, -5.12, -145.8555, -5.12,
  )?;

  let rel = multi_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&multi_pol)?;
  assert_eq!(OVERLAPS, rel);
  assert!(multi_pol.intersects_shape(&pol_convex)?);
  assert!(pol_convex.intersects_shape(&multi_pol)?);

  let rel = multi_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&multi_pol)?;
  assert_eq!(OVERLAPS, rel);
  assert!(multi_pol.intersects_shape(&pol_concave)?);
  assert!(pol_concave.intersects_shape(&multi_pol)?);
  Ok(())
}

/// The test polygon encloses one component without crossing either boundary.
#[test]
fn test_multi_polygon3() -> Result<()> {
  // MULTIPOLYGON(((-145.790967486 -5.17543698881, -145.790854979 -5.11348060995, -145.853073512
  // -5.11339421216, -145.853192037 -5.17535061936, -145.790967486 -5.17543698881)),
  // ((-145.8563923 -5.17527125408, -145.856222168 -5.11332154814, -145.918433943 -5.11317773171,
  // -145.918610092 -5.17512738429, -145.8563923 -5.17527125408)))
  let multi_pol = get_multi_polygon()?;

  // POLYGON((-146 -5.18, -145.854 -5.18, -145.854 -5.11, -146 -5.11, -146 -5.18))
  // Case overlapping one of the polygons so intersection is false!
  let pol_convex = build_geo_polygon(
    -146.0, -5.18, -145.854, -5.18, -145.854, -5.11, -146.0, -5.11, -146.0, -5.11,
  )?;

  let pol_concave = build_concave_geo_polygon(
    -146.0, -5.18, -145.854, -5.18, -145.854, -5.11, -146.0, -5.11,
  )?;

  let rel = multi_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&multi_pol)?;
  assert_eq!(OVERLAPS, rel);
  assert!(!multi_pol.intersects_shape(&pol_convex)?);
  assert!(!pol_convex.intersects_shape(&multi_pol)?);

  let rel = multi_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&multi_pol)?;
  assert_eq!(OVERLAPS, rel);
  assert!(!multi_pol.intersects_shape(&pol_concave)?);
  assert!(!pol_concave.intersects_shape(&multi_pol)?);
  Ok(())
}

/// The test polygon lies inside one component.
#[test]
fn test_multi_polygon4() -> Result<()> {
  // MULTIPOLYGON(((-145.790967486 -5.17543698881, -145.790854979 -5.11348060995, -145.853073512
  // -5.11339421216, -145.853192037 -5.17535061936, -145.790967486 -5.17543698881)),
  // ((-145.8563923 -5.17527125408, -145.856222168 -5.11332154814, -145.918433943 -5.11317773171,
  // -145.918610092 -5.17512738429, -145.8563923 -5.17527125408)))
  let multi_pol = get_multi_polygon()?;

  // POLYGON((-145.88 -5.13, -145.87 -5.13, -145.87 -5.12, -145.88 -5.12, -145.88 -5.13))
  let pol_convex = build_geo_polygon(
    -145.88, -5.13, -145.87, -5.13, -145.87, -5.12, -145.88, -5.12, -145.88, -5.12,
  )?;

  let pol_concave = build_concave_geo_polygon(
    -145.88, -5.13, -145.87, -5.13, -145.87, -5.12, -145.88, -5.12,
  )?;

  let rel = multi_pol.get_relationship(&pol_convex)?;
  assert_eq!(WITHIN, rel);
  let rel = pol_convex.get_relationship(&multi_pol)?;
  assert_eq!(CONTAINS, rel);
  assert!(!multi_pol.intersects_shape(&pol_convex)?);
  assert!(!pol_convex.intersects_shape(&multi_pol)?);

  let rel = multi_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&multi_pol)?;
  assert_eq!(OVERLAPS, rel);
  assert!(!multi_pol.intersects_shape(&pol_concave)?);
  assert!(!pol_concave.intersects_shape(&multi_pol)?);
  Ok(())
}

/// The test polygon encloses both components.
#[test]
fn test_multi_polygon5() -> Result<()> {
  // MULTIPOLYGON(((-145.790967486 -5.17543698881, -145.790854979 -5.11348060995, -145.853073512
  // -5.11339421216, -145.853192037 -5.17535061936, -145.790967486 -5.17543698881)),
  // ((-145.8563923 -5.17527125408, -145.856222168 -5.11332154814, -145.918433943 -5.11317773171,
  // -145.918610092 -5.17512738429, -145.8563923 -5.17527125408)))
  let multi_pol = get_multi_polygon()?;

  // POLYGON((-146 -5.18, -145 -5.18, -145 -5.11, -146 -5.11, -146 -5.18))
  let pol_convex = build_geo_polygon(
    -146.0, -5.18, -145.0, -5.18, -145.0, -5.11, -146.0, -5.11, -146.0, -5.11,
  )?;

  let pol_concave =
    build_concave_geo_polygon(-146.0, -5.18, -145.0, -5.18, -145.0, -5.11, -146.0, -5.11)?;

  let rel = multi_pol.get_relationship(&pol_convex)?;
  assert_eq!(CONTAINS, rel);
  let rel = pol_convex.get_relationship(&multi_pol)?;
  assert_eq!(WITHIN, rel);
  assert!(!multi_pol.intersects_shape(&pol_convex)?);

  let rel = multi_pol.get_relationship(&pol_concave)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_concave.get_relationship(&multi_pol)?;
  assert_eq!(DISJOINT, rel);
  assert!(!multi_pol.intersects_shape(&pol_concave)?);
  Ok(())
}

/// Construct a five-vertex polygon from longitude and latitude pairs in degrees.
#[allow(clippy::too_many_arguments)]
fn build_geo_polygon(
  lon1: f64,
  lat1: f64,
  lon2: f64,
  lat2: f64,
  lon3: f64,
  lat3: f64,
  lon4: f64,
  lat4: f64,
  lon5: f64,
  lat5: f64,
) -> Result<GeoPolygonEnum> {
  let point1 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(lat1),
    Geo3DUtil::from_degrees(lon1),
  )?;
  let point2 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(lat2),
    Geo3DUtil::from_degrees(lon2),
  )?;
  let point3 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(lat3),
    Geo3DUtil::from_degrees(lon3),
  )?;
  let point4 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(lat4),
    Geo3DUtil::from_degrees(lon4),
  )?;
  let point5 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(lat5),
    Geo3DUtil::from_degrees(lon5),
  )?;
  let points = vec![point1, point2, point3, point4, point5];
  Ok(
    GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points)?
      .expect("The polygon must not degenerate"),
  )
}

/// Use the same vertex order with the concave polygon factory.
#[allow(clippy::too_many_arguments)]
fn build_concave_geo_polygon(
  lon1: f64,
  lat1: f64,
  lon2: f64,
  lat2: f64,
  lon3: f64,
  lat3: f64,
  lon4: f64,
  lat4: f64,
) -> Result<GeoConcavePolygon> {
  let point1 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(lat1),
    Geo3DUtil::from_degrees(lon1),
  )?;
  let point2 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(lat2),
    Geo3DUtil::from_degrees(lon2),
  )?;
  let point3 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(lat3),
    Geo3DUtil::from_degrees(lon3),
  )?;
  let point4 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(lat4),
    Geo3DUtil::from_degrees(lon4),
  )?;
  let points = vec![point1, point2, point3, point4];
  GeoPolygonFactory::make_geo_concave_polygon(Arc::clone(&SPHERE), points)
}

/// Build a polygon enclosing the north pole by tiling its boundary.
fn get_composite_polygon() -> Result<GeoPolygonEnum> {
  // POLYGON((0 80, 45 85 ,90 80,135 85,180 80, -135 85, -90 80, -45 85,0 80))
  let point1 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(80.0),
    Geo3DUtil::from_degrees(0.0),
  )?;
  let point2 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(85.0),
    Geo3DUtil::from_degrees(45.0),
  )?;
  let point3 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(80.0),
    Geo3DUtil::from_degrees(90.0),
  )?;
  let point4 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(85.0),
    Geo3DUtil::from_degrees(135.0),
  )?;
  let point5 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(80.0),
    Geo3DUtil::from_degrees(180.0),
  )?;
  let point6 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(85.0),
    Geo3DUtil::from_degrees(-135.0),
  )?;
  let point7 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(80.0),
    Geo3DUtil::from_degrees(-90.0),
  )?;
  let point8 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(85.0),
    Geo3DUtil::from_degrees(-45.0),
  )?;
  let points = vec![
    point1, point2, point3, point4, point5, point6, point7, point8,
  ];
  Ok(
    GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points)?
      .expect("The polygon must not degenerate"),
  )
}

/// Build the same polar ring with the large polygon factory.
fn get_complex_polygon() -> Result<GeoComplexPolygon> {
  // POLYGON((0 80, 45 85 ,90 80,135 85,180 80, -135 85, -90 80, -45 85,0 80))
  let point1 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(80.0),
    Geo3DUtil::from_degrees(0.0),
  )?;
  let point2 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(85.0),
    Geo3DUtil::from_degrees(45.0),
  )?;
  let point3 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(80.0),
    Geo3DUtil::from_degrees(90.0),
  )?;
  let point4 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(85.0),
    Geo3DUtil::from_degrees(135.0),
  )?;
  let point5 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(80.0),
    Geo3DUtil::from_degrees(180.0),
  )?;
  let point6 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(85.0),
    Geo3DUtil::from_degrees(-135.0),
  )?;
  let point7 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(80.0),
    Geo3DUtil::from_degrees(-90.0),
  )?;
  let point8 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(85.0),
    Geo3DUtil::from_degrees(-45.0),
  )?;
  let points = vec![
    point1, point2, point3, point4, point5, point6, point7, point8,
  ];
  let pd = PolygonDescription::new(points);
  GeoPolygonFactory::make_large_geo_polygon(Arc::clone(&SPHERE), &[pd])
}

/// Build one large polygon from two disjoint rings.
fn get_multi_polygon() -> Result<GeoComplexPolygon> {
  // MULTIPOLYGON(((-145.790967486 -5.17543698881, -145.790854979 -5.11348060995, -145.853073512
  // -5.11339421216, -145.853192037 -5.17535061936, -145.790967486 -5.17543698881)),
  // ((-145.8563923 -5.17527125408, -145.856222168 -5.11332154814, -145.918433943 -5.11317773171,
  // -145.918610092 -5.17512738429, -145.8563923 -5.17527125408)))
  let point1 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-5.17543698881),
    Geo3DUtil::from_degrees(-145.790967486),
  )?;
  let point2 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-5.11348060995),
    Geo3DUtil::from_degrees(-145.790854979),
  )?;
  let point3 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-5.11339421216),
    Geo3DUtil::from_degrees(-145.853073512),
  )?;
  let point4 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-5.17535061936),
    Geo3DUtil::from_degrees(-145.853192037),
  )?;
  let points1 = vec![point1, point2, point3, point4];
  let pd1 = PolygonDescription::new(points1);
  let point5 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-5.17527125408),
    Geo3DUtil::from_degrees(-145.8563923),
  )?;
  let point6 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-5.11332154814),
    Geo3DUtil::from_degrees(-145.856222168),
  )?;
  let point7 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-5.11317773171),
    Geo3DUtil::from_degrees(-145.918433943),
  )?;
  let point8 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-5.17512738429),
    Geo3DUtil::from_degrees(-145.918610092),
  )?;
  let points2 = vec![point5, point6, point7, point8];
  let pd2 = PolygonDescription::new(points2);
  let pds = [pd1, pd2];
  GeoPolygonFactory::make_large_geo_polygon(Arc::clone(&SPHERE), &pds)
}

/// Combine two polygons inside the original ring.
fn get_inside_composite_shape() -> Result<GeoCompositeMembershipShape> {
  // MULTIPOLYGON(((19.945091 -60.552631, 20.319948 -61.555652, 20.9 -61.5, 20.9 -61, 19.945091
  // -60.552631)),
  // ((21.1 -61.5,  23.107901 -61.253298, 22.720804 -60.457713,21.1 -61, 21.1 -61.5)))
  let point1 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-60.552631),
    Geo3DUtil::from_degrees(19.945091),
  )?;
  let point2 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-61.555652),
    Geo3DUtil::from_degrees(20.319948),
  )?;
  let point3 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-61.5),
    Geo3DUtil::from_degrees(20.9),
  )?;
  let point4 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-61.0),
    Geo3DUtil::from_degrees(20.9),
  )?;
  let points1 = vec![point1, point2, point3, point4];
  let point5 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-61.5),
    Geo3DUtil::from_degrees(21.1),
  )?;
  let point6 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-61.253298),
    Geo3DUtil::from_degrees(23.107901),
  )?;
  let point7 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-60.457713),
    Geo3DUtil::from_degrees(22.720804),
  )?;
  let point8 = GeoPoint::new(
    &SPHERE,
    Geo3DUtil::from_degrees(-61.0),
    Geo3DUtil::from_degrees(21.1),
  )?;
  let points2 = vec![point5, point6, point7, point8];
  let p1 = GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points1)?
    .expect("The polygon must not degenerate");
  let p2 = GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points2)?
    .expect("The polygon must not degenerate");
  let mut composite_membership_shape = GeoCompositeMembershipShape::new(Arc::clone(&SPHERE));
  composite_membership_shape.add_shape(p1)?;
  composite_membership_shape.add_shape(p2)?;
  Ok(composite_membership_shape)
}
