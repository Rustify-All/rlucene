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
use crate::spatial3d::geom::geo_bbox_factory::GeoBBoxFactory;
use crate::spatial3d::geom::geo_circle_factory::GeoCircleFactory;
use crate::spatial3d::geom::geo_complex_polygon::GeoComplexPolygon;
use crate::spatial3d::geom::geo_composite_membership_shape::GeoCompositeMembershipShape;
use crate::spatial3d::geom::geo_concave_polygon::GeoConcavePolygon;
use crate::spatial3d::geom::geo_path_factory::GeoPathFactory;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_polygon_factory::{GeoPolygonFactory, PolygonDescription};
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_model::SPHERE;
use crate::spatial3d::geom::standard_objects::GeoPolygonEnum;
use std::f64::consts::PI;
use std::sync::Arc;

/// Check relationships between basic polygons and other shapes. Compare a convex
/// polygon, its concave counterpart and a complex polygon built from the same ring.
#[allow(dead_code)] // for quick search
struct TestSimpleGeoPolygonRelationships;

/// The two convex polygons share no points and their edges do not cross.
#[test]
fn test_geo_simple_polygon1() -> Result<()> {
  // POLYGON ((19.845091 -60.452631, 20.119948 -61.655652, 23.207901 -61.453298, 22.820804
  // -60.257713, 19.845091 -60.452631)) disjoint
  let original_convex_pol = build_convex_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let original_concave_pol = build_concave_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let original_complex_pol = build_complex_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let pol_convex = build_convex_geo_polygon(20.0, -60.4, 20.1, -60.4, 20.1, -60.3, 20.0, -60.3)?;

  let pol_concave = build_concave_geo_polygon(20.0, -60.4, 20.1, -60.4, 20.1, -60.3, 20.0, -60.3)?;

  // Convex
  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(DISJOINT, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(CONTAINS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(WITHIN, rel);

  // Concave
  let rel = original_concave_pol.get_relationship(&pol_convex)?;
  assert_eq!(WITHIN, rel);
  let rel = pol_convex.get_relationship(&original_concave_pol)?;
  assert_eq!(CONTAINS, rel);

  let rel = original_concave_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_concave_pol)?;
  assert_eq!(OVERLAPS, rel);

  // Complex
  let rel = original_complex_pol.get_relationship(&pol_convex)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_convex.get_relationship(&original_complex_pol)?;
  assert_eq!(DISJOINT, rel);

  let rel = original_complex_pol.get_relationship(&pol_concave)?;
  assert_eq!(CONTAINS, rel);
  let rel = pol_concave.get_relationship(&original_complex_pol)?;
  assert_eq!(WITHIN, rel);
  Ok(())
}

/// The boundaries cross and some vertices lie inside the other convex polygon.
#[test]
fn test_geo_simple_polygon2() -> Result<()> {
  // POLYGON ((19.845091 -60.452631, 20.119948 -61.655652, 23.207901 -61.453298, 22.820804
  // -60.257713, 19.845091 -60.452631)) disjoint
  let original_convex_pol = build_convex_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let original_concave_pol = build_concave_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let original_complex_pol = build_complex_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  // POLYGON ((20.0 -60.4, 23.1 -60.4, 23.1 -60.3, 20.0  -60.3,20.0 -60.4))
  let pol_convex = build_convex_geo_polygon(20.0, -60.4, 23.1, -60.4, 23.1, -60.3, 20.0, -60.3)?;

  let pol_concave = build_concave_geo_polygon(20.0, -60.4, 23.1, -60.4, 23.1, -60.3, 20.0, -60.3)?;

  // Convex
  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  // Concave
  let rel = original_concave_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_concave_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_concave_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_concave_pol)?;
  assert_eq!(OVERLAPS, rel);

  // Complex
  let rel = original_complex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_complex_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_complex_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_complex_pol)?;
  assert_eq!(OVERLAPS, rel);
  Ok(())
}

