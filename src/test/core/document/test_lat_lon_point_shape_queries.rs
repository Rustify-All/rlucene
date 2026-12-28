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
use crate::core::geo::component2d::{Component2D, WithinRelation};
use crate::core::geo::lat_lon_geometry::LatLonGeometryEnum;
use crate::core::geo::line::Line;
use crate::core::geo::point::Point;
use crate::core::util::error::lucene_error::Result;
use crate::test::core::document::base_lat_lon_shape_test_case::{
  BaseLatLonShapeTestCase, BaseLatLonShapeTestCaseHook, BaseLatLonShapeTestCaseOwner,
};
use crate::test::core::document::base_lat_lon_spatial_test_case::{
  BaseLatLonSpatialTestCaseDefaults, LatLonEncoder, ShapeType,
};
use crate::test::core::document::base_spatial_test_case::{BaseSpatialTestCase, Validator};
use crate::test_framework::core::geo::geo_test_util::GeoTestUtil;
use crate::test_framework::core::util::lucene_test_case::random;
use rand::{Rng, RngExt};

/// Random bounding box, line, and polygon query tests for randomly generated
/// latitude, longitude points.
#[allow(dead_code)] // for quick search
struct TestLatLonPointShapeQueries;

impl BaseLatLonShapeTestCaseHook for TestLatLonPointShapeQueries {
  type Shape = Point;
  type Validator = PointValidator;

  fn get_shape_type(&self) -> ShapeType {
    ShapeType::Point
  }

  fn next_shape<R>(&self, random: &mut R) -> Result<Self::Shape>
  where
    R: Rng + ?Sized,
  {
    let LatLonGeometryEnum::Point(point) =
      BaseLatLonSpatialTestCaseDefaults::next_shape(self.get_shape_type(), random)?
    else {
      unreachable!("ShapeType::Point must produce a Point");
    };
    Ok(point)
  }

  fn random_query_line<R>(&self, random: &mut R, shapes: &[Option<Self::Shape>]) -> Result<Line>
  where
    R: Rng + ?Sized,
  {
    if random.random_range(0..100) == 42 {
      // We want to ensure some cross, so randomly generate lines that share vertices with the
      // indexed point set.
      let mut max_bound = (shapes.len() as f64 * 0.1).floor() as usize;
      if max_bound < 2 {
        max_bound = shapes.len();
      }
      let mut lats = vec![0.0; random.random_range(2..=max_bound)];
      let mut lons = vec![0.0; lats.len()];
      let mut i = 0;
      let mut j = 0;
      while j < lats.len() && i < shapes.len() {
        let point = &shapes[i];
        if random.random_bool(0.5)
          && let Some(point) = point
        {
          lats[j] = point.get_lat();
          lons[j] = point.get_lon();
        } else {
          lats[j] = GeoTestUtil::next_latitude(random);
          lons[j] = GeoTestUtil::next_longitude(random);
        }
        i += 1;
        j += 1;
      }
      return Line::new(lats, lons);
    }
    BaseLatLonSpatialTestCaseDefaults::next_line(random)
  }

  fn create_indexable_fields(&self, field: &str, point: &Point) -> Result<Vec<Fields>> {
    LatLonShape::create_indexable_fields(field, point.get_lat(), point.get_lon())
  }

  fn get_validator(&self, encoder: LatLonEncoder) -> Self::Validator {
    PointValidator::new(encoder)
  }
}

#[derive(Clone, Copy)]
pub(crate) struct PointValidator {
  encoder: LatLonEncoder,
  query_relation: QueryRelation,
}

impl PointValidator {
  pub(crate) fn new(encoder: LatLonEncoder) -> Self {
    Self {
      encoder,
      query_relation: QueryRelation::Intersects,
    }
  }
}

impl Validator for PointValidator {
  type Shape = Point;
  type Encoder = LatLonEncoder;

  fn encoder(&self) -> &Self::Encoder {
    &self.encoder
  }

  fn query_relation(&self) -> QueryRelation {
    self.query_relation
  }

  fn set_relation(&mut self, relation: QueryRelation) {
    self.query_relation = relation;
  }

  fn test_component_query_with_shape<T>(&self, query: &T, point: &Point) -> Result<bool>
  where
    T: Component2D,
  {
    if self.query_relation == QueryRelation::Contains {
      return Ok(
        self.test_within_query(
          query,
          &LatLonShape::create_indexable_fields("dummy", point.get_lat(), point.get_lon())?,
        )? == WithinRelation::Candidate,
      );
    }
    self.test_component_query(
      query,
      &LatLonShape::create_indexable_fields("dummy", point.get_lat(), point.get_lon())?,
    )
  }
}

fn run_case<F>(f: F) -> Result<()>
where
  F: FnOnce(
    &BaseLatLonShapeTestCaseOwner<TestLatLonPointShapeQueries>,
    &mut rand::rngs::StdRng,
  ) -> Result<()>,
{
  let mut random = random();
  let case = BaseLatLonShapeTestCaseOwner::new(TestLatLonPointShapeQueries);
  f(&case, &mut random)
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

  #[cfg(feature = "nightly")]
  #[test]
  #[ignore = "nightly"]
  fn test_random_big() -> Result<()> {
    run_case(|case, random| case.test_random_big(random))
  }
}
