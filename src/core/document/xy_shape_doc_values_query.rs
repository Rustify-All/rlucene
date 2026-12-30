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
use crate::core::document::base_shape_doc_values_query::{
  BaseShapeDocValuesQuery, ShapeDocValuesWeight, validate_relation,
};
use crate::core::document::shape_field::QueryRelation;
use crate::core::document::spatial_query::{QueryComponent2D, SpatialQuery, SpatialQueryBase};
use crate::core::document::xy_shape_doc_values::XYShapeDocValues;
use crate::core::document::xy_shape_query;
use crate::core::geo::xy_geometry::{self, XYGeometryEnum};
use crate::core::index::BytesRef;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::QueryBase;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;

/// Tests binary Cartesian shape doc values against a query component.
/// The box query supplies one rectangle. The supported relations are
/// `Intersects`, `Within` and `Disjoint`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct XYShapeDocValuesQuery {
  base: SpatialQuery<XYGeometryEnum>,
}

impl XYShapeDocValuesQuery {
  pub(crate) fn new(
    field: String,
    query_relation: QueryRelation,
    geometries: Vec<XYGeometryEnum>,
  ) -> Result<Self> {
    let base = SpatialQuery::new(
      field,
      validate_relation(query_relation)?,
      geometries,
      Self::create_component2d,
    )?;
    Ok(Self { base })
  }

  fn create_component2d(geometries: &[XYGeometryEnum]) -> Result<QueryComponent2D<XYGeometryEnum>> {
    xy_geometry::create(geometries)
  }
}

impl BaseShapeDocValuesQuery for XYShapeDocValuesQuery {
  type DocValues<'a> = XYShapeDocValues<&'a [u8]>;

  fn get_shape_doc_values<'a>(
    &self,
    binary_value: BytesRef<&'a [u8]>,
  ) -> Result<XYShapeDocValues<&'a [u8]>> {
    XYShapeDocValues::from_binary_value(binary_value)
  }
}

impl SpatialQueryBase for XYShapeDocValuesQuery {
  type Geometry = XYGeometryEnum;
  type SpatialVisitor = xy_shape_query::SpatialVisitorImpl<Arc<QueryComponent2D<XYGeometryEnum>>>;

  fn spatial_query(&self) -> &SpatialQuery<Self::Geometry> {
    &self.base
  }

  fn get_spatial_visitor(&self) -> Result<Self::SpatialVisitor> {
    Ok(xy_shape_query::XYShapeQuery::get_spatial_visitor(
      self.base.query_component2d.clone(),
    ))
  }
}

impl XYShapeDocValuesQuery {
  pub fn get_field(&self) -> &str {
    self.base.get_field()
  }

  pub fn get_query_relation(&self) -> QueryRelation {
    self.base.get_query_relation()
  }
}

impl HasIdentity for XYShapeDocValuesQuery {
  fn identity(&self) -> &Identity {
    self.base.identity()
  }
}

impl QueryBase for XYShapeDocValuesQuery {
  type Weight<IRC, SIM>
    = ShapeDocValuesWeight<Self>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    self.base.to_string("XYShapeDocValuesQuery", field)
  }

  fn create_weight<IRC, SIM>(
    self,
    _searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    Self: Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    SpatialQuery::create_weight(self, score_mode, boost).map(ShapeDocValuesWeight)
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    self.base.visit(visitor, self.into())
  }
}

impl Accountable for XYShapeDocValuesQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