/// The smaller convex polygon lies entirely inside the larger one.
#[test]
fn test_geo_simple_polygon3() -> Result<()> {
  // POLYGON ((19.845091 -60.452631, 20.119948 -61.655652, 23.207901 -61.453298, 22.820804
  // -60.257713, 19.845091 -60.452631)) disjoint
  let original_convex_pol = build_convex_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let original_concave_pol = build_concave_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let original_complex_pol = build_complex_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  // POLYGON ((20.0 -61.1, 20.1 -61.1, 20.1 -60.5, 20.0  -60.5,20.0 -61.1))
  let pol_convex = build_convex_geo_polygon(20.0, -61.1, 20.1, -61.1, 20.1, -60.5, 20.0, -60.5)?;

  let pol_concave = build_concave_geo_polygon(20.0, -61.1, 20.1, -61.1, 20.1, -60.5, 20.0, -60.5)?;

  // Convex
  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(WITHIN, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(CONTAINS, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  // Concave
  let rel = original_concave_pol.get_relationship(&pol_concave)?;
  assert_eq!(CONTAINS, rel);
  let rel = pol_concave.get_relationship(&original_concave_pol)?;
  assert_eq!(WITHIN, rel);

  let rel = original_concave_pol.get_relationship(&pol_convex)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_convex.get_relationship(&original_concave_pol)?;
  assert_eq!(DISJOINT, rel);

  // Complex
  let rel = original_complex_pol.get_relationship(&pol_convex)?;
  assert_eq!(WITHIN, rel);
  let rel = pol_convex.get_relationship(&original_complex_pol)?;
  assert_eq!(CONTAINS, rel);

  let rel = original_complex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_complex_pol)?;
  assert_eq!(OVERLAPS, rel);
  Ok(())
}

/// The edges cross even though no vertex lies inside the other convex polygon.
#[test]
fn test_geo_simple_polygon4() -> Result<()> {
  // POLYGON ((19.845091 -60.452631, 20.119948 -61.655652, 23.207901 -61.453298, 22.820804
  // -60.257713, 19.845091 -60.452631)) disjoint
  let original_convex_pol = build_convex_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let original_concave_pol = build_concave_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let original_complex_pol = build_complex_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  // POLYGON ((20.0 -62.4, 20.1 -62.4, 20.1 -60.3, 20.0  -60.3,20.0 -62.4)) intersects no points
  // inside
  let pol_convex = build_convex_geo_polygon(20.0, -62.4, 20.1, -62.4, 20.1, -60.3, 20.0, -60.3)?;

  let pol_concave = build_concave_geo_polygon(20.0, -62.4, 20.1, -62.4, 20.1, -60.3, 20.0, -60.3)?;

  // Convex
  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  // concave
  let rel = original_concave_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_concave_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_concave_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_concave_pol)?;
  assert_eq!(OVERLAPS, rel);

  // Complex
  let rel = original_complex_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_complex_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_complex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_complex_pol)?;
  assert_eq!(OVERLAPS, rel);
  Ok(())
}

