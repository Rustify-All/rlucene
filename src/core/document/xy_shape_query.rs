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
use crate::core::document::shape_field::{
  DecodedTriangle, DecodedTriangleType, QueryRelation, ShapeField, decode_triangle,
};
use crate::core::document::spatial_query::{
  SpatialQuery, SpatialQueryBase, SpatialVisitor, SpatialWeight,
};
use crate::core::geo::component2d::{Component2D, WithinRelation};
use crate::core::geo::geometry::Geometry;
use crate::core::geo::xy_encoding_utils::XYEncodingUtils;
use crate::core::geo::xy_geometry::{self, XYGeometryEnum, XYGeometryType};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::point_values::Relation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::QueryBase;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::accountable::Accountable;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::numeric_utils::NumericUtils;
use std::sync::Arc;

/// Finds indexed Cartesian shapes that satisfy the given [`QueryRelation`] with the
/// specified array of [`XYGeometry`](crate::core::geo::xy_geometry::XYGeometry) values.
///
/// Each document must be indexed using the fields created by
/// [`XYShape`](crate::core::document::xy_shape::XYShape).
pub type XYShapeQuery = SpatialQuery<XYGeometryEnum, XYShapeSpatial>;

type QueryComponent2D = XYGeometryType<<XYGeometryEnum as Geometry>::Component2D>;

#[derive(Clone)]
pub struct XYShapeSpatial {
  query_component2d: Arc<QueryComponent2D>,
}

impl XYShapeQuery {
  /// Creates a query that matches indexed shapes against the provided geometries.
  pub(crate) fn new(
    field: String,
    query_relation: QueryRelation,
    geometries: Vec<XYGeometryEnum>,
  ) -> Result<Self> {
    SpatialQuery::from_geometries(field, query_relation, geometries, |geometries| {
      Ok(XYShapeSpatial {
        query_component2d: Arc::new(Self::create_component2d(geometries)?),
      })
    })
  }

  fn create_component2d(geometries: &[XYGeometryEnum]) -> Result<QueryComponent2D> {
    xy_geometry::create(geometries)
  }

  pub(crate) fn get_spatial_visitor<C>(component2d: C) -> SpatialVisitorImpl<C>
  where
    C: Component2D,
  {
    SpatialVisitorImpl { component2d }
  }
}

// Leaf scorers share this visitor. Keep each predicate's scratch triangle on the stack
// so concurrent decoders never update the same triangle.
pub struct SpatialVisitorImpl<C> {
  component2d: C,
}

