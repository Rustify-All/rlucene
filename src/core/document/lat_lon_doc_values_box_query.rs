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
use crate::core::geo::geo_encoding_utils::GeoEncodingUtils;
use crate::core::geo::geo_utils::GeoUtils;
use crate::core::index::doc_values::DocValues;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::sorted_numeric_doc_values::SortedNumericDocValues;
use crate::core::search::approximation_disi::ApproximationBitSetAccess;
use crate::core::search::approximation_disi::ApproximationDISI;
use crate::core::search::constant_score_scorer::ConstantScoreScorer;
use crate::core::search::constant_score_scorer::ConstantScoreTwoPhaseScorer;
use crate::core::search::constant_score_weight::ConstantScoreWeight;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::QueryBase;
use crate::core::search::query::QueryRef;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::Result;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};

/// Matches a document if at least one latitude/longitude doc value lies
/// in the inclusive box. Lower bounds round up and upper bounds round down
/// on the encoded grid. A longitude range that crosses the dateline covers
/// the two intervals on either side of it.
#[derive(Debug, Clone)]
pub struct LatLonDocValuesBoxQuery {
  id: Identity,
  field: String,
  min_latitude: i32,
  max_latitude: i32,
  min_longitude: i32,
  max_longitude: i32,
  crosses_dateline: bool,
}

impl LatLonDocValuesBoxQuery {
  pub fn new<FName>(
    field: FName,
    min_latitude: f64,
    max_latitude: f64,
    min_longitude: f64,
    max_longitude: f64,
  ) -> Result<Self>
  where
    FName: Into<String>,
  {
    let field = field.into();
    GeoUtils::check_latitude(min_latitude)?;
    GeoUtils::check_latitude(max_latitude)?;
    GeoUtils::check_longitude(min_longitude)?;
    GeoUtils::check_longitude(max_longitude)?;

    // Determine whether the interval wraps before rounding can make its endpoints equal.
    let crosses_dateline = min_longitude > max_longitude;

    Ok(Self {
      id: Identity::new(),
      field,
      crosses_dateline,
      min_latitude: GeoEncodingUtils::encode_latitude_ceil(min_latitude)?,
      max_latitude: GeoEncodingUtils::encode_latitude(max_latitude)?,
      min_longitude: GeoEncodingUtils::encode_longitude_ceil(min_longitude)?,
      max_longitude: GeoEncodingUtils::encode_longitude(max_longitude)?,
    })
  }
}

impl PartialEq for LatLonDocValuesBoxQuery {
  fn eq(&self, other: &Self) -> bool {
    self.field == other.field
      && self.crosses_dateline == other.crosses_dateline
      && self.min_latitude == other.min_latitude
      && self.max_latitude == other.max_latitude
      && self.min_longitude == other.min_longitude
      && self.max_longitude == other.max_longitude
  }
}

impl Eq for LatLonDocValuesBoxQuery {}

impl Hash for LatLonDocValuesBoxQuery {
  fn hash<H>(&self, state: &mut H)
  where
    H: Hasher,
  {
    self.field.hash(state);
    self.crosses_dateline.hash(state);
    self.min_latitude.hash(state);
    self.max_latitude.hash(state);
    self.min_longitude.hash(state);
    self.max_longitude.hash(state);
  }
}

impl HasIdentity for LatLonDocValuesBoxQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl QueryBase for LatLonDocValuesBoxQuery {
  type Weight<IRC, SIM>
    = LatLonDocValuesBoxQueryWeight
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    let mut out = String::new();
    if self.field != field {
      out.push_str(&self.field);
      out.push(':');
    }
    out.push_str("box(minLat=");
    write!(
      out,
      "{}",
      GeoEncodingUtils::decode_latitude(self.min_latitude)
    )?;
    out.push_str(", maxLat=");
    write!(
      out,
      "{}",
      GeoEncodingUtils::decode_latitude(self.max_latitude)
    )?;
    out.push_str(", minLon=");
    write!(
      out,
      "{}",
      GeoEncodingUtils::decode_longitude(self.min_longitude)
    )?;
    out.push_str(", maxLon=");
    write!(
      out,
      "{}",
      GeoEncodingUtils::decode_longitude(self.max_longitude)
    )?;
    out.push(')');
    Ok(out)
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
    Ok(LatLonDocValuesBoxQueryWeight::new(self, *score_mode, boost))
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

pub struct LatLonDocValuesBoxQueryWeight {
  base: ConstantScoreWeight,
  parent_query: LatLonDocValuesBoxQuery,
  score_mode: ScoreMode,
}

impl LatLonDocValuesBoxQueryWeight {
  fn new(query: LatLonDocValuesBoxQuery, score_mode: ScoreMode, boost: f32) -> Self {
    let parent_query = query;
    Self {
      base: ConstantScoreWeight::new(boost),
      parent_query,
      score_mode,
    }
  }
}

impl<IRC> SegmentCacheable<IRC> for LatLonDocValuesBoxQueryWeight
where
  IRC: IndexReaderContext + 'static,
{
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    let query = &self.parent_query;
    let field = [query.field.as_str()];
    DocValues::is_cacheable(ctx, field)
  }
}

