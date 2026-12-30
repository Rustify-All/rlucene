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
use crate::core::search::query::QueryRef;

use crate::core::document::lat_lon_point::LatLonPoint;
use crate::core::geo::geo_encoding_utils::GeoEncodingUtils;
use crate::core::geo::geo_utils::GeoUtils;
use crate::core::geo::rectangle::Rectangle;
use crate::core::index::doc_values::{
  DocValues, NumericDocValuesEnum3WithEmpty, SortedNumericDocValuesEnum3WithEmpty,
};
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::index_reader_context::{
  IRCLeafReader, IRCNDV, IRCSNDV, IndexReaderContext,
};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::point_values::{
  IntersectVisitor, PointValues, Relation, is_estimated_point_count_greater_than_or_equal_to,
};
use crate::core::index::singleton_sorted_numeric_doc_values::SingletonSortedNumericDocValues;
use crate::core::index::sorted_numeric_doc_values::SortedNumericDocValues;
use crate::core::search::approximation_disi::ApproximationBitSetAccess;
use crate::core::search::approximation_disi::ApproximationDISI;
use crate::core::search::doc_id_set_iterator::BitSetIteratorAccess;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::{DocIdSetIteratorEnum2, EmptyDISI};
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::QueryBase;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::scorer_supplier::ScorerSupplier;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::Weight;
use crate::core::util::CoreHelper;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::doc_id_set_builder::{DocIdSetBuilder, OwnedDocIdSetBuilderIterator};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::numeric_utils::NumericUtils;
use crate::core::util::sloppy_math::SloppyMath;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct LatLonPointDistanceFeatureQuery {
  id: Identity,
  field: String,
  origin_lat: f64,
  origin_lon: f64,
  pivot_distance: f64,
}

impl LatLonPointDistanceFeatureQuery {
  pub(crate) fn new(
    field: String,
    origin_lat: f64,
    origin_lon: f64,
    pivot_distance: f64,
  ) -> Result<Self> {
    GeoUtils::check_latitude(origin_lat)?;
    GeoUtils::check_longitude(origin_lon)?;
    if pivot_distance <= 0.0 {
      return Err(LuceneError::illegal_argument(format!(
        "pivotDistance must be > 0, got {pivot_distance}"
      )));
    }
    Ok(Self {
      id: Identity::new(),
      field,
      origin_lat,
      origin_lon,
      pivot_distance,
    })
  }
}

impl PartialEq for LatLonPointDistanceFeatureQuery {
  fn eq(&self, other: &Self) -> bool {
    // Compare distinct instances with primitive `==`; the identity case keeps `Eq`
    // reflexive when an accepted value is NaN.
    std::ptr::eq(self, other)
      || (self.field == other.field
        && self.origin_lat == other.origin_lat
        && self.origin_lon == other.origin_lon
        && self.pivot_distance == other.pivot_distance)
  }
}

impl Eq for LatLonPointDistanceFeatureQuery {}

impl Hash for LatLonPointDistanceFeatureQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.field.hash(state);
    CoreHelper::hash_bits_f64_for_primitive_eq(self.origin_lat).hash(state);
    CoreHelper::hash_bits_f64_for_primitive_eq(self.origin_lon).hash(state);
    CoreHelper::hash_bits_f64_for_primitive_eq(self.pivot_distance).hash(state);
  }
}