impl<C> SpatialVisitor for SpatialVisitorImpl<C>
where
  C: Component2D,
{
  fn relate(&self, min_triangle: &[u8], max_triangle: &[u8]) -> Result<Relation> {
    let min_y = f64::from(XYEncodingUtils::decode(
      NumericUtils::sortable_bytes_to_int(min_triangle, 0),
    ));
    let min_x = f64::from(XYEncodingUtils::decode(
      NumericUtils::sortable_bytes_to_int(min_triangle, ShapeField::BYTES),
    ));
    let max_y = f64::from(XYEncodingUtils::decode(
      NumericUtils::sortable_bytes_to_int(max_triangle, 2 * ShapeField::BYTES),
    ));
    let max_x = f64::from(XYEncodingUtils::decode(
      NumericUtils::sortable_bytes_to_int(max_triangle, 3 * ShapeField::BYTES),
    ));

    // check internal node against query
    self.component2d.relate(min_x, max_x, min_y, max_y)
  }

  fn intersects(&self, triangle: &[u8]) -> Result<bool> {
    let mut scratch_triangle = DecodedTriangle::new();
    decode_triangle(triangle, &mut scratch_triangle)?;

    match scratch_triangle.type_ {
      DecodedTriangleType::Point => {
        let y = f64::from(XYEncodingUtils::decode(scratch_triangle.a_y));
        let x = f64::from(XYEncodingUtils::decode(scratch_triangle.a_x));
        Ok(self.component2d.contains(x, y))
      },
      DecodedTriangleType::Line => {
        let a_y = f64::from(XYEncodingUtils::decode(scratch_triangle.a_y));
        let a_x = f64::from(XYEncodingUtils::decode(scratch_triangle.a_x));
        let b_y = f64::from(XYEncodingUtils::decode(scratch_triangle.b_y));
        let b_x = f64::from(XYEncodingUtils::decode(scratch_triangle.b_x));
        Ok(self.component2d.intersects_line_values(a_x, a_y, b_x, b_y))
      },
      DecodedTriangleType::Triangle => {
        let a_y = f64::from(XYEncodingUtils::decode(scratch_triangle.a_y));
        let a_x = f64::from(XYEncodingUtils::decode(scratch_triangle.a_x));
        let b_y = f64::from(XYEncodingUtils::decode(scratch_triangle.b_y));
        let b_x = f64::from(XYEncodingUtils::decode(scratch_triangle.b_x));
        let c_y = f64::from(XYEncodingUtils::decode(scratch_triangle.c_y));
        let c_x = f64::from(XYEncodingUtils::decode(scratch_triangle.c_x));
        Ok(
          self
            .component2d
            .intersects_triangle_values(a_x, a_y, b_x, b_y, c_x, c_y),
        )
      },
    }
  }

  fn within(&self, triangle: &[u8]) -> Result<bool> {
    let mut scratch_triangle = DecodedTriangle::new();
    decode_triangle(triangle, &mut scratch_triangle)?;

    match scratch_triangle.type_ {
      DecodedTriangleType::Point => {
        let y = f64::from(XYEncodingUtils::decode(scratch_triangle.a_y));
        let x = f64::from(XYEncodingUtils::decode(scratch_triangle.a_x));
        Ok(self.component2d.contains(x, y))
      },
      DecodedTriangleType::Line => {
        let a_y = f64::from(XYEncodingUtils::decode(scratch_triangle.a_y));
        let a_x = f64::from(XYEncodingUtils::decode(scratch_triangle.a_x));
        let b_y = f64::from(XYEncodingUtils::decode(scratch_triangle.b_y));
        let b_x = f64::from(XYEncodingUtils::decode(scratch_triangle.b_x));
        Ok(self.component2d.contains_line_values(a_x, a_y, b_x, b_y))
      },
      DecodedTriangleType::Triangle => {
        let a_y = f64::from(XYEncodingUtils::decode(scratch_triangle.a_y));
        let a_x = f64::from(XYEncodingUtils::decode(scratch_triangle.a_x));
        let b_y = f64::from(XYEncodingUtils::decode(scratch_triangle.b_y));
        let b_x = f64::from(XYEncodingUtils::decode(scratch_triangle.b_x));
        let c_y = f64::from(XYEncodingUtils::decode(scratch_triangle.c_y));
        let c_x = f64::from(XYEncodingUtils::decode(scratch_triangle.c_x));
        Ok(
          self
            .component2d
            .contains_triangle_values(a_x, a_y, b_x, b_y, c_x, c_y),
        )
      },
    }
  }

  fn contains(&self, triangle: &[u8]) -> Result<WithinRelation> {
    let mut scratch_triangle = DecodedTriangle::new();
    decode_triangle(triangle, &mut scratch_triangle)?;

    match scratch_triangle.type_ {
      DecodedTriangleType::Point => {
        let y = f64::from(XYEncodingUtils::decode(scratch_triangle.a_y));
        let x = f64::from(XYEncodingUtils::decode(scratch_triangle.a_x));
        self.component2d.within_point(x, y)
      },
      DecodedTriangleType::Line => {
        let a_y = f64::from(XYEncodingUtils::decode(scratch_triangle.a_y));
        let a_x = f64::from(XYEncodingUtils::decode(scratch_triangle.a_x));
        let b_y = f64::from(XYEncodingUtils::decode(scratch_triangle.b_y));
        let b_x = f64::from(XYEncodingUtils::decode(scratch_triangle.b_x));
        self
          .component2d
          .within_line_values(a_x, a_y, scratch_triangle.ab, b_x, b_y)
      },
      DecodedTriangleType::Triangle => {
        let a_y = f64::from(XYEncodingUtils::decode(scratch_triangle.a_y));
        let a_x = f64::from(XYEncodingUtils::decode(scratch_triangle.a_x));
        let b_y = f64::from(XYEncodingUtils::decode(scratch_triangle.b_y));
        let b_x = f64::from(XYEncodingUtils::decode(scratch_triangle.b_x));
        let c_y = f64::from(XYEncodingUtils::decode(scratch_triangle.c_y));
        let c_x = f64::from(XYEncodingUtils::decode(scratch_triangle.c_x));
        self.component2d.within_triangle_values(
          a_x,
          a_y,
          scratch_triangle.ab,
          b_x,
          b_y,
          scratch_triangle.bc,
          c_x,
          c_y,
          scratch_triangle.ca,
        )
      },
    }
  }
}

impl SpatialQueryBase for XYShapeSpatial {
  const QUERY_NAME: &'static str = "XYShapeQuery";
  type SpatialVisitor = SpatialVisitorImpl<Arc<QueryComponent2D>>;

  fn get_spatial_visitor(&self) -> Result<Self::SpatialVisitor> {
    Ok(XYShapeQuery::get_spatial_visitor(
      self.query_component2d.clone(),
    ))
  }
}

impl QueryBase for XYShapeQuery {
  type Weight<IRC, SIM>
    = SpatialWeight<XYGeometryEnum, XYShapeSpatial>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    self.default_to_string(field)
  }

  fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    Self: Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.inner_create_weight(searcher, score_mode, boost)
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    SpatialQuery::visit(self, visitor, self.into())
  }
}

impl Accountable for XYShapeQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