/// The smaller polygon lies entirely inside the hole.
#[test]
fn test_geo_simple_polygon_with_hole1() -> Result<()> {
  // POLYGON((-135 -31, -135 -30, -137 -30, -137 -31, -135 -31),(-135.5 -30.7, -135.5 -30.4,
  // -136.5 -30.4, -136.5 -30.7, -135.5 -30.7))
  let hole = build_concave_geo_polygon(-135.5, -30.7, -135.5, -30.4, -136.5, -30.4, -136.5, -30.7)?;
  let original_convex_pol = build_convex_geo_polygon_with_hole(
    -135.0, -31.0, -135.0, -30.0, -137.0, -30.0, -137.0, -31.0, hole,
  )?;

  let hole_inv =
    build_convex_geo_polygon(-135.0, -31.0, -135.0, -30.0, -137.0, -30.0, -137.0, -31.0)?;

  let original_convex_pol_inv = build_concave_geo_polygon_with_hole(
    -135.5, -30.7, -135.5, -30.4, -136.5, -30.4, -136.5, -30.7, hole_inv,
  )?;

  // POLYGON((-135.7 -30.6, -135.7 -30.45, -136 -30.45, -136 -30.6, -135.7 -30.6)) in the hole
  let pol_convex =
    build_convex_geo_polygon(-135.7, -30.6, -135.7, -30.45, -136.0, -30.45, -136.0, -30.6)?;

  let pol_concave =
    build_concave_geo_polygon(-135.7, -30.6, -135.7, -30.45, -136.0, -30.45, -136.0, -30.6)?;

  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(DISJOINT, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(CONTAINS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(WITHIN, rel);

  let rel = original_convex_pol_inv.get_relationship(&pol_convex)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol_inv)?;
  assert_eq!(DISJOINT, rel);

  let rel = original_convex_pol_inv.get_relationship(&pol_concave)?;
  assert_eq!(CONTAINS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol_inv)?;
  assert_eq!(WITHIN, rel);
  Ok(())
}

/// The smaller polygon crosses the boundary of the hole.
#[test]
fn test_geo_simple_polygon_with_hole2() -> Result<()> {
  // POLYGON((-135 -31, -135 -30, -137 -30, -137 -31, -135 -31),(-135.5 -30.7, -135.5 -30.4,
  // -136.5 -30.4, -136.5 -30.7, -135.5 -30.7))
  let hole = build_concave_geo_polygon(-135.5, -30.7, -135.5, -30.4, -136.5, -30.4, -136.5, -30.7)?;
  let original_convex_pol = build_convex_geo_polygon_with_hole(
    -135.0, -31.0, -135.0, -30.0, -137.0, -30.0, -137.0, -31.0, hole,
  )?;

  let hole_inv =
    build_convex_geo_polygon(-135.0, -31.0, -135.0, -30.0, -137.0, -30.0, -137.0, -31.0)?;

  let original_convex_pol_inv = build_concave_geo_polygon_with_hole(
    -135.5, -30.7, -135.5, -30.4, -136.5, -30.4, -136.5, -30.7, hole_inv,
  )?;

  // POLYGON((-135.5 -31.2, -135.5 -30.8, -136 -30.8, -136 -31.2, -135.5 -31.2)) intersects the
  // hole
  let pol_convex =
    build_convex_geo_polygon(-135.5, -30.2, -135.5, -30.8, -136.0, -30.8, -136.0, -30.2)?;

  let pol_concave =
    build_concave_geo_polygon(-135.5, -30.2, -135.5, -30.8, -136.0, -30.8, -136.0, -30.2)?;

  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_convex_pol_inv.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol_inv)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_convex_pol_inv.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol_inv)?;
  assert_eq!(OVERLAPS, rel);
  Ok(())
}

/// The smaller polygon lies inside the outer ring and covers the entire hole.
#[test]
fn test_geo_simple_polygon_with_hole3() -> Result<()> {
  // POLYGON((-135 -31, -135 -30, -137 -30, -137 -31, -135 -31),(-135.5 -30.7, -135.5 -30.4,
  // -136.5 -30.4, -136.5 -30.7, -135.5 -30.7))
  let hole = build_concave_geo_polygon(-135.5, -30.7, -135.5, -30.4, -136.5, -30.4, -136.5, -30.7)?;
  let original_convex_pol = build_convex_geo_polygon_with_hole(
    -135.0, -31.0, -135.0, -30.0, -137.0, -30.0, -137.0, -31.0, hole,
  )?;

  let hole_inv =
    build_convex_geo_polygon(-135.0, -31.0, -135.0, -30.0, -137.0, -30.0, -137.0, -31.0)?;

  let original_convex_pol_inv = build_concave_geo_polygon_with_hole(
    -135.5, -30.7, -135.5, -30.4, -136.5, -30.4, -136.5, -30.7, hole_inv,
  )?;

  // POLYGON((-135.2 -30.8, -135.2 -30.2, -136.8 -30.2, -136.8 -30.8, -135.2 -30.8)) inside the
  // polygon covering the hole
  let pol_convex =
    build_convex_geo_polygon(-135.2, -30.8, -135.2, -30.3, -136.8, -30.2, -136.8, -30.8)?;

  let pol_concave =
    build_concave_geo_polygon(-135.2, -30.8, -135.2, -30.3, -136.8, -30.2, -136.8, -30.8)?;

  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_convex_pol_inv.get_relationship(&pol_convex)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol_inv)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_convex_pol_inv.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol_inv)?;
  assert_eq!(OVERLAPS, rel);
  Ok(())
}

