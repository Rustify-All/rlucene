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
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::membership::Membership;
use crate::test::spatial3d::random_geo_3d_shape_generator::{
  CONCAVE_SIMPLE_POLYGON, CONVEX_POLYGON, CONVEX_SIMPLE_POLYGON, Constraints, LINE, POINT,
  get_empty_constraint, is_concave, random_convex_shape_type, random_geo_area_shape,
  random_geo_area_shape_type, random_geo_area_shape_with_constraints,
  random_geo_point_with_constraints, random_geo_shape_with_constraints, random_planet_model,
  random_shape_type,
};
use crate::test_framework::core::util::lucene_test_case::random;

/// Random tests of the relationships between area shapes and other shapes.
#[allow(dead_code)] // for quick search
struct TestRandomGeoShapeRelationship;

/// A point within a reference polygon inside the shape must be inside it.
#[test]
fn test_random_point_within() -> Result<()> {
  let mut random = random();
  let reference_shape_type = CONVEX_POLYGON;
  let planet_model = random_planet_model(&mut random)?;
  let mut shape_type = random_shape_type(&mut random);
  while shape_type == POINT || shape_type == LINE {
    shape_type = random_shape_type(&mut random);
  }
  let (shape, point) = loop {
    let shape = random_geo_area_shape(&mut random, shape_type, &planet_model)?;
    let mut constraints = get_empty_constraint();
    constraints.put(shape.clone(), WITHIN);
    if let Some(reference) = random_geo_area_shape_with_constraints(
      &mut random,
      reference_shape_type,
      &planet_model,
      &constraints,
    )? {
      constraints = Constraints::default();
      constraints.put(reference, WITHIN);
      if let Some(point) =
        random_geo_point_with_constraints(&mut random, &planet_model, &constraints)?
      {
        break (shape, point);
      }
    }
  };
  let message = format!("shape: {shape}\npoint: {point}");
  assert!(shape.is_within_vector(&point)?, "{message}");
  Ok(())
}

/// A point within a reference polygon disjoint from the shape must be outside it.
#[test]
fn test_random_point_not_within() -> Result<()> {
  let mut random = random();
  let reference_shape_type = CONVEX_POLYGON;
  let planet_model = random_planet_model(&mut random)?;
  let shape_type = random_shape_type(&mut random);

  let (shape, point) = loop {
    let shape = random_geo_area_shape(&mut random, shape_type, &planet_model)?;
    let mut constraints = get_empty_constraint();
    constraints.put(shape.clone(), DISJOINT);
    if let Some(reference) = random_geo_area_shape_with_constraints(
      &mut random,
      reference_shape_type,
      &planet_model,
      &constraints,
    )? {
      constraints = Constraints::default();
      constraints.put(reference, WITHIN);
      if let Some(point) =
        random_geo_point_with_constraints(&mut random, &planet_model, &constraints)?
      {
        break (shape, point);
      }
    }
  };
  let message = format!("shape: {shape}\npoint: {point}");
  assert!(!shape.is_within_vector(&point)?, "{message}");
  Ok(())
}

/// Shapes within a disjoint triangle are also disjoint. Both shapes cannot be concave.
#[test]
fn test_random_disjoint() -> Result<()> {
  let mut random = random();
  let reference_shape_type = CONVEX_SIMPLE_POLYGON;
  let planet_model = random_planet_model(&mut random)?;
  let geo_area_shape_type = random_geo_area_shape_type(&mut random);
  let shape_type = random_convex_shape_type(&mut random);
  let (geo_area_shape, shape) = loop {
    let geo_area_shape = random_geo_area_shape(&mut random, geo_area_shape_type, &planet_model)?;
    let mut constraints = Constraints::default();
    constraints.put(geo_area_shape.clone(), DISJOINT);
    if let Some(reference) = random_geo_area_shape_with_constraints(
      &mut random,
      reference_shape_type,
      &planet_model,
      &constraints,
    )? {
      constraints = get_empty_constraint();
      constraints.put(reference, WITHIN);
      if let Some(shape) =
        random_geo_shape_with_constraints(&mut random, shape_type, &planet_model, &constraints)?
      {
        break (geo_area_shape, shape);
      }
    }
  };
  let message = format!("geoAreaShape: {geo_area_shape}\nshape: {shape}");
  let rel = geo_area_shape.get_relationship(&shape)?;
  assert_eq!(DISJOINT, rel, "{message}");
  // Every generated variant also implements GeoArea.
  let rel = shape.get_relationship(&geo_area_shape)?;
  assert_eq!(DISJOINT, rel, "{message}");
  Ok(())
}

/// Build a shape within a triangle inside the area. A convex area requires a convex shape.
#[test]
fn test_random_with_in() -> Result<()> {
  let mut random = random();
  let planet_model = random_planet_model(&mut random)?;
  let mut geo_area_shape_type = random_geo_area_shape_type(&mut random);
  // Points and lines have no area.
  while geo_area_shape_type == POINT || geo_area_shape_type == LINE {
    geo_area_shape_type = random_geo_area_shape_type(&mut random);
  }
  let mut shape_type = LINE;
  let mut reference_shape_type = CONVEX_SIMPLE_POLYGON;
  if !is_concave(geo_area_shape_type) {
    shape_type = random_convex_shape_type(&mut random);
  }
  if is_concave(shape_type) {
    reference_shape_type = CONCAVE_SIMPLE_POLYGON;
  }
  let (geo_area_shape, shape) = loop {
    let geo_area_shape = random_geo_area_shape(&mut random, geo_area_shape_type, &planet_model)?;
    let mut constraints = Constraints::default();
    constraints.put(geo_area_shape.clone(), WITHIN);
    if let Some(reference) = random_geo_area_shape_with_constraints(
      &mut random,
      reference_shape_type,
      &planet_model,
      &constraints,
    )? {
      constraints = Constraints::default();
      constraints.put(reference, WITHIN);
      if let Some(shape) =
        random_geo_shape_with_constraints(&mut random, shape_type, &planet_model, &constraints)?
      {
        break (geo_area_shape, shape);
      }
    }
  };
  let message = format!("geoAreaShape: {geo_area_shape}\nshape: {shape}");
  let rel = geo_area_shape.get_relationship(&shape)?;
  assert_eq!(WITHIN, rel, "{message}");
  // Every generated variant also implements GeoArea.
  let rel = shape.get_relationship(&geo_area_shape)?;
  assert_eq!(CONTAINS, rel, "{message}");
  Ok(())
}