impl HasIdentity for LatLonPointDistanceFeatureQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl QueryBase for LatLonPointDistanceFeatureQuery {
  type Weight<IRC, SIM>
    = LatLonPointDistanceFeatureWeight
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    Ok(format!(
      "LatLonPointDistanceFeatureQuery(field={field},originLat={},originLon={},pivotDistance={})",
      self.origin_lat, self.origin_lon, self.pivot_distance
    ))
  }

  fn create_weight<IRC, SIM>(
    self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    Self: Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(LatLonPointDistanceFeatureWeight::new(self, boost))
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

pub struct LatLonPointDistanceFeatureWeight {
  parent_query: Arc<LatLonPointDistanceFeatureQuery>,
  query_meta: QueryMeta,
  boost: f32,
}

impl LatLonPointDistanceFeatureWeight {
  fn new(query: LatLonPointDistanceFeatureQuery, boost: f32) -> Self {
    let query_meta = QueryMeta {
      origin_lat: query.origin_lat,
      origin_lon: query.origin_lon,
      pivot_distance: query.pivot_distance,
    };
    Self {
      parent_query: Arc::new(query),
      query_meta,
      boost,
    }
  }
}
fn select_value_with_geo<SNDV, NDV>(
  multi_doc_values: SortedNumericDocValuesEnum3WithEmpty<
    SNDV,
    SingletonSortedNumericDocValues<NDV>,
  >,
  origin_lat: f64,
  origin_lon: f64,
) -> Result<NumericDocValuesEnum3WithEmpty<NumericDocValuesImpl<SNDV>, NDV>>
where
  SNDV: SortedNumericDocValues,
  NDV: NumericDocValues,
{
  let r = match multi_doc_values {
    SortedNumericDocValuesEnum3WithEmpty::A(v) => {
      let v = NumericDocValuesImpl::new(v, origin_lat, origin_lon);
      NumericDocValuesEnum3WithEmpty::A(v)
    },
    SortedNumericDocValuesEnum3WithEmpty::B(mut v) => {
      let singleton = DocValues::unwrap_singleton_numeric(&mut v)?;
      NumericDocValuesEnum3WithEmpty::B(singleton)
    },
    SortedNumericDocValuesEnum3WithEmpty::C(mut v) => {
      let singleton = DocValues::unwrap_singleton_numeric(&mut v)?;
      NumericDocValuesEnum3WithEmpty::C(singleton)
    },
  };
  Ok(r)
}
pub type SelectValue<IRC> =
  NumericDocValuesEnum3WithEmpty<NumericDocValuesImpl<IRCSNDV<IRC>>, IRCNDV<IRC>>;

impl<IRC> SegmentCacheable<IRC> for LatLonPointDistanceFeatureWeight
where
  IRC: IndexReaderContext + 'static,
{
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}

impl<IRC, SIM> Weight<IRC, SIM> for LatLonPointDistanceFeatureWeight
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
{
  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let query = self.parent_query.as_ref();
    let reader = context.reader();
    let mut multi_doc_values = DocValues::get_sorted_numeric(reader, &query.field)?;
    if !multi_doc_values.advance_exact(doc)? {
      return Ok(Explanation::no_match_no_details(format!(
        "Document {doc} doesn't have a value for field {}",
        query.field
      )));
    }
    let encoded = select_value(
      &mut multi_doc_values,
      self.query_meta.origin_lat,
      self.query_meta.origin_lon,
    )?;
    let latitude_bits = (encoded >> 32) as i32;
    let longitude_bits = encoded as i32;
    let lat = GeoEncodingUtils::decode_latitude(latitude_bits);
    let lon = GeoEncodingUtils::decode_longitude(longitude_bits);
    let distance = get_distance_from_encoded(
      encoded,
      self.query_meta.origin_lat,
      self.query_meta.origin_lon,
    );
    let score = (self.boost as f64
      * (self.query_meta.pivot_distance / (self.query_meta.pivot_distance + distance)))
      as f32;
    Ok(Explanation::match_(
      score,
      "Distance score, computed as weight * pivotDistance / (pivotDistance + abs(distance)) from:",
      vec![
        Explanation::match_no_details(self.boost, "weight"),
        Explanation::match_no_details(self.query_meta.pivot_distance, "pivotDistance"),
        Explanation::match_no_details(self.query_meta.origin_lat, "originLat"),
        Explanation::match_no_details(self.query_meta.origin_lon, "originLon"),
        Explanation::match_no_details(lat, "current lat"),
        Explanation::match_no_details(lon, "current lon"),
        Explanation::match_no_details(distance, "distance"),
      ],
    ))
  }

  fn get_query(&self) -> QueryRef<'_> {
    QueryRef::LatLonPointDistanceFeature(self.parent_query.as_ref())
  }

  type ScorerSupplier = ScorerSupplierImpl<SelectValue<IRC>>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let query = self.parent_query.as_ref();
    let reader = context.reader();
    // There are no indexed points for this field in this segment.
    if reader.get_point_values(&query.field)?.is_none() {
      return Ok(None);
    }
    let multi_doc_values = DocValues::get_sorted_numeric(reader, &query.field)?;
    let max_doc = reader.max_doc()?;
    let doc_values = select_value_with_geo(
      multi_doc_values,
      self.query_meta.origin_lat,
      self.query_meta.origin_lon,
    )?;
    let v = ScorerSupplierImpl::new(
      self.parent_query.clone(),
      self.query_meta.clone(),
      max_doc,
      self.boost,
      Some(doc_values),
    )?;
    Ok(Some(v))
  }
}
#[derive(Clone)]
pub struct QueryMeta {
  origin_lat: f64,
  origin_lon: f64,
  pivot_distance: f64,
}
pub struct ScorerSupplierImpl<DV> {
  parent_query: Arc<LatLonPointDistanceFeatureQuery>,
  query_meta: QueryMeta,
  max_doc: i32,
  boost: f32,
  doc_values: Option<DV>,
  cost: i64,
}
impl<DV> ScorerSupplierImpl<DV>
where
  DV: NumericDocValues,
{
  fn new(
    parent_query: Arc<LatLonPointDistanceFeatureQuery>,
    query_meta: QueryMeta,
    max_doc: i32,
    boost: f32,
    doc_values: Option<DV>,
  ) -> Result<Self> {
    let cost = doc_values
      .as_ref()
      .ok_or_else(|| {
        LuceneError::illegal_state("docValues must be present to compute cost".to_string())
      })?
      .cost()?;
    Ok(Self {
      parent_query,
      query_meta,
      max_doc,
      boost,
      doc_values,
      cost,
    })
  }
}
impl<IRC, SIM> ScorerSupplier<IRC, SIM> for ScorerSupplierImpl<SelectValue<IRC>>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
{
  type Scorer = DistanceScorer<<IRCLeafReader<IRC> as LeafReader>::PointValues, SelectValue<IRC>>;
  type BulkScorer = crate::core::search::weight::DefaultBulkScorer<Self::Scorer>;

