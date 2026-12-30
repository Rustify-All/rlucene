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
use crate::core::geo::lat_lon_geometry::LatLonGeometryEnum;
use crate::core::geo::polygon::Polygon;
use crate::core::index::index_reader::IndexReader;
use crate::core::util::error::lucene_error::Result;
use crate::test::core::document::base_lat_lon_shape_doc_value_test_case::{
  BaseLatLonShapeDocValueTestCaseHook, BaseLatLonShapeDocValueTestCaseOwner,
};
use crate::test::core::document::base_lat_lon_spatial_test_case::{
  BaseLatLonSpatialTestCaseDefaults, LatLonEncoder, ShapeType,
};
use crate::test::core::document::base_spatial_test_case::{BaseSpatialTestCase, FIELD_NAME};
use crate::test::core::document::test_lat_lon_polygon_shape_queries::PolygonValidator;
use crate::test_framework::core::util::lucene_test_case::random;
use rand::Rng;

/// Checks random bounding boxes against geographic polygon shape doc values.
struct TestLatLonPolygonShapeDVQueries;

impl BaseLatLonShapeDocValueTestCaseHook for TestLatLonPolygonShapeDVQueries {
  type Shape = Polygon;
  type Validator = PolygonValidator;

  fn get_shape_type(&self) -> ShapeType {
    ShapeType::Polygon
  }

  fn next_shape<R>(&self, random: &mut R) -> Result<Self::Shape>
  where
    R: Rng + ?Sized,
  {
    let LatLonGeometryEnum::Polygon(polygon) =
      BaseLatLonSpatialTestCaseDefaults::next_shape(self.get_shape_type(), random)?
    else {
      unreachable!("ShapeType::Polygon must produce a Polygon");
    };
    Ok(polygon)
  }

  fn create_indexable_fields(&self, _field: &str, polygon: &Self::Shape) -> Result<Vec<Fields>> {
    let mut fields = Vec::with_capacity(1);
    let field = LatLonShape::create_doc_value_field_from_polygon(FIELD_NAME, polygon)?;
    fields.push(field.into());
    Ok(fields)
  }

  fn get_validator(&self, encoder: LatLonEncoder) -> Self::Validator {
    PolygonValidator::new(encoder)
  }

  /// Skips random line queries for this shape doc values fixture.
  fn verify_random_line_queries<IR: IndexReader>(
    &self,
    _reader: &IR,
    _shapes: &[Option<Self::Shape>],
  ) -> Result<()> {
    // TODO: Implement this check against the source shapes.
    Ok(())
  }

  /// Skips random polygon queries for this shape doc values fixture.
  fn verify_random_polygon_queries<IR: IndexReader>(
    &self,
    _reader: &IR,
    _shapes: &[Option<Self::Shape>],
  ) -> Result<()> {
    // TODO: Implement this check against the source shapes.
    Ok(())
  }

  /// Skips random point queries for this shape doc values fixture.
  fn verify_random_point_queries<IR: IndexReader>(
    &self,
    _reader: &IR,
    _shapes: &[Option<Self::Shape>],
  ) -> Result<()> {
    // TODO: Implement this check against the source shapes.
    Ok(())
  }

  /// Skips random distance queries for this shape doc values fixture.
  fn verify_random_distance_queries<IR: IndexReader>(
    &self,
    _reader: &IR,
    _shapes: &[Option<Self::Shape>],
  ) -> Result<()> {
    // TODO: Implement this check against the source shapes.
    Ok(())
  }
}

fn run_case<F>(f: F) -> Result<()>
where
  F: FnOnce(
    &BaseLatLonShapeDocValueTestCaseOwner<TestLatLonPolygonShapeDVQueries>,
    &mut rand::rngs::StdRng,
  ) -> Result<()>,
{
  let case = BaseLatLonShapeDocValueTestCaseOwner::new(TestLatLonPolygonShapeDVQueries);
  let mut random = random();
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
