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
use crate::core::geo::geometry::Geometry;
use crate::core::geo::tessellator::Tessellator;
use crate::core::geo::xy_circle::XYCircle;
use crate::core::geo::xy_encoding_utils::XYEncodingUtils;
use crate::core::geo::xy_geometry::{XYGeometryEnum, XYGeometryType, create};
use crate::core::geo::xy_line::XYLine;
use crate::core::geo::xy_point::XYPoint;
use crate::core::geo::xy_polygon::XYPolygon;
use crate::core::geo::xy_rectangle::XYRectangle;
use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test::core::document::base_spatial_test_case::{
  BaseSpatialTestCase, Encoder, Validator,
};
use crate::test_framework::core::geo::ShapeTestUtil;
use crate::test_framework::core::util::test_util::TestUtil;
use rand::{Rng, RngExt};
use std::fmt::Debug;

pub type XYComponent2D = XYGeometryType<<XYGeometryEnum as Geometry>::Component2D>;

/// Base test case for testing indexing and search functionality of Cartesian geometry.
pub trait BaseXYShapeTestCaseHook {
  type Shape: Clone + Debug;
  type Validator: Validator<Shape = Self::Shape, Encoder = XYEncoder> + Copy;

  fn get_shape_type(&self) -> ShapeType;

  fn next_shape<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Self::Shape>;

  fn create_indexable_fields(&self, field: &str, shape: &Self::Shape) -> Result<Vec<Fields>>;

  fn get_encoder(&self) -> XYEncoder {
    XYEncoder
  }

  fn get_validator(&self, encoder: XYEncoder) -> Self::Validator;

  fn random_query_line<R: Rng + ?Sized>(
    &self,
    random: &mut R,
    _shapes: &[Option<Self::Shape>],
  ) -> Result<XYLine> {
    self.next_line(random)
  }

  /// Forms a line from a random polygon by dropping its repeated closing vertex.
  fn next_line<R: Rng + ?Sized>(&self, random: &mut R) -> Result<XYLine> {
    ShapeTestUtil::next_line(random)
  }
}

pub struct BaseXYShapeTestCaseOwner<H: BaseXYShapeTestCaseHook> {
  pub(super) hook: H,
  validator: H::Validator,
}

impl<H: BaseXYShapeTestCaseHook> BaseXYShapeTestCaseOwner<H> {
  pub fn new(hook: H) -> Self {
    let encoder = hook.get_encoder();
    let validator = hook.get_validator(encoder);
    Self { hook, validator }
  }
}

impl<H: BaseXYShapeTestCaseHook> BaseSpatialTestCase for BaseXYShapeTestCaseOwner<H> {
  type Shape = H::Shape;
  type Line = XYLine;
  type Polygon = XYPolygon;
  type Rectangle = XYRectangle;
  type Point = [f32; 2];
  type Circle = XYCircle;
  type Component2D = XYComponent2D;
  type Encoder = XYEncoder;
  type Validator = H::Validator;