  fn get(
    &mut self,
    lead_cost: i64,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Scorer>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let query = self.parent_query.as_ref();
    let reader = context.reader();
    let point_values = reader.get_point_values(&query.field)?.ok_or_else(|| {
      LuceneError::illegal_state(format!("Field {} does not have point values", query.field))
    })?;
    let doc_values = match self.doc_values.take() {
      Some(v) => v,
      None => return Err(LuceneError::illegal_state("get only call once")),
    };
    let v = DistanceScorer::new(
      self.max_doc,
      lead_cost,
      self.boost,
      point_values,
      doc_values,
      self.query_meta.clone(),
    );
    Ok(v)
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
    Ok(self.cost)
  }
}

pub struct DistanceScorer<PV, ND> {
  max_doc: i32,
  disi: DocIdSetIteratorImpl<ND>,
  lead_cost: i64,
  boost: f32,
  point_values: PV,
  max_distance: f64,
  set_min_competitive_score_counter: i32,
  query_meta: QueryMeta,
}

impl<PV, ND> DistanceScorer<PV, ND> {
  fn new(
    max_doc: i32,
    lead_cost: i64,
    boost: f32,
    point_values: PV,
    doc_values: ND,
    query_meta: QueryMeta,
  ) -> Self {
    let disi = DocIdSetIteratorImpl::new(doc_values);
    Self {
      max_doc,
      disi,
      lead_cost,
      boost,
      point_values,
      max_distance: GeoUtils::EARTH_MEAN_RADIUS_METERS * std::f64::consts::PI,
      set_min_competitive_score_counter: 0,
      query_meta,
    }
  }
  fn score_with_distance(&self, distance: f64) -> f32 {
    (self.boost as f64
      * (self.query_meta.pivot_distance / (self.query_meta.pivot_distance + distance))) as f32
  }
  /// Finds a distance that still meets `min_score` using the same rounded
  /// score as collection. If the previous bound fails, bisect until the
  /// passing and failing distances are at most one meter apart and return
  /// the passing endpoint.
  fn compute_max_distance(&self, min_score: f32, previous_max_distance: f64) -> f64 {
    debug_assert!(self.score_with_distance(0.0) >= min_score);

    if self.score_with_distance(previous_max_distance) >= min_score {
      // The minimum score has not increased enough to shrink the search radius.
      return previous_max_distance;
    }

    debug_assert!(self.score_with_distance(previous_max_distance) < min_score);

    let mut min = 0.0f64;
    let mut max = previous_max_distance;

    // The score at min is at least min_score, while the score at max is below it.
    while max - min > 1.0 {
      let mid = (min + max) / 2.0;
      let score = self.score_with_distance(mid);
      if score >= min_score {
        min = mid;
      } else {
        max = mid;
      }
    }

    debug_assert!(self.score_with_distance(min) >= min_score);
    debug_assert!(min == f64::MAX || self.score_with_distance(min + 1.0) < min_score);

    min
  }
}

