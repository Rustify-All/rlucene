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
use crate::core::document::lat_lon_point::LatLonPoint;
use crate::core::document::shape_field::QueryRelation;
use crate::core::document::spatial_query::{
  QueryComponent2D, SpatialQuery, SpatialQueryBase, SpatialVisitor, SpatialWeight,
};
use crate::core::geo::component2d::{Component2D, WithinRelation};
use crate::core::geo::geo_encoding_utils::{Component2DPredicate, GeoEncodingUtils};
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
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::numeric_utils::NumericUtils;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};

/// Finds indexed geo points that satisfy the given [`QueryRelation`] with the
/// specified array of [`LatLonGeometry`](crate::core::geo::lat_lon_geometry::LatLonGeometry) values.
///
/// Each document must be indexed using one or more [`LatLonPoint`] fields.
#[derive(Clone, Debug)]
pub struct LatLonPointQuery {
  base: SpatialQuery<LatLonGeometryEnum>,
}

impl LatLonPointQuery {
  /// Creates a query that matches indexed points against the provided geometries.
  pub(crate) fn new(
    field: String,
    query_relation: QueryRelation,
    geometries: Vec<LatLonGeometryEnum>,
  ) -> Result<Self> {
    let base = SpatialQuery::new(
      field,
      query_relation,
      Self::validate_geometry(query_relation, geometries)?,
      Self::create_component2d,
    )?;
    Ok(Self { base })
  }

  fn validate_geometry(
    query_relation: QueryRelation,
    geometries: Vec<LatLonGeometryEnum>,
  ) -> Result<Vec<LatLonGeometryEnum>> {
    if query_relation == QueryRelation::Within {
      for geometry in &geometries {
        if matches!(geometry, LatLonGeometryEnum::Line(_)) {
          // TODO: line queries do not support within relations
          return Err(LuceneError::illegal_argument(
            "LatLonPointQuery does not support WITHIN queries with line geometries",
          ));
        }
      }
    }
    if query_relation == QueryRelation::Contains {
      for geometry in &geometries {
        if !matches!(geometry, LatLonGeometryEnum::Point(_)) {
          return Err(LuceneError::illegal_argument(
            "LatLonPointQuery does not support CONTAINS queries with non-points geometries",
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
}

impl SpatialQueryBase for LatLonPointQuery {
  type Geometry = LatLonGeometryEnum;
  type SpatialVisitor = SpatialVisitorImpl<Arc<QueryComponent2D<LatLonGeometryEnum>>>;

  fn spatial_query(&self) -> &SpatialQuery<Self::Geometry> {
    &self.base
  }

  fn get_spatial_visitor(&self) -> Result<Self::SpatialVisitor> {
    let query_component2d = &self.base.query_component2d;
    // Share the predicate across leaves and build it only if a point needs testing.
    let component2d_predicate = OnceLock::new();
    // Bounding box over all geometries, this can speed up tree intersection/cheaply improve
    // approximation for complex multi-geometries.
    let min_lat = GeoEncodingUtils::encode_latitude(query_component2d.get_min_y())?;
    let max_lat = GeoEncodingUtils::encode_latitude(query_component2d.get_max_y())?;
    let min_lon = GeoEncodingUtils::encode_longitude(query_component2d.get_min_x())?;
    let max_lon = GeoEncodingUtils::encode_longitude(query_component2d.get_max_x())?;

    Ok(SpatialVisitorImpl {
      query_component2d: query_component2d.clone(),
      component2d_predicate,
      min_lat,
      max_lat,
      min_lon,
      max_lon,
    })
  }
}

pub struct SpatialVisitorImpl<C> {
  query_component2d: C,
  component2d_predicate: OnceLock<Result<Component2DPredicate<C>>>,
  min_lat: i32,
  max_lat: i32,
  min_lon: i32,
  max_lon: i32,
}

impl<C> SpatialVisitor for SpatialVisitorImpl<C>
where
  C: Component2D + Clone,
{
  fn relate(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    let lat_lower_bound = NumericUtils::sortable_bytes_to_int(min_packed_value, 0);
    let lat_upper_bound = NumericUtils::sortable_bytes_to_int(max_packed_value, 0);
    if lat_lower_bound > self.max_lat || lat_upper_bound < self.min_lat {
      // Outside of global bounding box range.
      return Ok(Relation::CellOutsideQuery);
    }

    let lon_lower_bound = NumericUtils::sortable_bytes_to_int(min_packed_value, LatLonPoint::BYTES);
    let lon_upper_bound = NumericUtils::sortable_bytes_to_int(max_packed_value, LatLonPoint::BYTES);
    if lon_lower_bound > self.max_lon || lon_upper_bound < self.min_lon {
      // Outside of global bounding box range.
      return Ok(Relation::CellOutsideQuery);
    }

    let cell_min_lat = GeoEncodingUtils::decode_latitude(lat_lower_bound);
    let cell_min_lon = GeoEncodingUtils::decode_longitude(lon_lower_bound);
    let cell_max_lat = GeoEncodingUtils::decode_latitude(lat_upper_bound);
    let cell_max_lon = GeoEncodingUtils::decode_longitude(lon_upper_bound);

    self
      .query_component2d
      .relate(cell_min_lon, cell_max_lon, cell_min_lat, cell_max_lat)
  }

  fn intersects(&self, packed_value: &[u8]) -> Result<bool> {
    let predicate = self
      .component2d_predicate
      .get_or_init(|| GeoEncodingUtils::create_component_predicate(self.query_component2d.clone()))
      .as_ref()
      .map_err(Clone::clone)?;
    Ok(predicate.test(
      NumericUtils::sortable_bytes_to_int(packed_value, 0),
      NumericUtils::sortable_bytes_to_int(packed_value, BitUtil::INT_BYTES),
    ))
  }

  fn within(&self, packed_value: &[u8]) -> Result<bool> {
    let predicate = self
      .component2d_predicate
      .get_or_init(|| GeoEncodingUtils::create_component_predicate(self.query_component2d.clone()))
      .as_ref()
      .map_err(Clone::clone)?;
    Ok(predicate.test(
      NumericUtils::sortable_bytes_to_int(packed_value, 0),
      NumericUtils::sortable_bytes_to_int(packed_value, BitUtil::INT_BYTES),
    ))
  }

  fn contains(&self, packed_value: &[u8]) -> Result<WithinRelation> {
    self.query_component2d.within_point(
      GeoEncodingUtils::decode_longitude(NumericUtils::sortable_bytes_to_int(
        packed_value,
        BitUtil::INT_BYTES,
      )),
      GeoEncodingUtils::decode_latitude(NumericUtils::sortable_bytes_to_int(packed_value, 0)),
    )
  }
}

impl LatLonPointQuery {
  pub fn get_field(&self) -> &str {
    self.base.get_field()
  }

  pub fn get_query_relation(&self) -> QueryRelation {
    self.base.get_query_relation()
  }
}

impl HasIdentity for LatLonPointQuery {
  fn identity(&self) -> &Identity {
    self.base.identity()
  }
}

impl QueryBase for LatLonPointQuery {
  type Weight<IRC, SIM>
    = SpatialWeight<Self>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    self.base.to_string("LatLonPointQuery", field)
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

impl PartialEq for LatLonPointQuery {
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base && self.base.geometries == other.base.geometries
  }
}

impl Eq for LatLonPointQuery {}

impl Hash for LatLonPointQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.base.geometries.hash(state);
  }
}

impl Accountable for LatLonPointQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
