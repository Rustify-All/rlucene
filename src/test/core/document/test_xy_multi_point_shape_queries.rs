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
use crate::core::geo::component2d::Component2D;
use crate::core::geo::xy_point::XYPoint;
use crate::core::util::error::lucene_error::Result;
use crate::test::core::document::base_spatial_test_case::{BaseSpatialTestCase, Validator};
use crate::test::core::document::base_xy_shape_test_case::{
  BaseXYShapeTestCaseHook, BaseXYShapeTestCaseOwner, ShapeType, XYEncoder,
};
use crate::test::core::document::test_xy_point_shape_queries::PointValidator;
use crate::test_framework::core::geo::ShapeTestUtil;
use crate::test_framework::core::util::lucene_test_case::random;
use rand::{Rng, RngExt};

/// Exercises box, line, polygon, point and distance queries over `XYShape`.
/// Each nonmissing value represents one to four Cartesian points.
struct TestXYMultiPointShapeQueries;

impl BaseXYShapeTestCaseHook for TestXYMultiPointShapeQueries {
  type Shape = Vec<XYPoint>;
  type Validator = MultiPointValidator;

  fn get_shape_type(&self) -> ShapeType {
    ShapeType::Point
  }

  fn next_shape<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Self::Shape> {
    let n = random.random_range(0..4usize) + 1;
    let mut points = Vec::with_capacity(n);
    for _ in 0..n {
      points.push(ShapeTestUtil::next_xy_point(random)?);
    }
    Ok(points)
  }

  fn create_indexable_fields(&self, name: &str, points: &Self::Shape) -> Result<Vec<Fields>> {
    let mut all_fields = Vec::new();
    for point in points {
      let fields = XYShape::create_indexable_fields(name, point.get_x(), point.get_y())?;
      all_fields.extend(fields);
    }
    Ok(all_fields)
  }

  fn get_validator(&self, encoder: XYEncoder) -> Self::Validator {
    MultiPointValidator::new(encoder)
  }
}

#[derive(Clone, Copy)]
struct MultiPointValidator {
  encoder: XYEncoder,
  query_relation: QueryRelation,
  point_validator: PointValidator,
}

impl MultiPointValidator {
  fn new(encoder: XYEncoder) -> Self {
    Self {
      encoder,
      query_relation: QueryRelation::Intersects,
      point_validator: PointValidator::new(encoder),
    }
  }
}

impl Validator for MultiPointValidator {
  type Shape = Vec<XYPoint>;
  type Encoder = XYEncoder;

  fn encoder(&self) -> &Self::Encoder {
    &self.encoder
  }

  fn query_relation(&self) -> QueryRelation {
    self.query_relation
  }

  fn set_relation(&mut self, relation: QueryRelation) {
    self.query_relation = relation;
    self.point_validator.set_relation(relation);
  }

  #[allow(clippy::if_same_then_else)]
  fn test_component_query_with_shape<T: Component2D>(
    &self,
    query: &T,
    points: &Self::Shape,
  ) -> Result<bool> {
    for point in points {
      let b = self
        .point_validator
        .test_component_query_with_shape(query, point)?;
      if b && self.query_relation == QueryRelation::Intersects {
        return Ok(true);
      } else if b && self.query_relation == QueryRelation::Contains {
        return Ok(true);
      } else if !b && self.query_relation == QueryRelation::Disjoint {
        return Ok(false);
      } else if !b && self.query_relation == QueryRelation::Within {
        return Ok(false);
      }
    }
    Ok(
      self.query_relation != QueryRelation::Intersects
        && self.query_relation != QueryRelation::Contains,
    )
  }
}

fn run_case<F>(f: F) -> Result<()>
where
  F: FnOnce(
    &BaseXYShapeTestCaseOwner<TestXYMultiPointShapeQueries>,
    &mut rand::rngs::StdRng,
  ) -> Result<()>,
{
  let mut random = random();
  let case = BaseXYShapeTestCaseOwner::new(TestXYMultiPointShapeQueries);
  f(&case, &mut random)
}

mod xy_multi_point_shape_queries_tests {
  #[cfg(feature = "nightly")]
  use super::*;

  #[cfg(feature = "nightly")]
  #[test]
  #[ignore = "nightly"]
  fn test_random_big() -> Result<()> {
    run_case(|case, random| case.do_test_random(random, 10_000))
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