impl<PV, ND> Scorable for DistanceScorer<PV, ND>
where
  ND: NumericDocValues + 'static,
  PV: PointValues,
{
  type Child<'a>
    = crate::core::search::dummy::dummy_scorable::DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    let doc_id = self.scoring_doc_id()?;
    if !self.disi.doc_values.advance_exact(doc_id)? {
      return Ok(0.0);
    }
    let long_value = self.disi.doc_values.long_value()?;
    Ok(self.score_with_distance(get_distance_from_encoded(
      long_value,
      self.query_meta.origin_lat,
      self.query_meta.origin_lon,
    )))
  }

  fn set_min_competitive_score(&mut self, min_score: f32) -> Result<()> {
    if min_score > self.boost {
      self.disi.set_empty();
      return Ok(());
    }

    self.set_min_competitive_score_counter += 1;
    // After the first 256 updates, reconsider the expensive iterator rebuild
    // only on calls whose low five counter bits are all set.
    if self.set_min_competitive_score_counter > 256
      && (self.set_min_competitive_score_counter & 0x1f) != 0x1f
    {
      return Ok(());
    }

    let previous_max_distance = self.max_distance;
    self.max_distance = self.compute_max_distance(min_score, self.max_distance);
    // A tighter score threshold may still produce the same distance bound.
    if self.max_distance == previous_max_distance {
      return Ok(());
    }

    // Use the box to narrow the candidate set. Scoring still uses the
    // nearest encoded doc value and its haversine distance in meters.
    let box_ = Rectangle::from_point_distance(
      self.query_meta.origin_lat,
      self.query_meta.origin_lon,
      self.max_distance,
    )?;
    let min_lat = GeoEncodingUtils::encode_latitude(box_.min_lat)?;
    let max_lat = GeoEncodingUtils::encode_latitude(box_.max_lat)?;
    let min_lon = GeoEncodingUtils::encode_longitude(box_.min_lon)?;
    let max_lon = GeoEncodingUtils::encode_longitude(box_.max_lon)?;
    let cross_dateline = box_.crosses_dateline();

    let result = DocIdSetBuilder::new(self.max_doc);
    let doc = self.scoring_doc_id()?;
    let mut visitor = DistanceScorerIntersectVisitor::new(
      result,
      doc,
      min_lat,
      max_lat,
      min_lon,
      max_lon,
      cross_dateline,
    );

    let current_query_cost = self.lead_cost.min(self.disi.cost()?);
    // Rebuild the iterator only if the box is estimated to visit fewer than one eighth of the
    // cheaper current traversal.
    // TODO: Check whether eight is the best factor for this trade-off.
    let threshold = ((current_query_cost as u64) >> 3) as i64;
    if is_estimated_point_count_greater_than_or_equal_to(
      &visitor,
      &mut self.point_values.get_point_tree()?,
      threshold,
    )? {
      return Ok(());
    }

    self.point_values.intersect(&mut visitor)?;
    let it = visitor.result.build_iterator()?;
    self.disi.set_builder_iterator(it);
    Ok(())
  }
}

