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
use crate::core::document::spatial_query::{SpatialQuery, SpatialQueryBase, SpatialVisitor};
use crate::core::geo::component2d::{Component2D, WithinRelation};
use crate::core::geo::geo_encoding_utils::{Component2DPredicate, GeoEncodingUtils};
use crate::core::geo::geometry::Geometry;
use crate::core::geo::lat_lon_geometry;
use crate::core::geo::lat_lon_geometry::{LatLonGeometryEnum, LatLonGeometryType};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::point_values::Relation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::QueryBase;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::numeric_utils::NumericUtils;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};
/// Finds indexed geo points that satisfy the given [`QueryRelation`] for the
/// specified geometries ([`LatLonGeometryEnum`]).
///
/// The field must be indexed using one or more LatLonPoint added per document.
pub type LatLonPointQuery = SpatialQuery<LatLonGeometryEnum, LatLonPointSpatial>;

pub(crate) fn lat_lon_point_query(
  field: String,
  query_relation: QueryRelation,
  geometries: Vec<LatLonGeometryEnum>,
) -> Result<LatLonPointQuery> {
  SpatialQuery::from_geometries(
    field,
    query_relation,
    validate_geometry(query_relation, geometries)?,
    LatLonPointSpatial::new,
  )
}

fn validate_geometry(
  query_relation: QueryRelation,
  geometries: Vec<LatLonGeometryEnum>,
) -> Result<Vec<LatLonGeometryEnum>> {
  if query_relation == QueryRelation::Within {
    for geometry in &geometries {
      if matches!(geometry, LatLonGeometryEnum::Line(_)) {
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

impl QueryBase for LatLonPointQuery {
  type Weight<IRC, SIM>
    = crate::core::document::spatial_query::SpatialWeight<LatLonGeometryEnum, LatLonPointSpatial>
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
    let query = self.into();
    SpatialQuery::visit(self, visitor, query)
  }
}

#[derive(Clone)]
pub struct LatLonPointSpatial {
  query_component2d: Arc<LatLonGeometryType<<LatLonGeometryEnum as Geometry>::Component2D>>,
}
impl LatLonPointSpatial {
  pub fn new(geometries: &[LatLonGeometryEnum]) -> Result<Self> {
    let query_component2d = Arc::new(lat_lon_geometry::create(geometries)?);
    Ok(Self { query_component2d })
  }
}
impl SpatialQueryBase for LatLonPointSpatial {
  const QUERY_NAME: &'static str = "LatLonPointQuery";
  type SpatialVisitor =
    SpatialVisitorImpl<Arc<LatLonGeometryType<<LatLonGeometryEnum as Geometry>::Component2D>>>;

  fn get_spatial_visitor(&self) -> Result<Self::SpatialVisitor> {
    // bounding box over all geometries, this can speed up tree intersection/cheaply improve
    // approximation for complex multi-geometries
    let min_lat = GeoEncodingUtils::encode_latitude(self.query_component2d.get_min_y())?;
    let max_lat = GeoEncodingUtils::encode_latitude(self.query_component2d.get_max_y())?;
    let min_lon = GeoEncodingUtils::encode_longitude(self.query_component2d.get_min_x())?;
    let max_lon = GeoEncodingUtils::encode_longitude(self.query_component2d.get_max_x())?;

    Ok(SpatialVisitorImpl {
      query_component2d: self.query_component2d.clone(),
      component2d_predicate: ComponentPredicate::Deferred {
        value: OnceLock::new(),
        build: |geometry| GeoEncodingUtils::create_component_predicate(geometry.clone()),
      },
      min_lat,
      max_lat,
      min_lon,
      max_lon,
    })
  }

  fn equals_to<G: Geometry>(query: &SpatialQuery<G, Self>, other: &SpatialQuery<G, Self>) -> bool {
    query.geometries == other.geometries
  }

  fn hash_code<G: Geometry, H: Hasher>(query: &SpatialQuery<G, Self>, state: &mut H) {
    query.geometries.hash(state);
  }
}

enum ComponentPredicate<C> {
  Ready(Component2DPredicate<C>),
  Deferred {
    value: OnceLock<Result<Component2DPredicate<C>>>,
    build: fn(&C) -> Result<Component2DPredicate<C>>,
  },
}

pub struct SpatialVisitorImpl<C> {
  query_component2d: C,
  component2d_predicate: ComponentPredicate<C>,
  min_lat: i32,
  max_lat: i32,
  min_lon: i32,
  max_lon: i32,
}
impl<C> SpatialVisitorImpl<C> {
  pub fn new(
    query_component2d: C,
    component2d_predicate: Component2DPredicate<C>,
    min_lat: i32,
    max_lat: i32,
    min_lon: i32,
    max_lon: i32,
  ) -> SpatialVisitorImpl<C> {
    SpatialVisitorImpl {
      query_component2d,
      component2d_predicate: ComponentPredicate::Ready(component2d_predicate),
      min_lat,
      max_lat,
      min_lon,
      max_lon,
    }
  }
}

impl<C> SpatialVisitor for SpatialVisitorImpl<C>
where
  C: Component2D,
{
  fn relate(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    let lat_lower_bound = NumericUtils::sortable_bytes_to_int(min_packed_value, 0);
    let lat_upper_bound = NumericUtils::sortable_bytes_to_int(max_packed_value, 0);
    if lat_lower_bound > self.max_lat || lat_upper_bound < self.min_lat {
      return Ok(Relation::CellOutsideQuery);
    }

    let lon_lower_bound = NumericUtils::sortable_bytes_to_int(min_packed_value, LatLonPoint::BYTES);
    let lon_upper_bound = NumericUtils::sortable_bytes_to_int(max_packed_value, LatLonPoint::BYTES);
    if lon_lower_bound > self.max_lon || lon_upper_bound < self.min_lon {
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
    // The Weight shares this visitor across leaves, including the multi-valued precheck.
    let predicate = match &self.component2d_predicate {
      ComponentPredicate::Ready(predicate) => predicate,
      ComponentPredicate::Deferred { value, build } => value
        .get_or_init(|| build(&self.query_component2d))
        .as_ref()
        .map_err(Clone::clone)?,
    };
    Ok(predicate.test(
      NumericUtils::sortable_bytes_to_int(packed_value, 0),
      NumericUtils::sortable_bytes_to_int(packed_value, BitUtil::INT_BYTES),
    ))
  }

  fn within(&self, packed_value: &[u8]) -> Result<bool> {
    self.intersects(packed_value)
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

impl crate::core::util::accountable::Accountable for LatLonPointQuery {
  fn ram_bytes_used(&self) -> crate::core::util::error::lucene_error::Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
