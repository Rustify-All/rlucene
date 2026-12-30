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
use crate::core::document::shape_doc_values_field::ShapeDocValuesField;
use crate::core::document::shape_field::QueryRelation;
use crate::core::document::xy_shape::XYShape;
use crate::core::geo::xy_circle::XYCircle;
use crate::core::geo::xy_line::XYLine;
use crate::core::geo::xy_polygon::XYPolygon;
use crate::core::geo::xy_rectangle::XYRectangle;
use crate::core::index::index_reader::IndexReader;
use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::test::core::document::base_spatial_test_case::BaseSpatialTestCase;
use crate::test::core::document::base_xy_shape_test_case::{
  BaseXYShapeTestCaseHook, BaseXYShapeTestCaseOwner, XYComponent2D, XYEncoder,
};
use rand::Rng;
use std::sync::Arc;

/// Supplies shapes and validators for `XYShape` doc values. The shared
/// box tests cover `Intersects`, `Within` and `Disjoint`. Each fixture decides
/// whether to run the other four query checks.
pub trait BaseXYShapeDocValueTestCaseHook: BaseXYShapeTestCaseHook {
  fn verify_random_line_queries<IR: IndexReader>(
    &self,
    reader: &IR,
    shapes: &[Option<Self::Shape>],
  ) -> Result<()>;

  fn verify_random_polygon_queries<IR: IndexReader>(
    &self,
    reader: &IR,
    shapes: &[Option<Self::Shape>],
  ) -> Result<()>;

  fn verify_random_point_queries<IR: IndexReader>(
    &self,
    reader: &IR,
    shapes: &[Option<Self::Shape>],
  ) -> Result<()>;

  fn verify_random_distance_queries<IR: IndexReader>(
    &self,
    reader: &IR,
    shapes: &[Option<Self::Shape>],
  ) -> Result<()>;
}

pub struct BaseXYShapeDocValueTestCaseOwner<H: BaseXYShapeDocValueTestCaseHook> {
  base: BaseXYShapeTestCaseOwner<H>,
}

impl<H: BaseXYShapeDocValueTestCaseHook> BaseXYShapeDocValueTestCaseOwner<H> {
  pub fn new(hook: H) -> Self {
    Self {
      base: BaseXYShapeTestCaseOwner::new(hook),
    }
  }
}