  fn get_shape_type(&self) -> &'static str {
    match self.hook.get_shape_type() {
      ShapeType::Point => "POINT",
      ShapeType::Line => "LINE",
      ShapeType::Polygon => "POLYGON",
      ShapeType::Mixed => "MIXED",
    }
  }

  fn next_shape<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Self::Shape> {
    self.hook.next_shape(random)
  }

  /// Converts the bounds to `f32` before building the Cartesian box query.
  fn new_rect_query(
    &self,
    field: &str,
    query_relation: QueryRelation,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
  ) -> Result<Query> {
    XYShape::new_box_query(
      field,
      query_relation,
      min_x as f32,
      max_x as f32,
      min_y as f32,
      max_y as f32,
    )
  }

  /// Builds an `XYShape` query for the supplied lines and relation.
  fn new_line_query(
    &self,
    field: &str,
    query_relation: QueryRelation,
    lines: Vec<Self::Line>,
  ) -> Result<Query> {
    XYShape::new_line_query(field, query_relation, lines)
  }

  /// Builds an `XYShape` query for the supplied polygons and relation.
  fn new_polygon_query(
    &self,
    field: &str,
    query_relation: QueryRelation,
    polygons: Vec<Self::Polygon>,
  ) -> Result<Query> {
    XYShape::new_polygon_query(field, query_relation, polygons)
  }

  fn new_points_query(
    &self,
    field: &str,
    query_relation: QueryRelation,
    points: Vec<Self::Point>,
  ) -> Result<Query> {
    XYShape::new_point_query(field, query_relation, &points)
  }

  fn new_distance_query(
    &self,
    field: &str,
    query_relation: QueryRelation,
    circle: Self::Circle,
  ) -> Result<Query> {
    XYShape::new_distance_query(field, query_relation, [circle])
  }

  fn to_point_2d(&self, points: Vec<Self::Point>) -> Result<Self::Component2D> {
    let mut point_array = Vec::with_capacity(points.len());
    for [x, y] in points {
      point_array.push(XYGeometryEnum::from(XYPoint::new(x, y)?));
    }
    create(&point_array)
  }

  fn to_line_2d(&self, lines: Vec<Self::Line>) -> Result<Self::Component2D> {
    let geometries = lines
      .into_iter()
      .map(XYGeometryEnum::from)
      .collect::<Vec<_>>();
    create(&geometries)
  }

  fn to_polygon_2d(&self, polygons: Vec<Self::Polygon>) -> Result<Self::Component2D> {
    let geometries = polygons
      .into_iter()
      .map(XYGeometryEnum::from)
      .collect::<Vec<_>>();
    create(&geometries)
  }

  fn to_rectangle_2d(
    &self,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
  ) -> Result<Self::Component2D> {
    create(&[XYGeometryEnum::from(XYRectangle::new(
      min_x as f32,
      max_x as f32,
      min_y as f32,
      max_y as f32,
    )?)])
  }

  fn to_circle_2d(&self, circle: Self::Circle) -> Result<Self::Component2D> {
    create(&[XYGeometryEnum::from(circle)])
  }

  fn random_query_box<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Self::Rectangle> {
    ShapeTestUtil::next_box(random)
  }

  fn rect_min_x(&self, rect: &Self::Rectangle) -> f64 {
    rect.min_x as f64
  }

  fn rect_max_x(&self, rect: &Self::Rectangle) -> f64 {
    rect.max_x as f64
  }

  fn rect_min_y(&self, rect: &Self::Rectangle) -> f64 {
    rect.min_y as f64
  }

  fn rect_max_y(&self, rect: &Self::Rectangle) -> f64 {
    rect.max_y as f64
  }

  fn rect_crosses_dateline(&self, _rect: &Self::Rectangle) -> bool {
    false
  }

  fn next_line<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Self::Line> {
    self.hook.next_line(random)
  }

  fn next_polygon<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Self::Polygon> {
    ShapeTestUtil::next_polygon(random)
  }

  fn next_points<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Vec<Self::Point>> {
    let num_points = TestUtil::next_usize(random, 1, 20);
    let mut points = Vec::with_capacity(num_points);
    for _ in 0..num_points {
      points.push([
        ShapeTestUtil::next_float(random),
        ShapeTestUtil::next_float(random),
      ]);
    }
    Ok(points)
  }

  fn next_circle<R: Rng + ?Sized>(&self, random: &mut R) -> Result<Self::Circle> {
    ShapeTestUtil::next_circle(random)
  }

  fn get_encoder(&self) -> Self::Encoder {
    *self.validator.encoder()
  }

  fn random_query_line<R: Rng + ?Sized>(
    &self,
    random: &mut R,
    shapes: &[Option<Self::Shape>],
  ) -> Result<Self::Line> {
    self.hook.random_query_line(random, shapes)
  }

  fn create_indexable_fields(&self, field: &str, shape: &Self::Shape) -> Result<Vec<Fields>> {
    self.hook.create_indexable_fields(field, shape)
  }

  fn get_validator(&self) -> Result<Self::Validator> {
    Ok(self.validator)
  }
}

#[derive(Clone, Copy)]
pub struct XYEncoder;

impl Encoder for XYEncoder {
  fn decode_x(&self, encoded: i32) -> f64 {
    XYEncodingUtils::decode(encoded) as f64
  }

  fn decode_y(&self, encoded: i32) -> f64 {
    XYEncodingUtils::decode(encoded) as f64
  }

  fn quantize_x(&self, raw: f64) -> f64 {
    XYEncodingUtils::decode(XYEncodingUtils::encode(raw as f32).expect("x must be finite")) as f64
  }

  fn quantize_x_ceil(&self, raw: f64) -> f64 {
    XYEncodingUtils::decode(XYEncodingUtils::encode(raw as f32).expect("x must be finite")) as f64
  }

  fn quantize_y(&self, raw: f64) -> f64 {
    XYEncodingUtils::decode(XYEncodingUtils::encode(raw as f32).expect("y must be finite")) as f64
  }

  fn quantize_y_ceil(&self, raw: f64) -> f64 {
    XYEncodingUtils::decode(XYEncodingUtils::encode(raw as f32).expect("y must be finite")) as f64
  }
}

/// Selects the kind of geometry to generate. `Mixed` draws one of the three
/// concrete kinds independently for each call.
#[derive(Clone, Copy)]
pub enum ShapeType {
  Point,
  Line,
  Polygon,
  #[allow(dead_code)]
  Mixed,
}

impl ShapeType {
  const SUB_LIST: [Self; 3] = [Self::Point, Self::Line, Self::Polygon];

  pub fn next_shape<R: Rng + ?Sized>(self, random: &mut R) -> Result<XYGeometryEnum> {
    match self {
      Self::Point => Ok(ShapeTestUtil::next_xy_point(random)?.into()),
      Self::Line => Ok(ShapeTestUtil::next_line(random)?.into()),
      Self::Polygon => loop {
        let p = ShapeTestUtil::next_polygon(random)?;
        match Tessellator::tessellate_xy(&p, true) {
          Ok(_) => return Ok(p.into()),
          Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => {
            // Retry with a fresh polygon only when tessellation rejects this input.
            // Propagate other errors to the test.
          },
          Err(error) => return Err(error),
        }
      },
      Self::Mixed => {
        Self::SUB_LIST[random.random_range(0..Self::SUB_LIST.len())].next_shape(random)
      },
    }
  }
}
