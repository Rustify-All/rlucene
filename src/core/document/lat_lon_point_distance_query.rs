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
use crate::core::geo::geo_encoding_utils::{DistancePredicate, GeoEncodingUtils};
use crate::core::geo::geo_utils::GeoUtils;
use crate::core::geo::rectangle::Rectangle;
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::point_values::{IntersectVisitor, PointValues, Relation};
use crate::core::search::constant_score_scorer::ConstantScoreScorer;
use crate::core::search::constant_score_weight::ConstantScoreWeight;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::QueryRef;
use crate::core::search::query::{QueryBase, QueryWeightSsScorer};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer_supplier::ScorerSupplier;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::weight::Weight;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bit_set_iterator::BitSetIterator;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::doc_id_set_builder::DocIdSetBuilder;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::numeric_utils::NumericUtils;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};

/// Distance query for [`LatLonPoint`].
#[derive(Debug, Clone)]
pub struct LatLonPointDistanceQuery {
  id: Identity,
  field: String,
  latitude: f64,
  longitude: f64,
  radius_meters: f64,
}

impl LatLonPointDistanceQuery {
  pub fn new<FName>(field: FName, latitude: f64, longitude: f64, radius_meters: f64) -> Result<Self>
  where
    FName: Into<String>,
  {
    let field = field.into();
    if !radius_meters.is_finite() || radius_meters < 0.0 {
      return Err(LuceneError::illegal_argument(format!(
        "radiusMeters: '{}' is invalid",
        radius_meters
      )));
    }
    GeoUtils::check_latitude(latitude)?;
    GeoUtils::check_longitude(longitude)?;
    Ok(Self {
      id: Identity::new(),
      field,
      latitude,
      longitude,
      radius_meters,
    })
  }

  /// Returns the field searched by this distance query.
  pub fn get_field(&self) -> &str {
    &self.field
  }

  /// Returns the latitude of the center in degrees.
  pub fn get_latitude(&self) -> f64 {
    self.latitude
  }

  /// Returns the longitude of the center in degrees.
  pub fn get_longitude(&self) -> f64 {
    self.longitude
  }

  /// Returns the search radius in meters.
  pub fn get_radius_meters(&self) -> f64 {
    self.radius_meters
  }
}

impl PartialEq for LatLonPointDistanceQuery {
  fn eq(&self, other: &Self) -> bool {
    self.field == other.field
      && BitUtil::double_to_long_bits(self.latitude) == BitUtil::double_to_long_bits(other.latitude)
      && BitUtil::double_to_long_bits(self.longitude)
        == BitUtil::double_to_long_bits(other.longitude)
      && BitUtil::double_to_long_bits(self.radius_meters)
        == BitUtil::double_to_long_bits(other.radius_meters)
  }
}

impl Eq for LatLonPointDistanceQuery {}

impl Hash for LatLonPointDistanceQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.field.hash(state);
    (BitUtil::double_to_long_bits(self.latitude) as u64).hash(state);
    (BitUtil::double_to_long_bits(self.longitude) as u64).hash(state);
    (BitUtil::double_to_long_bits(self.radius_meters) as u64).hash(state);
  }
}

impl HasIdentity for LatLonPointDistanceQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl QueryBase for LatLonPointDistanceQuery {
  type Weight<IRC, SIM>
    = LatLonPointDistanceWeight
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    let mut sb = String::new();
    if self.field != field {
      sb.push_str(&self.field);
      sb.push(':');
    }
    write!(sb, "{:.1}", self.latitude)?;
    sb.push(',');
    write!(sb, "{:.1}", self.longitude)?;
    sb.push_str(" +/- ");
    write!(sb, "{:.1}", self.radius_meters)?;
    sb.push_str(" meters");
    Ok(sb)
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
    LatLonPointDistanceWeight::new(self, *score_mode, boost)
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    let query = self.into();
    if visitor.accept_field(&self.field) {
      visitor.visit_leaf(query)?;
    }
    Ok(())
  }
}

pub struct LatLonPointDistanceWeight {
  base: ConstantScoreWeight,
  query: LatLonPointDistanceQuery,
  score_mode: ScoreMode,
  min_lat: i32,
  max_lat: i32,
  min_lon: i32,
  max_lon: i32,
  min_lon2: i32,
  sort_key: f64,
  axis_lat: f64,
  distance_predicate: Arc<OnceLock<Result<DistancePredicate>>>,
}