/// The smaller polygon lies inside the outer ring and outside the hole.
#[test]
fn test_geo_simple_polygon_with_hole4() -> Result<()> {
  // POLYGON((-135 -31, -135 -30, -137 -30, -137 -31, -135 -31),(-135.5 -30.7, -135.5 -30.4,
  // -136.5 -30.4, -136.5 -30.7, -135.5 -30.7))
  let hole = build_concave_geo_polygon(-135.5, -30.7, -135.5, -30.4, -136.5, -30.4, -136.5, -30.7)?;
  let original_convex_pol = build_convex_geo_polygon_with_hole(
    -135.0, -31.0, -135.0, -30.0, -137.0, -30.0, -137.0, -31.0, hole,
  )?;

  let hole_inv =
    build_convex_geo_polygon(-135.0, -31.0, -135.0, -30.0, -137.0, -30.0, -137.0, -31.0)?;

  let original_convex_pol_inv = build_concave_geo_polygon_with_hole(
    -135.5, -30.7, -135.5, -30.4, -136.5, -30.4, -136.5, -30.7, hole_inv,
  )?;

  // POLYGON((-135.7 -30.3, -135.7 -30.2, -136 -30.2, -136 -30.3, -135.7 -30.3))inside the polygon
  let pol_convex =
    build_convex_geo_polygon(-135.7, -30.3, -135.7, -30.2, -136.0, -30.2, -136.0, -30.3)?;

  let pol_concave =
    build_concave_geo_polygon(-135.7, -30.3, -135.7, -30.2, -136.0, -30.2, -136.0, -30.3)?;

  let rel = original_convex_pol.get_relationship(&pol_convex)?;
  assert_eq!(WITHIN, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol)?;
  assert_eq!(CONTAINS, rel);

  let rel = original_convex_pol.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);

  let rel = original_convex_pol_inv.get_relationship(&pol_convex)?;
  assert_eq!(WITHIN, rel);
  let rel = pol_convex.get_relationship(&original_convex_pol_inv)?;
  assert_eq!(CONTAINS, rel);

  let rel = original_convex_pol_inv.get_relationship(&pol_concave)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&original_convex_pol_inv)?;
  assert_eq!(OVERLAPS, rel);
  Ok(())
}

/// Compare the three polygon representations against circles at different distances from the ring.
#[test]
fn test_geo_simple_polygon_with_circle() -> Result<()> {
  // POLYGON ((19.845091 -60.452631, 20.119948 -61.655652, 23.207901 -61.453298, 22.820804
  // -60.257713, 19.845091 -60.452631)) disjoint
  let original_convex_pol = build_convex_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let original_concave_pol = build_concave_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let original_complex_pol = build_complex_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let out_circle = GeoCircleFactory::make_geo_circle(
    Arc::clone(&SPHERE),
    Geo3DUtil::from_degrees(-70.0),
    Geo3DUtil::from_degrees(23.0),
    Geo3DUtil::from_degrees(1.0),
  )?;
  let rel = original_convex_pol.get_relationship(&out_circle)?;
  assert_eq!(DISJOINT, rel);
  let rel = original_concave_pol.get_relationship(&out_circle)?;
  assert_eq!(WITHIN, rel);
  let rel = original_complex_pol.get_relationship(&out_circle)?;
  assert_eq!(DISJOINT, rel);

  let overlap_circle = GeoCircleFactory::make_geo_circle(
    Arc::clone(&SPHERE),
    Geo3DUtil::from_degrees(-61.5),
    Geo3DUtil::from_degrees(20.0),
    Geo3DUtil::from_degrees(1.0),
  )?;
  let rel = original_convex_pol.get_relationship(&overlap_circle)?;
  assert_eq!(OVERLAPS, rel);
  let rel = original_concave_pol.get_relationship(&overlap_circle)?;
  assert_eq!(OVERLAPS, rel);
  let rel = original_complex_pol.get_relationship(&overlap_circle)?;
  assert_eq!(OVERLAPS, rel);

  let in_circle = GeoCircleFactory::make_geo_circle(
    Arc::clone(&SPHERE),
    Geo3DUtil::from_degrees(-61.0),
    Geo3DUtil::from_degrees(21.0),
    Geo3DUtil::from_degrees(0.1),
  )?;
  let rel = original_convex_pol.get_relationship(&in_circle)?;
  assert_eq!(WITHIN, rel);
  let rel = original_concave_pol.get_relationship(&in_circle)?;
  assert_eq!(DISJOINT, rel);
  let rel = original_complex_pol.get_relationship(&in_circle)?;
  assert_eq!(WITHIN, rel);

  let on_circle = GeoCircleFactory::make_geo_circle(
    Arc::clone(&SPHERE),
    Geo3DUtil::from_degrees(-61.0),
    Geo3DUtil::from_degrees(21.0),
    Geo3DUtil::from_degrees(10.0),
  )?;
  let rel = original_convex_pol.get_relationship(&on_circle)?;
  assert_eq!(CONTAINS, rel);
  let rel = original_concave_pol.get_relationship(&on_circle)?;
  assert_eq!(OVERLAPS, rel);
  let rel = original_complex_pol.get_relationship(&on_circle)?;
  assert_eq!(CONTAINS, rel);
  Ok(())
}

