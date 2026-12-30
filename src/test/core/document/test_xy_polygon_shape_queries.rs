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
use crate::core::document::fields::Fields;
use crate::core::document::shape_field::QueryRelation;
use crate::core::document::xy_shape::XYShape;
use crate::core::geo::component2d::{Component2D, WithinRelation};
use crate::core::geo::xy_geometry::XYGeometryEnum;
use crate::core::geo::xy_polygon::XYPolygon;
use crate::core::util::error::lucene_error::Result;
use crate::test::core::document::base_spatial_test_case::{BaseSpatialTestCase, Validator};
use crate::test::core::document::base_xy_shape_test_case::{
  BaseXYShapeTestCaseHook, BaseXYShapeTestCaseOwner, ShapeType, XYEncoder,
};
use crate::test_framework::core::util::lucene_test_case::random;
use rand::Rng;

/// Exercises box, line, polygon, point and distance queries over `XYShape`.
/// Each nonmissing value represents one Cartesian polygon.
struct TestXYPolygonShapeQueries;

impl BaseXYShapeTestCaseHook for TestXYPolygonShapeQueries {
  type Shape = XYPolygon;
  type Validator = PolygonValidator;

  fn get_shape_type(&self) -> ShapeType {
    ShapeType::Polygon
  }

  fn next_shape<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Self::Shape> {
    let XYGeometryEnum::Polygon(polygon) = self.get_shape_type().next_shape(random)? else {
      unreachable!("ShapeType::Polygon must produce an XYPolygon");
    };
    Ok(polygon)
  }

  fn create_indexable_fields(&self, field: &str, polygon: &Self::Shape) -> Result<Vec<Fields>> {
    XYShape::create_indexable_fields_from_polygon(field, polygon)
  }

  fn get_validator(&self, encoder: XYEncoder) -> Self::Validator {
    PolygonValidator::new(encoder)
  }
}

#[derive(Clone, Copy)]
pub(crate) struct PolygonValidator {
  encoder: XYEncoder,
  query_relation: QueryRelation,
}

impl PolygonValidator {
  pub(crate) fn new(encoder: XYEncoder) -> Self {
    Self {
      encoder,
      query_relation: QueryRelation::Intersects,
    }
  }
}

impl Validator for PolygonValidator {
  type Shape = XYPolygon;
  type Encoder = XYEncoder;

  fn encoder(&self) -> &Self::Encoder {
    &self.encoder
  }

  fn query_relation(&self) -> QueryRelation {
    self.query_relation
  }

  fn set_relation(&mut self, relation: QueryRelation) {
    self.query_relation = relation;
  }

  fn test_component_query_with_shape<T: Component2D>(
    &self,
    query: &T,
    polygon: &Self::Shape,
  ) -> Result<bool> {
    if self.query_relation == QueryRelation::Contains {
      return Ok(
        self.test_within_query(
          query,
          &XYShape::create_indexable_fields_from_polygon("dummy", polygon)?,
        )? == WithinRelation::Candidate,
      );
    }
    self.test_component_query(
      query,
      &XYShape::create_indexable_fields_from_polygon("dummy", polygon)?,
    )
  }
}

fn run_case<F>(f: F) -> Result<()>
where
  F: FnOnce(
    &BaseXYShapeTestCaseOwner<TestXYPolygonShapeQueries>,
    &mut rand::rngs::StdRng,
  ) -> Result<()>,
{
  let mut random = random();
  let case = BaseXYShapeTestCaseOwner::new(TestXYPolygonShapeQueries);
  f(&case, &mut random)
}

mod xy_polygon_shape_queries_tests {
  #[cfg(feature = "nightly")]
  use super::*;

  #[cfg(feature = "nightly")]
  #[test]
  #[ignore = "nightly"]
  fn test_random_big() -> Result<()> {
    run_case(|case, random| case.do_test_random(random, 25_000))
  }
}

mod base_spatial_test_case_tests {
  use super::*;

  #[test]
  fn test_same_shape_many_times() -> Result<()> {
    run_case(|case, random| case.test_same_shape_many_times(random))
  }

  #[test]
  fn test_low_cardinality_shape_many_times() -> Result<()> {
    run_case(|case, random| case.test_low_cardinality_shape_many_times(random))
  }

  #[test]
  fn test_random_tiny() -> Result<()> {
    run_case(|case, random| case.test_random_tiny(random))
  }

  #[test]
  fn test_random_medium() -> Result<()> {
    run_case(|case, random| case.test_random_medium(random))
  }
}
