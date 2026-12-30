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
use crate::core::geo::xy_line::XYLine;
use crate::core::geo::xy_point::XYPoint;
use crate::core::util::error::lucene_error::Result;
use crate::test::core::document::base_spatial_test_case::{BaseSpatialTestCase, Validator};
use crate::test::core::document::base_xy_shape_test_case::{
  BaseXYShapeTestCaseHook, BaseXYShapeTestCaseOwner, ShapeType, XYEncoder,
};
use crate::test_framework::core::geo::ShapeTestUtil;
use crate::test_framework::core::util::lucene_test_case::random;
use rand::{Rng, RngExt};

/// Exercises box, line, polygon, point and distance queries over `XYShape`.
/// Each nonmissing value represents one Cartesian point.
struct TestXYPointShapeQueries;

impl BaseXYShapeTestCaseHook for TestXYPointShapeQueries {
  type Shape = XYPoint;
  type Validator = PointValidator;

  fn get_shape_type(&self) -> ShapeType {
    ShapeType::Point
  }

  fn next_shape<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Self::Shape> {
    let XYGeometryEnum::Point(point) = self.get_shape_type().next_shape(random)? else {
      unreachable!("ShapeType::Point must produce an XYPoint");
    };
    Ok(point)
  }

  fn random_query_line<R: Rng + ?Sized>(
    &self,
    random: &mut R,
    shapes: &[Option<Self::Shape>],
  ) -> Result<XYLine> {
    if random.random_range(0..100) == 42 {
      // Reuse some indexed points as query line vertices to exercise intersections.
      let mut max_bound = (shapes.len() as f64 * 0.1).floor() as usize;
      if max_bound < 2 {
        max_bound = shapes.len();
      }
      let mut x = vec![0.0; random.random_range(2..=max_bound)];
      let mut y = vec![0.0; x.len()];
      let mut i = 0;
      let mut j = 0;
      while j < x.len() && i < shapes.len() {
        let point = &shapes[i];
        if random.random_bool(0.5)
          && let Some(point) = point
        {
          x[j] = point.get_x();
          y[j] = point.get_y();
        } else {
          x[j] = ShapeTestUtil::next_float(random);
          y[j] = ShapeTestUtil::next_float(random);
        }
        i += 1;
        j += 1;
      }
      return XYLine::new(x, y);
    }
    self.next_line(random)
  }

  fn create_indexable_fields(&self, field: &str, point: &Self::Shape) -> Result<Vec<Fields>> {
    XYShape::create_indexable_fields(field, point.get_x(), point.get_y())
  }

  fn get_validator(&self, encoder: XYEncoder) -> Self::Validator {
    PointValidator::new(encoder)
  }
}

#[derive(Clone, Copy)]
pub(crate) struct PointValidator {
  encoder: XYEncoder,
  query_relation: QueryRelation,
}

impl PointValidator {
  pub(crate) fn new(encoder: XYEncoder) -> Self {
    Self {
      encoder,
      query_relation: QueryRelation::Intersects,
    }
  }
}

impl Validator for PointValidator {
  type Shape = XYPoint;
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
    point: &Self::Shape,
  ) -> Result<bool> {
    if self.query_relation == QueryRelation::Contains {
      return Ok(
        self.test_within_query(
          query,
          &XYShape::create_indexable_fields("dummy", point.get_x(), point.get_y())?,
        )? == WithinRelation::Candidate,
      );
    }
    self.test_component_query(
      query,
      &XYShape::create_indexable_fields("dummy", point.get_x(), point.get_y())?,
    )
  }
}

fn run_case<F>(f: F) -> Result<()>
where
  F: FnOnce(
    &BaseXYShapeTestCaseOwner<TestXYPointShapeQueries>,
    &mut rand::rngs::StdRng,
  ) -> Result<()>,
{
  let mut random = random();
  let case = BaseXYShapeTestCaseOwner::new(TestXYPointShapeQueries);
  f(&case, &mut random)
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

  #[cfg(feature = "nightly")]
  #[test]
  #[ignore = "nightly"]
  fn test_random_big() -> Result<()> {
    run_case(|case, random| case.test_random_big(random))
  }
}