impl<PV, ND> FixedScore for DistanceScorer<PV, ND> {}

impl<PV, ND> DocIdSetIterator for DistanceScorer<PV, ND>
where
  ND: NumericDocValues + 'static,
  PV: PointValues,
{
  fn doc_id(&self) -> i32 {
    // Delegate to the current iterator because a higher competitive score can replace it during
    // collection.
    DocIdSetIterator::doc_id(&self.disi)
  }
  fn next_doc(&mut self) -> Result<i32> {
    DocIdSetIterator::next_doc(&mut self.disi)
  }
  fn advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::advance(&mut self.disi, target)
  }
  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::slow_advance(&mut self.disi, target)
  }
  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&self.disi)
  }
}
impl<PV, ND> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for DistanceScorer<PV, ND>
where
  ND: NumericDocValues + 'static,
  PV: PointValues,
{
}
impl<PV, ND> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for DistanceScorer<PV, ND>
where
  ND: NumericDocValues + 'static,
  PV: PointValues,
{
}
impl<PV, ND> ApproximationDISI for DistanceScorer<PV, ND>
where
  ND: NumericDocValues + 'static,
  PV: PointValues,
{
  fn approx_doc_id(&self) -> i32 {
    DocIdSetIterator::doc_id(&{ &self.disi })
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    DocIdSetIterator::next_doc(&mut { &mut self.disi })
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::advance(&mut { &mut self.disi }, target)
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::slow_advance(&mut { &mut self.disi }, target)
  }
  fn approx_cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&{ &self.disi })
  }
}
impl<PV, ND> ApproximationBitSetAccess for DistanceScorer<PV, ND>
where
  ND: NumericDocValues + 'static,
  PV: PointValues,
{
  fn approx_is_bit_iter(&self) -> bool {
    BitSetIteratorAccess::is_bit_iter(&{ &self.disi })
  }
  fn approx_get(&self, index: usize) -> Result<bool> {
    BitSetIteratorAccess::get(&{ &self.disi }, index)
  }
  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    BitSetIteratorAccess::set_doc_id(&mut { &mut self.disi }, doc)
  }
  fn approx_bit_set_length(&self) -> Result<usize> {
    BitSetIteratorAccess::bit_set_length(&{ &self.disi })
  }
}

impl<PV, ND> TwoPhaseIterator for DistanceScorer<PV, ND>
where
  ND: NumericDocValues + 'static,
  PV: PointValues,
{
  fn matches(&mut self) -> Result<bool> {
    Ok(true)
  }
  fn match_cost(&self) -> f32 {
    0.0
  }
}

impl<PV, ND> Scorer for DistanceScorer<PV, ND>
where
  ND: NumericDocValues + 'static,
  PV: PointValues,
{
  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.disi.doc)
  }

  fn get_max_score(&mut self, _upto: i32) -> Result<f32> {
    Ok(self.boost)
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    TwoPhaseState::No
  }
}

struct DistanceScorerIntersectVisitor {
  result: DocIdSetBuilder,
  doc: i32,
  min_lat: i32,
  max_lat: i32,
  min_lon: i32,
  max_lon: i32,
  cross_dateline: bool,
}