/// Compare bounding boxes against the convex, concave and complex polygons.
#[test]
fn test_geo_simple_polygon_with_bbox() -> Result<()> {
  // POLYGON ((19.845091 -60.452631, 20.119948 -61.655652, 23.207901 -61.453298, 22.820804
  // -60.257713, 19.845091 -60.452631)) disjoint
  let original_convex_pol = build_convex_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let original_concave_pol = build_concave_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let original_complex_pol = build_complex_geo_polygon(
    19.84509, -60.452631, 20.119948, -61.655652, 23.207901, -61.453298, 22.820804, -60.257713,
  )?;

  let out_rectangle = GeoBBoxFactory::make_geo_bbox(
    Arc::clone(&SPHERE),
    Geo3DUtil::from_degrees(-69.0),
    Geo3DUtil::from_degrees(-70.0),
    Geo3DUtil::from_degrees(22.0),
    Geo3DUtil::from_degrees(23.0),
  )?;
  let rel = original_convex_pol.get_relationship(&out_rectangle)?;
  assert_eq!(DISJOINT, rel);
  let rel = out_rectangle.get_relationship(&original_convex_pol)?;
  assert_eq!(DISJOINT, rel);
  let rel = original_concave_pol.get_relationship(&out_rectangle)?;
  assert_eq!(WITHIN, rel);
  let rel = original_complex_pol.get_relationship(&out_rectangle)?;
  assert_eq!(DISJOINT, rel);

  let overlap_rectangle = GeoBBoxFactory::make_geo_bbox(
    Arc::clone(&SPHERE),
    Geo3DUtil::from_degrees(-61.0),
    Geo3DUtil::from_degrees(-62.0),
    Geo3DUtil::from_degrees(22.0),
    Geo3DUtil::from_degrees(23.0),
  )?;
  let rel = original_convex_pol.get_relationship(&overlap_rectangle)?;
  assert_eq!(OVERLAPS, rel);
  let rel = overlap_rectangle.get_relationship(&original_convex_pol)?;
  assert_eq!(OVERLAPS, rel);
  let rel = original_concave_pol.get_relationship(&overlap_rectangle)?;
  assert_eq!(OVERLAPS, rel);
  let rel = original_complex_pol.get_relationship(&overlap_rectangle)?;
  assert_eq!(OVERLAPS, rel);

  let in_rectangle = GeoBBoxFactory::make_geo_bbox(
    Arc::clone(&SPHERE),
    Geo3DUtil::from_degrees(-61.0),
    Geo3DUtil::from_degrees(-61.1),
    Geo3DUtil::from_degrees(22.5),
    Geo3DUtil::from_degrees(23.0),
  )?;
  let rel = original_convex_pol.get_relationship(&in_rectangle)?;
  assert_eq!(WITHIN, rel);
  let rel = in_rectangle.get_relationship(&original_convex_pol)?;
  assert_eq!(CONTAINS, rel);
  let rel = original_concave_pol.get_relationship(&in_rectangle)?;
  assert_eq!(DISJOINT, rel);
  let rel = original_complex_pol.get_relationship(&in_rectangle)?;
  assert_eq!(WITHIN, rel);

  let on_rectangle = GeoBBoxFactory::make_geo_bbox(
    Arc::clone(&SPHERE),
    Geo3DUtil::from_degrees(-59.0),
    Geo3DUtil::from_degrees(-64.1),
    Geo3DUtil::from_degrees(18.5),
    Geo3DUtil::from_degrees(27.0),
  )?;
  let rel = original_convex_pol.get_relationship(&on_rectangle)?;
  assert_eq!(CONTAINS, rel);
  let rel = on_rectangle.get_relationship(&original_convex_pol)?;
  assert_eq!(WITHIN, rel);
  let rel = original_concave_pol.get_relationship(&on_rectangle)?;
  assert_eq!(OVERLAPS, rel);
  let rel = original_complex_pol.get_relationship(&on_rectangle)?;
  assert_eq!(CONTAINS, rel);
  Ok(())
}