/// Contain a triangle that contains the area. A concave area requires a concave shape.
// Some constraint combinations can take many minutes.
#[cfg(feature = "nightly")]
#[test]
#[ignore = "nightly"]
fn test_random_contains() -> Result<()> {
  use crate::test::spatial3d::random_geo_3d_shape_generator::{
    COLLECTION, random_concave_shape_type,
  };

  let mut random = random();
  let mut reference_shape_type = CONVEX_SIMPLE_POLYGON;
  let planet_model = random_planet_model(&mut random)?;
  let mut geo_area_shape_type = random_geo_area_shape_type(&mut random);
  while geo_area_shape_type == COLLECTION {
    geo_area_shape_type = random_geo_area_shape_type(&mut random);
  }
  let mut shape_type = random_shape_type(&mut random);
  while shape_type == POINT || shape_type == LINE {
    shape_type = random_shape_type(&mut random);
  }
  if is_concave(geo_area_shape_type) {
    shape_type = random_concave_shape_type(&mut random);
  }
  if is_concave(shape_type) {
    reference_shape_type = CONCAVE_SIMPLE_POLYGON;
  }
  let (geo_area_shape, shape) = loop {
    let geo_area_shape = random_geo_area_shape(&mut random, geo_area_shape_type, &planet_model)?;
    let mut constraints = get_empty_constraint();
    constraints.put(geo_area_shape.clone(), CONTAINS);
    if let Some(reference) = random_geo_area_shape_with_constraints(
      &mut random,
      reference_shape_type,
      &planet_model,
      &constraints,
    )? {
      constraints = get_empty_constraint();
      constraints.put(reference, CONTAINS);
      if let Some(shape) =
        random_geo_shape_with_constraints(&mut random, shape_type, &planet_model, &constraints)?
      {
        break (geo_area_shape, shape);
      }
    }
  };
  let message = format!("geoAreaShape: {geo_area_shape}\nshape: {shape}");
  let rel = geo_area_shape.get_relationship(&shape)?;
  assert_eq!(CONTAINS, rel, "{message}");
  // Every generated variant also implements GeoArea.
  let rel = shape.get_relationship(&geo_area_shape)?;
  assert_eq!(WITHIN, rel, "{message}");
  Ok(())
}

/// Contains one internal and one external triangle while missing another internal triangle.
#[test]
fn test_random_overlaps() -> Result<()> {
  let mut random = random();
  let planet_model = random_planet_model(&mut random)?;
  let mut geo_area_shape_type = random_geo_area_shape_type(&mut random);
  while geo_area_shape_type == POINT || geo_area_shape_type == LINE {
    geo_area_shape_type = random_geo_area_shape_type(&mut random);
  }
  let mut shape_type = random_shape_type(&mut random);
  while shape_type == POINT || shape_type == LINE {
    shape_type = random_shape_type(&mut random);
  }
  let (geo_area_shape, shape) = loop {
    let geo_area_shape = random_geo_area_shape(&mut random, geo_area_shape_type, &planet_model)?;
    let mut constraints = get_empty_constraint();
    constraints.put(geo_area_shape.clone(), WITHIN);
    let Some(reference1) = random_geo_area_shape_with_constraints(
      &mut random,
      CONVEX_SIMPLE_POLYGON,
      &planet_model,
      &constraints,
    )?
    else {
      continue;
    };
    constraints = get_empty_constraint();
    constraints.put(geo_area_shape.clone(), WITHIN);
    constraints.put(reference1.clone(), DISJOINT);
    let Some(reference2) = random_geo_area_shape_with_constraints(
      &mut random,
      CONVEX_SIMPLE_POLYGON,
      &planet_model,
      &constraints,
    )?
    else {
      continue;
    };
    constraints = get_empty_constraint();
    constraints.put(geo_area_shape.clone(), DISJOINT);
    if let Some(reference3) = random_geo_area_shape_with_constraints(
      &mut random,
      CONVEX_SIMPLE_POLYGON,
      &planet_model,
      &constraints,
    )? {
      constraints = Constraints::default();
      constraints.put(reference1, DISJOINT);
      constraints.put(reference2, CONTAINS);
      constraints.put(reference3, CONTAINS);
      if let Some(shape) =
        random_geo_shape_with_constraints(&mut random, shape_type, &planet_model, &constraints)?
      {
        break (geo_area_shape, shape);
      }
    }
  };
  let message = format!("geoAreaShape: {geo_area_shape}\nshape: {shape}");
  let rel = geo_area_shape.get_relationship(&shape)?;
  assert_eq!(OVERLAPS, rel, "{message}");
  // Every generated variant also implements GeoArea.
  let rel = shape.get_relationship(&geo_area_shape)?;
  assert_eq!(OVERLAPS, rel, "{message}");
  Ok(())
}
