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
  QueryComponent2D, SpatialQuery, SpatialQueryBase, SpatialVisitor, SpatialWeight,
};
use crate::core::geo::component2d::{Component2D, WithinRelation};
use crate::core::geo::geo_encoding_utils::GeoEncodingUtils;
use crate::core::geo::lat_lon_geometry::{self, LatLonGeometryEnum};
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::point_values::Relation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::QueryBase;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::numeric_utils::NumericUtils;
use std::sync::Arc;

/// Finds indexed geo shapes that satisfy the given [`QueryRelation`] with the
/// specified array of [`LatLonGeometry`](crate::core::geo::lat_lon_geometry::LatLonGeometry) values.
///
/// Each document must be indexed using the fields created by
/// [`LatLonShape`](crate::core::document::lat_lon_shape::LatLonShape).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LatLonShapeQuery {
  base: SpatialQuery<LatLonGeometryEnum>,
}

impl LatLonShapeQuery {
  /// Creates a query that matches indexed shapes against the provided geometries.
  pub(crate) fn new(
    field: String,
    query_relation: QueryRelation,
    geometries: Vec<LatLonGeometryEnum>,
  ) -> Result<Self> {
    let base = SpatialQuery::new(
      field,
      query_relation,
      Self::validate_geometries(query_relation, geometries)?,
      Self::create_component2d,
    )?;
    Ok(Self { base })
  }

  fn validate_geometries(
    query_relation: QueryRelation,
    geometries: Vec<LatLonGeometryEnum>,
  ) -> Result<Vec<LatLonGeometryEnum>> {
    if query_relation == QueryRelation::Within {
      for geometry in &geometries {
        if matches!(geometry, LatLonGeometryEnum::Line(_)) {
          // TODO: Support the Within relation for line geometries.
          return Err(LuceneError::illegal_argument(
            "LatLonShapeQuery does not support WITHIN queries with line geometries",
          ));
        }
      }
    }
    Ok(geometries)
  }

  fn create_component2d(
    geometries: &[LatLonGeometryEnum],
  ) -> Result<QueryComponent2D<LatLonGeometryEnum>> {
    lat_lon_geometry::create(geometries)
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
    let min_lat =
      GeoEncodingUtils::decode_latitude(NumericUtils::sortable_bytes_to_int(min_triangle, 0));
    let min_lon = GeoEncodingUtils::decode_longitude(NumericUtils::sortable_bytes_to_int(
      min_triangle,
      ShapeField::BYTES,
    ));
    let max_lat = GeoEncodingUtils::decode_latitude(NumericUtils::sortable_bytes_to_int(
      max_triangle,
      2 * ShapeField::BYTES,
    ));
    let max_lon = GeoEncodingUtils::decode_longitude(NumericUtils::sortable_bytes_to_int(
      max_triangle,
      3 * ShapeField::BYTES,
    ));

    // Compare the cell extent using longitude as x and latitude as y.
    self.component2d.relate(min_lon, max_lon, min_lat, max_lat)
  }

  fn intersects(&self, triangle: &[u8]) -> Result<bool> {
    let mut scratch_triangle = DecodedTriangle::new();
    decode_triangle(triangle, &mut scratch_triangle)?;
    match scratch_triangle.type_ {
      DecodedTriangleType::Point => {
        let a_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.a_y);
        let a_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.a_x);
        Ok(self.component2d.contains(a_lon, a_lat))
      },
      DecodedTriangleType::Line => {
        let a_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.a_y);
        let a_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.a_x);
        let b_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.b_y);
        let b_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.b_x);
        Ok(
          self
            .component2d
            .intersects_line_values(a_lon, a_lat, b_lon, b_lat),
        )
      },
      DecodedTriangleType::Triangle => {
        let a_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.a_y);
        let a_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.a_x);
        let b_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.b_y);
        let b_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.b_x);
        let c_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.c_y);
        let c_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.c_x);
        Ok(
          self
            .component2d
            .intersects_triangle_values(a_lon, a_lat, b_lon, b_lat, c_lon, c_lat),
        )
      },
    }
  }

  fn within(&self, triangle: &[u8]) -> Result<bool> {
    let mut scratch_triangle = DecodedTriangle::new();
    decode_triangle(triangle, &mut scratch_triangle)?;
    match scratch_triangle.type_ {
      DecodedTriangleType::Point => {
        let a_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.a_y);
        let a_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.a_x);
        Ok(self.component2d.contains(a_lon, a_lat))
      },
      DecodedTriangleType::Line => {
        let a_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.a_y);
        let a_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.a_x);
        let b_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.b_y);
        let b_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.b_x);
        Ok(
          self
            .component2d
            .contains_line_values(a_lon, a_lat, b_lon, b_lat),
        )
      },
      DecodedTriangleType::Triangle => {
        let a_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.a_y);
        let a_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.a_x);
        let b_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.b_y);
        let b_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.b_x);
        let c_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.c_y);
        let c_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.c_x);
        Ok(
          self
            .component2d
            .contains_triangle_values(a_lon, a_lat, b_lon, b_lat, c_lon, c_lat),
        )
      },
    }
  }

  fn contains(&self, triangle: &[u8]) -> Result<WithinRelation> {
    let mut scratch_triangle = DecodedTriangle::new();
    decode_triangle(triangle, &mut scratch_triangle)?;
    match scratch_triangle.type_ {
      DecodedTriangleType::Point => {
        let a_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.a_y);
        let a_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.a_x);
        self.component2d.within_point(a_lon, a_lat)
      },
      DecodedTriangleType::Line => {
        let a_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.a_y);
        let a_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.a_x);
        let b_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.b_y);
        let b_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.b_x);
        self
          .component2d
          .within_line_values(a_lon, a_lat, scratch_triangle.ab, b_lon, b_lat)
      },
      DecodedTriangleType::Triangle => {
        let a_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.a_y);
        let a_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.a_x);
        let b_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.b_y);
        let b_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.b_x);
        let c_lat = GeoEncodingUtils::decode_latitude(scratch_triangle.c_y);
        let c_lon = GeoEncodingUtils::decode_longitude(scratch_triangle.c_x);
        self.component2d.within_triangle_values(
          a_lon,
          a_lat,
          scratch_triangle.ab,
          b_lon,
          b_lat,
          scratch_triangle.bc,
          c_lon,
          c_lat,
          scratch_triangle.ca,
        )
      },
    }
  }
}

impl SpatialQueryBase for LatLonShapeQuery {
  type Geometry = LatLonGeometryEnum;
  type SpatialVisitor = SpatialVisitorImpl<Arc<QueryComponent2D<LatLonGeometryEnum>>>;

  fn spatial_query(&self) -> &SpatialQuery<Self::Geometry> {
    &self.base
  }

  fn get_spatial_visitor(&self) -> Result<Self::SpatialVisitor> {
    Ok(LatLonShapeQuery::get_spatial_visitor(
      self.base.query_component2d.clone(),
    ))
  }
}

impl LatLonShapeQuery {
  pub fn get_field(&self) -> &str {
    self.base.get_field()
  }

  pub fn get_query_relation(&self) -> QueryRelation {
    self.base.get_query_relation()
  }
}

impl HasIdentity for LatLonShapeQuery {
  fn identity(&self) -> &Identity {
    self.base.identity()
  }
}

impl QueryBase for LatLonShapeQuery {
  type Weight<IRC, SIM>
    = SpatialWeight<Self>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    self.base.to_string("LatLonShapeQuery", field)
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
    SpatialQuery::create_weight(self, score_mode, boost)
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    self.base.visit(visitor, self.into())
  }
}

impl Accountable for LatLonShapeQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