/// Check a polygon between, across and around the components of a multi-polygon.
#[test]
fn test_geo_simple_polygon_with_composite() -> Result<()> {
  let shape = get_composite_shape()?;

  // POLYGON((-145.8555 -5.13, -145.8540 -5.13, -145.8540 -5.12, -145.8555 -5.12, -145.8555
  // -5.13))
  let pol_convex = build_convex_geo_polygon(
    -145.8555, -5.13, -145.8540, -5.13, -145.8540, -5.12, -145.8555, -5.12,
  )?;

  let pol_concave = build_concave_geo_polygon(
    -145.8555, -5.13, -145.8540, -5.13, -145.8540, -5.12, -145.8555, -5.12,
  )?;

  let rel = pol_convex.get_relationship(&shape)?;
  assert_eq!(DISJOINT, rel);
  let rel = pol_concave.get_relationship(&shape)?;
  assert_eq!(WITHIN, rel);

  // POLYGON((-145.8555 -5.13, -145.85 -5.13, -145.85 -5.12, -145.8555 -5.12, -145.8555 -5.13))
  let pol_convex = build_convex_geo_polygon(
    -145.8555, -5.13, -145.85, -5.13, -145.85, -5.12, -145.8555, -5.12,
  )?;

  let pol_concave = build_concave_geo_polygon(
    -145.8555, -5.13, -145.85, -5.13, -145.85, -5.12, -145.8555, -5.12,
  )?;

  let rel = pol_convex.get_relationship(&shape)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&shape)?;
  assert_eq!(OVERLAPS, rel);

  // POLYGON((-146 -5.18, -145.854 -5.18, -145.854 -5.11, -146 -5.11, -146 -5.18))
  // The polygon overlaps one of the shapes.
  let pol_convex = build_convex_geo_polygon(
    -146.0, -5.18, -145.854, -5.18, -145.854, -5.11, -146.0, -5.11,
  )?;

  let pol_concave = build_concave_geo_polygon(
    -146.0, -5.18, -145.854, -5.18, -145.854, -5.11, -146.0, -5.11,
  )?;

  let rel = pol_convex.get_relationship(&shape)?;
  assert_eq!(OVERLAPS, rel);
  let rel = pol_concave.get_relationship(&shape)?;
  assert_eq!(OVERLAPS, rel);

  // POLYGON((-145.88 -5.13, -145.87 -5.13, -145.87 -5.12, -145.88 -5.12, -145.88 -5.13))
  let pol_convex = build_convex_geo_polygon(
    -145.88, -5.13, -145.87, -5.13, -145.87, -5.12, -145.88, -5.12,
  )?;

  let pol_concave = build_concave_geo_polygon(
    -145.88, -5.13, -145.87, -5.13, -145.87, -5.12, -145.88, -5.12,
  )?;

  let rel = pol_convex.get_relationship(&shape)?;
  assert_eq!(CONTAINS, rel);
  let rel = pol_concave.get_relationship(&shape)?;
  assert_eq!(OVERLAPS, rel);
  Ok(())
}

/// A box reduced to a point lies on a corner of another box.
#[test]
fn test_degenerated_point_intersect_shape() -> Result<()> {
  let bbox1 = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), 1.0, 0.0, 0.0, 1.0)?;
  let bbox2 = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), 1.0, 1.0, 1.0, 1.0)?;
  let rel = bbox1.get_relationship(&bbox2)?;
  // The point lies on the edge. One plane of the box intersects it, yielding OVERLAPS.
  assert_eq!(OVERLAPS, rel);
  let rel = bbox2.get_relationship(&bbox1)?;
  // The point cannot identify the box edge, so the membership check yields CONTAINS.
  assert_eq!(CONTAINS, rel);
  Ok(())
}