impl LatLonPointDistanceWeight {
  fn new(query: LatLonPointDistanceQuery, score_mode: ScoreMode, boost: f32) -> Result<Self> {
    let box_ =
      Rectangle::from_point_distance(query.latitude, query.longitude, query.radius_meters)?;
    // Compare encoded coordinates against the bounding box before computing distances.
    let min_lat = GeoEncodingUtils::encode_latitude(box_.min_lat)?;
    let max_lat = GeoEncodingUtils::encode_latitude(box_.max_lat)?;
    // Across the dateline, accept longitudes up to max_lon or from min_lon2 onwards.
    let (min_lon, max_lon, min_lon2) = if box_.crosses_dateline() {
      (
        i32::MIN,
        GeoEncodingUtils::encode_longitude(box_.max_lon)?,
        GeoEncodingUtils::encode_longitude(box_.min_lon)?,
      )
    } else {
      (
        GeoEncodingUtils::encode_longitude(box_.min_lon)?,
        GeoEncodingUtils::encode_longitude(box_.max_lon)?,
        // Use the highest encoded longitude as the second interval's threshold for an ordinary
        // box.
        i32::MAX,
      )
    };
    // Compare haversine sort keys so point tests need no inverse sine.
    let sort_key = GeoUtils::distance_query_sort_key(query.radius_meters);
    let axis_lat = Rectangle::axis_lat(query.latitude, query.radius_meters);
    Ok(Self {
      base: ConstantScoreWeight::new(boost),
      query,
      score_mode,
      min_lat,
      max_lat,
      min_lon,
      max_lon,
      min_lon2,
      sort_key,
      axis_lat,
      distance_predicate: Arc::default(),
    })
  }

  /// Creates a visitor that collects documents within the distance limit.
  fn get_intersect_visitor(&self, result: DocIdSetBuilder) -> LatLonDistanceIntersectVisitor {
    LatLonDistanceIntersectVisitor::new(result, self.distance_context())
  }

  fn distance_context(&self) -> LatLonDistanceContext {
    LatLonDistanceContext {
      latitude: self.query.latitude,
      longitude: self.query.longitude,
      radius_meters: self.query.radius_meters,
      min_lat: self.min_lat,
      max_lat: self.max_lat,
      min_lon: self.min_lon,
      max_lon: self.max_lon,
      min_lon2: self.min_lon2,
      sort_key: self.sort_key,
      axis_lat: self.axis_lat,
      distance_predicate: self.distance_predicate.clone(),
    }
  }
}

impl<IRC> SegmentCacheable<IRC> for LatLonPointDistanceWeight
where
  IRC: IndexReaderContext + 'static,
{
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}

impl<IRC, SIM> Weight<IRC, SIM> for LatLonPointDistanceWeight
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
{
  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let scorer = self.scorer(context, searcher)?;
    self.base.explain(scorer, doc, self.query.to_string("")?)
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }

  type ScorerSupplier = ScorerSupplierImpl<<IRCLeafReader<IRC> as LeafReader>::PointValues>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let reader = context.reader();
    let values = match reader.get_point_values(&self.query.field)? {
      Some(values) => values,
      // This field has no point values in the segment.
      None => return Ok(None),
    };
    let field_infos = reader.get_field_infos()?;
    let Some(field_info) = field_infos.field_info_by_name(&self.query.field)? else {
      // A leaf without field metadata has no scorer for this query.
      return Ok(None);
    };
    LatLonPoint::check_compatible(field_info)?;
    // Collect the matching document IDs for this leaf.
    let result = DocIdSetBuilder::from_point_values(reader.max_doc()?, &values, &self.query.field)?;
    let visitor = self.get_intersect_visitor(result);
    Ok(Some(ScorerSupplierImpl::new(
      self.base.score(),
      self.score_mode,
      values,
      visitor,
    )))
  }
}

struct LatLonDistanceContext {
  latitude: f64,
  longitude: f64,
  radius_meters: f64,
  min_lat: i32,
  max_lat: i32,
  min_lon: i32,
  max_lon: i32,
  min_lon2: i32,
  sort_key: f64,
  axis_lat: f64,
  distance_predicate: Arc<OnceLock<Result<DistancePredicate>>>,
}