impl<H: BaseXYShapeDocValueTestCaseHook> BaseSpatialTestCase
  for BaseXYShapeDocValueTestCaseOwner<H>
{
  type Shape = H::Shape;
  type Line = XYLine;
  type Polygon = XYPolygon;
  type Rectangle = XYRectangle;
  type Point = [f32; 2];
  type Circle = XYCircle;
  type Component2D = XYComponent2D;
  type Encoder = XYEncoder;
  type Validator = H::Validator;

  fn get_supported_query_relations(&self) -> &[QueryRelation] {
    &[
      QueryRelation::Intersects,
      QueryRelation::Within,
      QueryRelation::Disjoint,
    ]
  }

  fn new_rect_query(
    &self,
    field: &str,
    query_relation: QueryRelation,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
  ) -> Result<Query> {
    XYShape::new_slow_doc_values_box_query(
      field,
      query_relation,
      min_x as f32,
      max_x as f32,
      min_y as f32,
      max_y as f32,
    )
  }

  /// Passes the lines to the shape doc values geometry builder, which
  /// currently returns an `IllegalState` error for this unsupported operation.
  fn new_line_query(
    &self,
    field: &str,
    query_relation: QueryRelation,
    lines: Vec<Self::Line>,
  ) -> Result<Query> {
    ShapeDocValuesField::new_geometry_query(field, query_relation, [lines])
  }

  /// Passes the polygons to the shape doc values geometry builder, which
  /// currently returns an `IllegalState` error for this unsupported operation.
  fn new_polygon_query(
    &self,
    field: &str,
    query_relation: QueryRelation,
    polygons: Vec<Self::Polygon>,
  ) -> Result<Query> {
    ShapeDocValuesField::new_geometry_query(field, query_relation, [polygons])
  }

  fn new_points_query(
    &self,
    field: &str,
    query_relation: QueryRelation,
    points: Vec<Self::Point>,
  ) -> Result<Query> {
    ShapeDocValuesField::new_geometry_query(field, query_relation, [points])
  }

  fn new_distance_query(
    &self,
    _field: &str,
    _query_relation: QueryRelation,
    _circle: Self::Circle,
  ) -> Result<Query> {
    // This fixture has no distance query for circles over Cartesian shape doc values.
    Err(LuceneError::unsupported_operation(
      "distance queries are unsupported for XY shape doc values",
    ))
  }

  fn get_shape_type(&self) -> &'static str {
    self.base.get_shape_type()
  }

  fn next_shape<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Self::Shape> {
    self.base.next_shape(random)
  }

  fn to_point_2d(&self, points: Vec<Self::Point>) -> Result<Self::Component2D> {
    self.base.to_point_2d(points)
  }

  fn to_line_2d(&self, lines: Vec<Self::Line>) -> Result<Self::Component2D> {
    self.base.to_line_2d(lines)
  }

  fn to_polygon_2d(&self, polygons: Vec<Self::Polygon>) -> Result<Self::Component2D> {
    self.base.to_polygon_2d(polygons)
  }

  fn to_rectangle_2d(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
  ) -> Result<Self::Component2D> {
    self.base.to_rectangle_2d(min_x, max_x, min_y, max_y)
  }

  fn to_circle_2d(&self, circle: Self::Circle) -> Result<Self::Component2D> {
    self.base.to_circle_2d(circle)
  }

  fn random_query_box<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Self::Rectangle> {
    self.base.random_query_box(random)
  }

  fn rect_min_x(&self, rect: &Self::Rectangle) -> f64 {
    self.base.rect_min_x(rect)
  }

  fn rect_max_x(&self, rect: &Self::Rectangle) -> f64 {
    self.base.rect_max_x(rect)
  }

  fn rect_min_y(&self, rect: &Self::Rectangle) -> f64 {
    self.base.rect_min_y(rect)
  }

  fn rect_max_y(&self, rect: &Self::Rectangle) -> f64 {
    self.base.rect_max_y(rect)
  }

  fn rect_crosses_dateline(&self, rect: &Self::Rectangle) -> bool {
    self.base.rect_crosses_dateline(rect)
  }

  fn next_line<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Self::Line> {
    self.base.next_line(random)
  }

  fn next_polygon<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Self::Polygon> {
    self.base.next_polygon(random)
  }

  fn next_points<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Vec<Self::Point>> {
    self.base.next_points(random)
  }

  fn next_circle<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Self::Circle> {
    self.base.next_circle(random)
  }

  fn get_encoder(&self) -> Self::Encoder {
    self.base.get_encoder()
  }

  fn create_indexable_fields(&self, field: &str, shape: &Self::Shape) -> Result<Vec<Fields>> {
    self.base.create_indexable_fields(field, shape)
  }

  fn get_validator(&self) -> Result<Self::Validator> {
    self.base.get_validator()
  }

  fn verify_random_line_queries<R: Rng + ?Sized, IR: IndexReader>(
    &self,
    _random: &mut R,
    reader: Arc<IR>,
    shapes: &[Option<Self::Shape>],
    _validator: &mut Self::Validator,
  ) -> Result<()> {
    self
      .base
      .hook
      .verify_random_line_queries(reader.as_ref(), shapes)
  }

  fn verify_random_polygon_queries<R: Rng + ?Sized, IR: IndexReader>(
    &self,
    _random: &mut R,
    reader: Arc<IR>,
    shapes: &[Option<Self::Shape>],
    _validator: &mut Self::Validator,
  ) -> Result<()> {
    self
      .base
      .hook
      .verify_random_polygon_queries(reader.as_ref(), shapes)
  }

  fn verify_random_point_queries<R: Rng + ?Sized, IR: IndexReader>(
    &self,
    _random: &mut R,
    reader: Arc<IR>,
    shapes: &[Option<Self::Shape>],
    _validator: &mut Self::Validator,
  ) -> Result<()> {
    self
      .base
      .hook
      .verify_random_point_queries(reader.as_ref(), shapes)
  }

  fn verify_random_distance_queries<R: Rng + ?Sized, IR: IndexReader>(
    &self,
    _random: &mut R,
    reader: Arc<IR>,
    shapes: &[Option<Self::Shape>],
    _validator: &mut Self::Validator,
  ) -> Result<()> {
    self
      .base
      .hook
      .verify_random_distance_queries(reader.as_ref(), shapes)
  }
}