/// At the north pole all longitudes describe the same point.
#[test]
fn test_degenerated_point_in_pole() -> Result<()> {
  let bbox1 = GeoBBoxFactory::make_geo_bbox(Arc::clone(&SPHERE), PI * 0.5, PI * 0.5, 0.0, 0.0)?;
  let point = GeoPoint::new(&SPHERE, PI * 0.5, PI)?;
  println!("bbox1 = {bbox1}; point = {point}");
  assert!(bbox1.is_within_vector(&point)?);
  Ok(())
}

/// Compare a path of zero width to a path with the same endpoints and positive width.
#[test]
fn test_degenerate_path_shape() -> Result<()> {
  let point1 = GeoPoint::new(&SPHERE, 0.0, 0.0)?;
  let point2 = GeoPoint::new(&SPHERE, 0.0, 1.0)?;
  let point_path1 = vec![point1, point2];
  let path1 = GeoPathFactory::make_geo_path(Arc::clone(&SPHERE), 0.0, point_path1.clone())?;
  let path2 = GeoPathFactory::make_geo_path(Arc::clone(&SPHERE), 1.0, point_path1)?;
  println!("path1 = {path1} path2 = {path2}");
  let rel = path1.get_relationship(&path2)?;
  // A path endpoint inside the shape counts as an intersection.
  assert_eq!(CONTAINS, rel);
  let rel = path2.get_relationship(&path1)?;
  assert_eq!(WITHIN, rel);
  Ok(())
}

/// Construct a four-vertex polygon from longitude and latitude pairs in degrees.
#[allow(clippy::too_many_arguments)]
fn build_convex_geo_polygon(
  lon1: f64,
  lat1: f64,
  lon2: f64,
  lat2: f64,
  lon3: f64,
  lat3: f64,
  lon4: f64,
  lat4: f64,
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
  let points = vec![point1, point2, point3, point4];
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

/// Index the ring as a single large polygon.
#[allow(clippy::too_many_arguments)]
fn build_complex_geo_polygon(
  lon1: f64,
  lat1: f64,
  lon2: f64,
  lat2: f64,
  lon3: f64,
  lat3: f64,
  lon4: f64,
  lat4: f64,
) -> Result<GeoComplexPolygon> {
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
  let pd = PolygonDescription::new(points);
  GeoPolygonFactory::make_large_geo_polygon(Arc::clone(&SPHERE), &[pd])
}

/// Use the supplied concave polygon to exclude the hole.
#[allow(clippy::too_many_arguments)]
fn build_convex_geo_polygon_with_hole(
  lon1: f64,
  lat1: f64,
  lon2: f64,
  lat2: f64,
  lon3: f64,
  lat3: f64,
  lon4: f64,
  lat4: f64,
  hole: GeoConcavePolygon,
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
  let points = vec![point1, point2, point3, point4];
  Ok(
    GeoPolygonFactory::make_geo_polygon_with_holes(
      Arc::clone(&SPHERE),
      points,
      Some(vec![hole.into()]),
    )?
    .expect("The polygon must not degenerate"),
  )
}

/// Build the equivalent region with the two rings interchanged.
#[allow(clippy::too_many_arguments)]
fn build_concave_geo_polygon_with_hole(
  lon1: f64,
  lat1: f64,
  lon2: f64,
  lat2: f64,
  lon3: f64,
  lat3: f64,
  lon4: f64,
  lat4: f64,
  hole: GeoPolygonEnum,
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
  GeoPolygonFactory::make_geo_concave_polygon_with_holes(
    Arc::clone(&SPHERE),
    points,
    Some(vec![hole]),
  )
}

/// Combine two disjoint polygons into one membership shape.
fn get_composite_shape() -> Result<GeoCompositeMembershipShape> {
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
  let pol1 = GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points1)?
    .expect("The polygon must not degenerate");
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
  let pol2 = GeoPolygonFactory::make_geo_polygon(Arc::clone(&SPHERE), points2)?
    .expect("The polygon must not degenerate");
  let mut composite = GeoCompositeMembershipShape::new(Arc::clone(&SPHERE));
  composite.add_shape(pol1)?;
  composite.add_shape(pol2)?;
  Ok(composite)
}