impl LatLonDistanceContext {
  fn matches(&self, packed_value: &[u8]) -> Result<bool> {
    let lat = NumericUtils::sortable_bytes_to_int(packed_value, 0);
    // Reject points outside the encoded latitude and longitude bounds before computing a
    // distance.
    if lat > self.max_lat || lat < self.min_lat {
      return Ok(false);
    }
    let lon = NumericUtils::sortable_bytes_to_int(packed_value, LatLonPoint::BYTES);
    if (lon > self.max_lon || lon < self.min_lon) && lon < self.min_lon2 {
      return Ok(false);
    }
    // Cost estimation only calls compare. Build the table for the first exact point test.
    let predicate = self
      .distance_predicate
      .get_or_init(|| {
        GeoEncodingUtils::create_distance_predicate(
          self.latitude,
          self.longitude,
          self.radius_meters,
        )
      })
      .as_ref()
      .map_err(Clone::clone)?;
    Ok(predicate.test(lat, lon))
  }
  // Reject cells outside the circle's bounding box, using two longitude intervals
  // when it crosses the dateline. A box overlap alone does not imply a circle hit.
  // GeoUtils::relate checks for disjointness and full containment. For very wide
  // cells it may be unable to prove containment, so the visitor descends into
  // those cells as well as cells crossing the circle boundary.
  fn relate(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    let lat_lower_bound = NumericUtils::sortable_bytes_to_int(min_packed_value, 0);
    let lat_upper_bound = NumericUtils::sortable_bytes_to_int(max_packed_value, 0);
    // Reject cells outside the latitude interval first.
    if lat_lower_bound > self.max_lat || lat_upper_bound < self.min_lat {
      return Ok(Relation::CellOutsideQuery);
    }

    let lon_lower_bound = NumericUtils::sortable_bytes_to_int(min_packed_value, LatLonPoint::BYTES);
    let lon_upper_bound = NumericUtils::sortable_bytes_to_int(max_packed_value, LatLonPoint::BYTES);
    // Both longitude intervals must miss the cell before we can discard it.
    if (lon_lower_bound > self.max_lon || lon_upper_bound < self.min_lon)
      && lon_upper_bound < self.min_lon2
    {
      return Ok(Relation::CellOutsideQuery);
    }

    GeoUtils::relate(
      GeoEncodingUtils::decode_latitude(lat_lower_bound),
      GeoEncodingUtils::decode_latitude(lat_upper_bound),
      GeoEncodingUtils::decode_longitude(lon_lower_bound),
      GeoEncodingUtils::decode_longitude(lon_upper_bound),
      self.latitude,
      self.longitude,
      self.sort_key,
      self.axis_lat,
    )
  }
}

pub struct ScorerSupplierImpl<PV> {
  score: f32,
  score_mode: ScoreMode,
  values: PV,
  visitor: LatLonDistanceIntersectVisitor,
  cost: i64,
}

impl<PV> ScorerSupplierImpl<PV> {
  fn new(
    score: f32,
    score_mode: ScoreMode,
    values: PV,
    visitor: LatLonDistanceIntersectVisitor,
  ) -> Self {
    Self {
      score,
      score_mode,
      values,
      visitor,
      cost: -1,
    }
  }
}