impl DistanceScorerIntersectVisitor {
  fn new(
    result: DocIdSetBuilder,
    doc: i32,
    min_lat: i32,
    max_lat: i32,
    min_lon: i32,
    max_lon: i32,
    cross_dateline: bool,
  ) -> Self {
    Self {
      result,
      doc,
      min_lat,
      max_lat,
      min_lon,
      max_lon,
      cross_dateline,
    }
  }
}

impl IntersectVisitor for DistanceScorerIntersectVisitor {
  fn grow(&mut self, count: usize) -> Result<()> {
    self.result.grow(count)?;
    Ok(())
  }

  fn visit(&mut self, doc_id: i32) -> Result<()> {
    // Ignore documents the scorer already visited or skipped.
    if doc_id > self.doc {
      self.result.add_doc(doc_id)?;
    }
    Ok(())
  }

  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()> {
    // Rebuilding the candidate set must never move the scorer backwards.
    if doc_id <= self.doc {
      return Ok(());
    }

    let lat = NumericUtils::sortable_bytes_to_int(packed_value, 0);
    // Reject by latitude before decoding longitude.
    if lat > self.max_lat || lat < self.min_lat {
      return Ok(());
    }

    let lon = NumericUtils::sortable_bytes_to_int(packed_value, LatLonPoint::BYTES);
    // For a box crossing the dateline, the gap between the endpoints lies outside the box.
    if self.cross_dateline {
      if lon < self.min_lon && lon > self.max_lon {
        return Ok(());
      }
    } else if lon > self.max_lon || lon < self.min_lon {
      return Ok(());
    }

    self.result.add_doc(doc_id)?;
    Ok(())
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    let lat_lower_bound = NumericUtils::sortable_bytes_to_int(min_packed_value, 0);
    let lat_upper_bound = NumericUtils::sortable_bytes_to_int(max_packed_value, 0);
    if lat_lower_bound > self.max_lat || lat_upper_bound < self.min_lat {
      return Ok(Relation::CellOutsideQuery);
    }

    let mut crosses = lat_lower_bound < self.min_lat || lat_upper_bound > self.max_lat;
    let lon_lower_bound = NumericUtils::sortable_bytes_to_int(min_packed_value, LatLonPoint::BYTES);
    let lon_upper_bound = NumericUtils::sortable_bytes_to_int(max_packed_value, LatLonPoint::BYTES);
    if self.cross_dateline {
      if lon_lower_bound > self.max_lon && lon_upper_bound < self.min_lon {
        return Ok(Relation::CellOutsideQuery);
      }
      crosses |= lon_lower_bound < self.max_lon || lon_upper_bound > self.min_lon;
    } else {
      if lon_lower_bound > self.max_lon || lon_upper_bound < self.min_lon {
        return Ok(Relation::CellOutsideQuery);
      }
      crosses |= lon_lower_bound < self.min_lon || lon_upper_bound > self.max_lon;
    }

    if crosses {
      Ok(Relation::CellCrossesQuery)
    } else {
      Ok(Relation::CellInsideQuery)
    }
  }
}

pub struct DocIdSetIteratorImpl<ND> {
  it: Option<DocIdSetIteratorEnum2<EmptyDISI, OwnedDocIdSetBuilderIterator>>,
  doc_values: ND,
  doc: i32,
}
impl<ND> DocIdSetIteratorImpl<ND> {
  fn new(it: ND) -> Self {
    Self {
      // Start on DocValues to visit every document with a value. A competitive bound may later
      // supply a narrower iterator.
      it: None,
      doc_values: it,
      doc: -1,
    }
  }

  fn set_empty(&mut self) {
    self.it = Some(DocIdSetIteratorEnum2::A(EmptyDISI::new()));
  }

  fn set_builder_iterator(&mut self, it: OwnedDocIdSetBuilderIterator) {
    self.it = Some(DocIdSetIteratorEnum2::B(it));
  }
}
impl<ND> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for DocIdSetIteratorImpl<ND>
where
  ND: NumericDocValues,
{
}
impl<ND> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for DocIdSetIteratorImpl<ND> where
  ND: NumericDocValues
{
}