impl<IRC, SIM> Weight<IRC, SIM> for LatLonDocValuesBoxQueryWeight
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
    self
      .base
      .explain(scorer, doc, self.parent_query.to_string("")?)
  }

  fn get_query(&self) -> QueryRef<'_> {
    QueryRef::LatLonDocValuesBox(&self.parent_query)
  }

  type ScorerSupplier = DefaultScorerSupplier<
    ConstantScoreTwoPhaseScorer<
      LatLonDocValuesBoxTwoPhaseIterator<
        <IRCLeafReader<IRC> as LeafReader>::SortedNumericDocValues,
      >,
    >,
  >;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let query = &self.parent_query;
    match context
      .reader()
      .get_sorted_numeric_doc_values(&query.field)?
    {
      Some(values) => {
        let iterator = LatLonDocValuesBoxTwoPhaseIterator::new(values, query);
        let scorer = ConstantScoreScorer::from_tpi(self.base.score(), self.score_mode, iterator);
        Ok(Some(DefaultScorerSupplier::new(scorer)))
      },
      None => Ok(None),
    }
  }
}

pub struct LatLonDocValuesBoxTwoPhaseIterator<S> {
  values: S,
  min_latitude: i32,
  max_latitude: i32,
  min_longitude: i32,
  max_longitude: i32,
  crosses_dateline: bool,
}

impl<S> LatLonDocValuesBoxTwoPhaseIterator<S> {
  fn new(values: S, query: &LatLonDocValuesBoxQuery) -> Self {
    Self {
      values,
      min_latitude: query.min_latitude,
      max_latitude: query.max_latitude,
      min_longitude: query.min_longitude,
      max_longitude: query.max_longitude,
      crosses_dateline: query.crosses_dateline,
    }
  }
}

impl<S> ApproximationDISI for LatLonDocValuesBoxTwoPhaseIterator<S>
where
  S: SortedNumericDocValues,
{
  fn approx_doc_id(&self) -> i32 {
    self.values.doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.values.next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.values.advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.values.slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.values.cost()
  }
}

impl<S> ApproximationBitSetAccess for LatLonDocValuesBoxTwoPhaseIterator<S>
where
  S: SortedNumericDocValues,
{
  fn approx_is_bit_iter(&self) -> bool {
    self.values.is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.values.get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.values.set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.values.bit_set_length()
  }
}

impl<S> TwoPhaseIterator for LatLonDocValuesBoxTwoPhaseIterator<S>
where
  S: SortedNumericDocValues,
{
  fn matches(&mut self) -> Result<bool> {
    let count = self.values.doc_value_count()?;
    for _ in 0..count {
      let value = self.values.next_value()? as u64;
      let lat = (value >> 32) as i32;
      // Reject by latitude before unpacking the longitude.
      if lat < self.min_latitude || lat > self.max_latitude {
        continue;
      }

      let lon = value as u32 as i32;
      // A wrapped box excludes only the gap between its two longitude intervals.
      if self.crosses_dateline {
        if lon > self.max_longitude && lon < self.min_longitude {
          continue;
        }
      } else if lon < self.min_longitude || lon > self.max_longitude {
        continue;
      }

      return Ok(true);
    }

    Ok(false)
  }

  fn match_cost(&self) -> f32 {
    // Two latitude checks, the dateline branch and two longitude checks.
    5.0
  }
}

impl crate::core::util::accountable::Accountable for LatLonDocValuesBoxQuery {
  fn ram_bytes_used(&self) -> crate::core::util::error::lucene_error::Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