impl<IRC, SIM> ScorerSupplier<IRC, SIM>
  for ScorerSupplierImpl<<IRCLeafReader<IRC> as LeafReader>::PointValues>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
  IRCLeafReader<IRC>: LeafReader,
{
  type Scorer = QueryWeightSsScorer<IRC, SIM>;
  type BulkScorer = crate::core::search::weight::DefaultBulkScorer<Self::Scorer>;

  fn get(
    &mut self,
    _lead_cost: i64,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Scorer>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let reader = context.reader();
    let size = self.values.size()?;
    // Clearing misses is safe only if every document has exactly one point.
    // Prefer the inverse traversal when the estimated cost exceeds half
    // the leaf's document count.
    if self.values.get_doc_count()? == reader.max_doc()?
      && self.values.get_doc_count()? as usize == size
      && self.cost(context, searcher)? > reader.max_doc()? as i64 / 2
    {
      let max_doc = reader.max_doc()?;
      let mut result = FixedBitSet::new(max_doc as usize);
      result.set_with_range(0, max_doc as usize);
      let cost = {
        let mut visitor = LatLonDistanceInverseIntersectVisitor::new(
          &mut result,
          max_doc as i64,
          &self.visitor.ctx,
        );
        self.values.intersect(&mut visitor)?;
        visitor.cost
      };
      let iterator = BitSetIterator::new(result, cost)?;
      return Ok(QueryWeightSsScorer::<IRC, SIM>::new(
        ConstantScoreScorer::from_disi(self.score, self.score_mode, iterator),
      ));
    }
    self.values.intersect(&mut self.visitor)?;
    let iterator = self.visitor.result.build_iterator()?;
    Ok(QueryWeightSsScorer::<IRC, SIM>::new(
      ConstantScoreScorer::from_disi(self.score, self.score_mode, iterator),
    ))
  }

  fn bulk_scorer(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::BulkScorer>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(Some(self.default_bulk_scorer(context, searcher)?))
  }

  fn cost(
    &mut self,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i64>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    if self.cost == -1 {
      self.cost = self.values.estimate_doc_count(&self.visitor)?;
      debug_assert!(self.cost >= 0);
    }
    Ok(self.cost)
  }
}

struct LatLonDistanceIntersectVisitor {
  result: DocIdSetBuilder,
  ctx: LatLonDistanceContext,
}

impl LatLonDistanceIntersectVisitor {
  fn new(result: DocIdSetBuilder, ctx: LatLonDistanceContext) -> Self {
    Self { result, ctx }
  }
}

impl IntersectVisitor for LatLonDistanceIntersectVisitor {
  fn grow(&mut self, count: usize) -> Result<()> {
    self.result.grow(count)?;
    Ok(())
  }

  fn visit(&mut self, doc_id: i32) -> Result<()> {
    self.result.add_doc(doc_id)?;
    Ok(())
  }

  fn visit_with_iterator<I>(&mut self, iterator: &mut I) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    self.result.add_disi(iterator)
  }

  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()> {
    if self.ctx.matches(packed_value)? {
      self.visit(doc_id)?;
    }
    Ok(())
  }

  fn visit_iterator_with_packed_value<I>(
    &mut self,
    iterator: &mut I,
    packed_value: &[u8],
  ) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    if self.ctx.matches(packed_value)? {
      self.result.add_disi(iterator)?;
    }
    Ok(())
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    self.ctx.relate(min_packed_value, max_packed_value)
  }
}

struct LatLonDistanceInverseIntersectVisitor<'a> {
  result: &'a mut FixedBitSet,
  cost: i64,
  ctx: &'a LatLonDistanceContext,
}

impl<'a> LatLonDistanceInverseIntersectVisitor<'a> {
  fn new(result: &'a mut FixedBitSet, cost: i64, ctx: &'a LatLonDistanceContext) -> Self {
    Self { result, cost, ctx }
  }
}

impl IntersectVisitor for LatLonDistanceInverseIntersectVisitor<'_> {
  fn visit(&mut self, doc_id: i32) -> Result<()> {
    self.result.clear_with_index(doc_id as usize)?;
    self.cost -= 1;
    Ok(())
  }

  fn visit_with_iterator<I>(&mut self, iterator: &mut I) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    self.result.and_not_iter(iterator)?;
    self.cost = (self.cost - iterator.cost()?).max(0);
    Ok(())
  }

  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()> {
    if !self.ctx.matches(packed_value)? {
      self.visit(doc_id)?;
    }
    Ok(())
  }

  fn visit_iterator_with_packed_value<I>(
    &mut self,
    iterator: &mut I,
    packed_value: &[u8],
  ) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    if !self.ctx.matches(packed_value)? {
      self.visit_with_iterator(iterator)?;
    }
    Ok(())
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    Ok(match self.ctx.relate(min_packed_value, max_packed_value)? {
      // The inverse visitor clears misses. Skip fully matching cells and clear every document
      // in cells entirely outside the query.
      Relation::CellInsideQuery => Relation::CellOutsideQuery,
      Relation::CellOutsideQuery => Relation::CellInsideQuery,
      Relation::CellCrossesQuery => Relation::CellCrossesQuery,
    })
  }
}

impl crate::core::util::accountable::Accountable for LatLonPointDistanceQuery {
  fn ram_bytes_used(&self) -> crate::core::util::error::lucene_error::Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