impl<ND> DocIdSetIterator for DocIdSetIteratorImpl<ND>
where
  ND: NumericDocValues,
{
  fn doc_id(&self) -> i32 {
    self.doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.doc = match self.it {
      Some(ref mut v) => v.next_doc()?,
      None => self.doc_values.next_doc()?,
    };
    Ok(self.doc)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.doc = match self.it {
      Some(ref mut v) => v.advance(target)?,
      None => self.doc_values.advance(target)?,
    };
    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    match self.it {
      Some(ref v) => v.cost(),
      None => self.doc_values.cost(),
    }
  }
}

pub struct NumericDocValuesImpl<T> {
  multi_doc_values: T,
  value: i64,
  origin_lat: f64,
  origin_lon: f64,
}
impl<T> NumericDocValuesImpl<T> {
  fn new(multi_doc_values: T, origin_lat: f64, origin_lon: f64) -> Self {
    Self {
      multi_doc_values,
      value: 0,
      origin_lat,
      origin_lon,
    }
  }
}

impl<T> DocValuesIterator for NumericDocValuesImpl<T>
where
  T: SortedNumericDocValues,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    if self.multi_doc_values.advance_exact(target)? {
      self.value = select_value(&mut self.multi_doc_values, self.origin_lat, self.origin_lon)?;
      Ok(true)
    } else {
      Ok(false)
    }
  }
}

impl<T> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for NumericDocValuesImpl<T>
where
  T: SortedNumericDocValues,
{
}
impl<T> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for NumericDocValuesImpl<T> where
  T: SortedNumericDocValues
{
}

impl<T> DocIdSetIterator for NumericDocValuesImpl<T>
where
  T: SortedNumericDocValues,
{
  fn doc_id(&self) -> i32 {
    self.multi_doc_values.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.multi_doc_values.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.multi_doc_values.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.multi_doc_values.cost()
  }
}

impl<T> NumericDocValues for NumericDocValuesImpl<T>
where
  T: SortedNumericDocValues,
{
  fn long_value(&mut self) -> Result<i64> {
    Ok(self.value)
  }
}
fn select_value<SN>(multi_doc_values: &mut SN, origin_lat: f64, origin_lon: f64) -> Result<i64>
where
  SN: SortedNumericDocValues,
{
  let count = multi_doc_values.doc_value_count()?;
  let mut value = multi_doc_values.next_value()?;
  if count == 1 {
    return Ok(value);
  }
  // Compare haversine sort keys to select the nearest point without evaluating asin for every
  // value.
  let mut distance = get_distance_key_from_encoded(value, origin_lat, origin_lon);
  for _ in 1..count {
    let next_value = multi_doc_values.next_value()?;
    let next_distance = get_distance_key_from_encoded(next_value, origin_lat, origin_lon);
    if next_distance < distance {
      distance = next_distance;
      value = next_value;
    }
  }
  Ok(value)
}
fn get_distance_from_encoded(encoded: i64, origin_lat: f64, origin_lon: f64) -> f64 {
  SloppyMath::haversin_meters_from_sort_key(get_distance_key_from_encoded(
    encoded, origin_lat, origin_lon,
  ))
}

fn get_distance_key_from_encoded(encoded: i64, origin_lat: f64, origin_lon: f64) -> f64 {
  let latitude_bits = (encoded >> 32) as i32;
  let longitude_bits = encoded as i32;
  let lat = GeoEncodingUtils::decode_latitude(latitude_bits);
  let lon = GeoEncodingUtils::decode_longitude(longitude_bits);
  SloppyMath::haversin_sort_key(origin_lat, origin_lon, lat, lon)
}

impl crate::core::util::accountable::Accountable for LatLonPointDistanceFeatureQuery {
  fn ram_bytes_used(&self) -> crate::core::util::error::lucene_error::Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
