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
use crate::core::document::lat_lon_shape::LatLonShape;
use crate::core::document::shape_field::QueryRelation;
use crate::core::geo::component2d::Component2D;
use crate::core::geo::line::Line;
use crate::core::util::error::lucene_error::Result;
use crate::test::core::document::base_lat_lon_shape_test_case::{
  BaseLatLonShapeTestCase, BaseLatLonShapeTestCaseHook, BaseLatLonShapeTestCaseOwner,
};
use crate::test::core::document::base_lat_lon_spatial_test_case::{
  BaseLatLonSpatialTestCaseDefaults, LatLonEncoder, ShapeType,
};
use crate::test::core::document::base_spatial_test_case::{BaseSpatialTestCase, Validator};
use crate::test::core::document::test_lat_lon_line_shape_queries::LineValidator;
use crate::test_framework::core::util::lucene_test_case::random;
use rand::{Rng, RngExt};

/// Exercises box, line, polygon, point and distance queries over `LatLonShape`.
/// Each nonmissing value represents one to four geographic lines.
#[allow(dead_code)] // for quick search
struct TestLatLonMultiLineShapeQueries;

impl BaseLatLonShapeTestCaseHook for TestLatLonMultiLineShapeQueries {
  type Shape = Vec<Line>;
  type Validator = MultiLineValidator;

  fn get_shape_type(&self) -> ShapeType {
    ShapeType::Line
  }

  fn next_shape<R>(&self, random: &mut R) -> Result<Self::Shape>
  where
    R: Rng + ?Sized,
  {
    let n = random.random_range(0..4) + 1;
    let mut lines = Vec::with_capacity(n);
    for _ in 0..n {
      lines.push(BaseLatLonSpatialTestCaseDefaults::next_line(random)?);
    }
    Ok(lines)
  }

  fn create_indexable_fields(&self, name: &str, lines: &Self::Shape) -> Result<Vec<Fields>> {
    let mut all_fields = Vec::new();
    for line in lines {
      let fields = LatLonShape::create_indexable_fields_from_line(name, line)?;
      all_fields.extend(fields);
    }
    Ok(all_fields)
  }

  fn get_validator(&self, encoder: LatLonEncoder) -> Self::Validator {
    MultiLineValidator::new(encoder)
  }
}

#[derive(Clone, Copy)]
struct MultiLineValidator {
  encoder: LatLonEncoder,
  query_relation: QueryRelation,
  line_validator: LineValidator,
}

impl MultiLineValidator {
  fn new(encoder: LatLonEncoder) -> Self {
    Self {
      encoder,
      query_relation: QueryRelation::Intersects,
      line_validator: LineValidator::new(encoder),
    }
  }
}

impl Validator for MultiLineValidator {
  type Shape = Vec<Line>;
  type Encoder = LatLonEncoder;

  fn encoder(&self) -> &Self::Encoder {
    &self.encoder
  }

  fn query_relation(&self) -> QueryRelation {
    self.query_relation
  }

  fn set_relation(&mut self, relation: QueryRelation) {
    self.query_relation = relation;
    self.line_validator.set_relation(relation);
  }

  #[allow(clippy::if_same_then_else)]
  fn test_component_query_with_shape<T>(&self, query: &T, lines: &Self::Shape) -> Result<bool>
  where
    T: Component2D,
  {
    for line in lines {
      let matches = self
        .line_validator
        .test_component_query_with_shape(query, line)?;
      if matches && self.query_relation == QueryRelation::Intersects {
        return Ok(true);
      } else if matches && self.query_relation == QueryRelation::Contains {
        return Ok(true);
      } else if !matches && self.query_relation == QueryRelation::Disjoint {
        return Ok(false);
      } else if !matches && self.query_relation == QueryRelation::Within {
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
    &BaseLatLonShapeTestCaseOwner<TestLatLonMultiLineShapeQueries>,
    &mut rand::rngs::StdRng,
  ) -> Result<()>,
{
  let mut random = random();
  let case = BaseLatLonShapeTestCaseOwner::new(TestLatLonMultiLineShapeQueries);
  f(&case, &mut random)
}

mod lat_lon_multi_line_shape_queries_tests {
  #[cfg(feature = "nightly")]
  use super::*;

  #[cfg(feature = "nightly")]
  #[test]
  #[ignore = "nightly"]
  fn test_random_big() -> Result<()> {
    run_case(|case, random| case.do_test_random(random, 10_000))
  }
}

mod base_lat_lon_shape_test_case_tests {
  use super::*;

  #[test]
  fn test_bounding_box_queries_equivalence() -> Result<()> {
    run_case(|case, random| case.test_bounding_box_queries_equivalence(random))
  }

  #[test]
  fn test_box_query_equals_and_hashcode() -> Result<()> {
    run_case(|case, random| case.test_box_query_equals_and_hashcode(random))
  }

  #[test]
  fn test_line_query_equals_and_hashcode() -> Result<()> {
    run_case(|case, random| case.test_line_query_equals_and_hashcode(random))
  }

  #[test]
  fn test_polygon_query_equals_and_hashcode() -> Result<()> {
    run_case(|case, random| case.test_polygon_query_equals_and_hashcode(random))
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
