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
use crate::core::document::double_point::DoublePoint;
use crate::core::document::float_point::FloatPoint;
use crate::core::document::int_point::IntPoint;
use crate::core::document::long_point::LongPoint;
use crate::core::index::BytesRef;
use crate::core::index::bytes_ref_builder::BytesRefBuilder;
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::point_values::{IntersectVisitor, MAX_NUM_BYTES, PointValues, Relation};
use crate::core::index::prefix_coded_terms::{
  PrefixCodedTerms, PrefixCodedTermsBuilder, TermIteratorRef,
};
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions,
};
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::point_in_set_query::PointInSetBase;
use crate::core::search::query::{Query, QueryBase, QueryRef};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode as SearchScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort_field::SortFieldType;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bit_set_iterator::BitSetIterator;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::number::format_java_float;
use crate::core::util::ram_usage_estimator::size_of_string;
use crate::join::ScoreMode;
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::fmt::{self, Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// A TermsIncludingScoreQuery variant for point values.
#[derive(Clone)]
pub struct PointInSetIncludingScoreQuery {
  score_mode: ScoreMode,
  original_query: Box<Query>,
  multiple_values_per_document: bool,
  sorted_packed_points: Arc<PrefixCodedTerms>,
  sorted_packed_points_hash_code: u64,
  field: String,
  bytes_per_dim: usize,
  aggregated_join_scores: Arc<Vec<f32>>,
  ram_bytes_used: i64,
  numeric_type: SortFieldType,
  id: Identity,
}

impl PointInSetIncludingScoreQuery {
  const BASE_RAM_BYTES: i64 = size_of::<Self>() as i64;

  fn point_to_string(value: &[u8], numeric_type: SortFieldType) -> String {
    match numeric_type {
      SortFieldType::Int => IntPoint::decode_dimension(value, 0).to_string(),
      SortFieldType::Long => LongPoint::decode_dimension(value, 0).to_string(),
      SortFieldType::Float => format_java_float(FloatPoint::decode_dimension(value, 0)),
      SortFieldType::Double => format_java_float(DoublePoint::decode_dimension(value, 0)),
      _ => "unsupported".to_owned(),
    }
  }
}

pub(super) type ScoredPoint<'a> = (&'a BytesRef<Vec<u8>>, f32);

pub(super) trait Stream: BytesRefIterator {
  fn next_with_score(&mut self) -> Result<Option<ScoredPoint<'_>>>;
}

impl PointInSetIncludingScoreQuery {
  pub(super) fn new<S: Stream>(
    score_mode: ScoreMode,
    original_query: Query,
    multiple_values_per_document: bool,
    field: &str,
    bytes_per_dim: usize,
    mut packed_points: S,
    numeric_type: SortFieldType,
  ) -> Result<Self> {
    let field = field.to_owned();
    if !(1..=MAX_NUM_BYTES).contains(&bytes_per_dim) {
      return Err(LuceneError::illegal_argument(format!(
        "bytesPerDim must be > 0 and <= {MAX_NUM_BYTES}; got {bytes_per_dim}"
      )));
    }

    let mut aggregated_join_scores = Vec::new();
    let mut builder = PrefixCodedTermsBuilder::new();
    let mut previous: Option<BytesRefBuilder<Vec<u8>>> = None;
    while let Some((current, score)) = packed_points.next_with_score()? {
      if current.length != bytes_per_dim {
        return Err(LuceneError::illegal_argument(format!(
          "packed point length should be {bytes_per_dim} but got {}; field=\"{field}\"bytesPerDim={bytes_per_dim}",
          current.length
        )));
      }
      let previous = match &mut previous {
        None => previous.insert(BytesRefBuilder::new()),
        Some(previous) => {
          let cmp = previous.bytes().compare_to(current);
          if cmp.is_eq() {
            return Err(LuceneError::illegal_argument(format!(
              "unexpected duplicated value: {current}"
            )));
          } else if cmp.is_ge() {
            // Formatting the previous BytesRefBuilder calls its unsupported hashCode()
            // before the out-of-order IllegalArgumentException can be constructed.
            return Err(LuceneError::unsupported_operation(""));
          }
          previous
        },
      };
      builder.add(field.as_str(), current)?;
      aggregated_join_scores.push(score);
      previous.copy_bytes_from_ref(current)?;
    }
    let sorted_packed_points = builder.finish();
    let mut hasher = DefaultHasher::new();
    sorted_packed_points.hash(&mut hasher);
    let sorted_packed_points_hash_code = hasher.finish();

    let ram_bytes_used = Self::BASE_RAM_BYTES
      .saturating_add(size_of_string(&field))
      .saturating_add(original_query.ram_bytes_used()?)
      .saturating_add(sorted_packed_points.ram_bytes_used()?);
    Ok(Self {
      score_mode,
      original_query: Box::new(original_query),
      multiple_values_per_document,
      sorted_packed_points: Arc::new(sorted_packed_points),
      sorted_packed_points_hash_code,
      field,
      bytes_per_dim,
      aggregated_join_scores: Arc::new(aggregated_join_scores),
      ram_bytes_used,
      numeric_type,
      id: Identity::new(),
    })
  }
}

impl QueryBase for PointInSetIncludingScoreQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> = PointInSetIncludingScoreWeight;

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    if visitor.accept_field(&self.field) {
      visitor.visit_leaf(self.into())?;
    }
    Ok(())
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &SearchScoreMode,
    _boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(PointInSetIncludingScoreWeight { query: self })
  }

  fn to_string(&self, field: &str) -> Result<String> {
    self.to_string(field)
  }
}

pub struct PointInSetIncludingScoreWeight {
  query: PointInSetIncludingScoreQuery,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for PointInSetIncludingScoreWeight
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
    if let Some(mut scorer) = self.scorer(context, searcher)? {
      let target = scorer.advance(doc)?;
      if doc == target {
        return Ok(Explanation::match_no_details(scorer.score()?, "A match"));
      }
    }
    Ok(Explanation::no_match_no_details("Not a match"))
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }

  type ScorerSupplier = DefaultScorerSupplier<PointInSetIncludingScoreScorer>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let query = &self.query;
    let reader = context.reader();
    let field_infos = reader.get_field_infos()?;
    let Some(field_info) = field_infos.field_info_by_name(&query.field)? else {
      return Ok(None);
    };
    if field_info.get_point_dimension_count() != 1 {
      return Err(LuceneError::illegal_argument(format!(
        "field=\"{}\" was indexed with numDims={} but this query has numDims=1",
        query.field,
        field_info.get_point_dimension_count()
      )));
    }
    if field_info.get_point_num_bytes() != query.bytes_per_dim {
      return Err(LuceneError::illegal_argument(format!(
        "field=\"{}\" was indexed with bytesPerDim={} but this query has bytesPerDim={}",
        query.field,
        field_info.get_point_num_bytes(),
        query.bytes_per_dim
      )));
    }
    let Some(values) = reader.get_point_values(&query.field)? else {
      return Ok(None);
    };

    let mut result = FixedBitSet::new(reader.max_doc()? as usize);
    let mut scores = vec![0.0; reader.max_doc()? as usize];
    if query.multiple_values_per_document {
      values.intersect(&mut MergePointVisitor::<true>::new(
        query,
        &mut result,
        &mut scores,
      )?)?;
    } else {
      values.intersect(&mut MergePointVisitor::<false>::new(
        query,
        &mut result,
        &mut scores,
      )?)?;
    }
    let scorer = PointInSetIncludingScoreScorer {
      disi: BitSetIterator::new(result, 10)?,
      scores,
    };
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }
}

pub struct PointInSetIncludingScoreScorer {
  disi: BitSetIterator<FixedBitSet>,
  scores: Vec<f32>,
}

impl Scorable for PointInSetIncludingScoreScorer {
  type Child<'a> = DummyScorable;

  fn score(&mut self) -> Result<f32> {
    Ok(self.scores[self.doc_id() as usize])
  }

  fn cost(&self) -> Result<i64> {
    self.disi.cost()
  }
}

impl FixedScore for PointInSetIncludingScoreScorer {}

impl Scorer for PointInSetIncludingScoreScorer {
  fn get_max_score(&mut self, _up_to: i32) -> Result<f32> {
    Ok(f32::INFINITY)
  }

  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.doc_id())
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    TwoPhaseState::No
  }
}

impl DocIdSetIterator for PointInSetIncludingScoreScorer {
  fn doc_id(&self) -> i32 {
    self.disi.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.disi.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.disi.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.disi.cost()
  }
}

impl DocIdSetIteratorExtensions for PointInSetIncludingScoreScorer {
  fn get_fixed_bit_set(&self) -> Option<&FixedBitSet> {
    self.disi.get_fixed_bit_set()
  }
}

impl BitSetIteratorAccess for PointInSetIncludingScoreScorer {
  fn is_bit_iter(&self) -> bool {
    self.disi.is_bit_iter()
  }

  fn get(&self, index: usize) -> Result<bool> {
    self.disi.get(index)
  }

  fn set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.disi.set_doc_id(doc);
    Ok(())
  }

  fn bit_set_length(&self) -> Result<usize> {
    self.disi.bit_set_length()
  }
}

impl ApproximationDISI for PointInSetIncludingScoreScorer {
  fn approx_doc_id(&self) -> i32 {
    self.doc_id()
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    self.next_doc()
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.advance(target)
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.slow_advance(target)
  }
  fn approx_cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}

impl ApproximationBitSetAccess for PointInSetIncludingScoreScorer {
  fn approx_is_bit_iter(&self) -> bool {
    self.is_bit_iter()
  }
  fn approx_get(&self, index: usize) -> Result<bool> {
    self.get(index)
  }
  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.set_doc_id(doc)
  }
  fn approx_bit_set_length(&self) -> Result<usize> {
    self.bit_set_length()
  }
}

impl TwoPhaseIterator for PointInSetIncludingScoreScorer {
  fn matches(&mut self) -> Result<bool> {
    Ok(true)
  }
  fn match_cost(&self) -> f32 {
    0.0
  }
}

impl<IRC: IndexReaderContext + 'static> SegmentCacheable<IRC> for PointInSetIncludingScoreWeight {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}

struct MergePointVisitor<'a, const MULTIPLE_VALUES_PER_DOCUMENT: bool> {
  result: &'a mut FixedBitSet,
  scores: &'a mut [f32],
  // compare takes a shared reference but advances both iterators.
  points: RefCell<QueryPoints<'a>>,
  bytes_per_dim: usize,
}

struct QueryPoints<'a> {
  iterator: TermIteratorRef<'a>,
  score_iterator: std::slice::Iter<'a, f32>,
  has_next_query_point: bool,
  next_score: f32,
}

impl QueryPoints<'_> {
  fn advance(&mut self) -> Result<()> {
    self.has_next_query_point = self.iterator.set_next()?;
    if let Some(&score) = self.score_iterator.next() {
      self.next_score = score;
    }
    Ok(())
  }
}

impl<'a, const MULTIPLE_VALUES_PER_DOCUMENT: bool>
  MergePointVisitor<'a, MULTIPLE_VALUES_PER_DOCUMENT>
{
  fn new(
    query: &'a PointInSetIncludingScoreQuery,
    result: &'a mut FixedBitSet,
    scores: &'a mut [f32],
  ) -> Result<Self> {
    let mut points = QueryPoints {
      iterator: query.sorted_packed_points.iterator()?,
      score_iterator: query.aggregated_join_scores.iter(),
      has_next_query_point: false,
      next_score: 0.0,
    };
    points.advance()?;
    Ok(Self {
      result,
      scores,
      points: RefCell::new(points),
      bytes_per_dim: query.bytes_per_dim,
    })
  }
}

impl<const MULTIPLE_VALUES_PER_DOCUMENT: bool> IntersectVisitor
  for MergePointVisitor<'_, MULTIPLE_VALUES_PER_DOCUMENT>
{
  fn visit(&mut self, _doc_id: i32) -> Result<()> {
    Err(LuceneError::illegal_state(
      "shouldn't get here, since CELL_INSIDE_QUERY isn't emitted",
    ))
  }

  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()> {
    let scratch = &packed_value[..self.bytes_per_dim];
    let points = self.points.get_mut();
    while points.has_next_query_point {
      let cmp = points.iterator.builder.bytes().as_byte_slice().cmp(scratch);
      if cmp.is_eq() {
        // Query point equals index point, so collect and return.
        if MULTIPLE_VALUES_PER_DOCUMENT {
          if !self.result.get_and_set(doc_id as usize)? {
            self.scores[doc_id as usize] = points.next_score;
          }
        } else {
          self.result.set(doc_id as usize)?;
          self.scores[doc_id as usize] = points.next_score;
        }
        break;
      } else if cmp.is_lt() {
        // Query point is before index point, so we move to next query point.
        points.advance()?;
      } else {
        // Query point is after index point, so we don't collect and we return.
        break;
      }
    }
    Ok(())
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    let mut points = self.points.borrow_mut();
    while points.has_next_query_point {
      let scratch = &min_packed_value[..self.bytes_per_dim];
      let cmp_min = points.iterator.builder.bytes().as_byte_slice().cmp(scratch);
      if cmp_min.is_lt() {
        // Query point is before the start of this cell.
        points.advance()?;
        continue;
      }
      let scratch = &max_packed_value[..self.bytes_per_dim];
      let cmp_max = points.iterator.builder.bytes().as_byte_slice().cmp(scratch);
      if cmp_max.is_gt() {
        // Query point is after the end of this cell.
        return Ok(Relation::CellOutsideQuery);
      }
      return Ok(Relation::CellCrossesQuery);
    }

    // We exhausted all points in the query.
    Ok(Relation::CellOutsideQuery)
  }
}

impl Hash for PointInSetIncludingScoreQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    std::any::type_name::<Self>().hash(state);
    self.score_mode.hash(state);
    self.field.hash(state);
    self.original_query.hash(state);
    self.sorted_packed_points_hash_code.hash(state);
    self.bytes_per_dim.hash(state);
  }
}

impl PartialEq for PointInSetIncludingScoreQuery {
  fn eq(&self, other: &Self) -> bool {
    self.equals_to(other)
  }
}

impl Eq for PointInSetIncludingScoreQuery {}

impl PointInSetIncludingScoreQuery {
  fn equals_to(&self, other: &Self) -> bool {
    other.score_mode == self.score_mode
      && other.field == self.field
      && other.original_query == self.original_query
      && other.bytes_per_dim == self.bytes_per_dim
      && other.sorted_packed_points_hash_code == self.sorted_packed_points_hash_code
      && other.sorted_packed_points == self.sorted_packed_points
  }

  pub fn to_string(&self, field: &str) -> Result<String> {
    let mut sb = String::new();
    if self.field != field {
      sb.push_str(&self.field);
      sb.push(':');
    }
    sb.push('{');
    let mut iterator = self.sorted_packed_points.iterator()?;
    let mut first = true;
    while let Some(point) = iterator.next()? {
      if !first {
        sb.push(' ');
      }
      first = false;
      sb.push_str(&Self::point_to_string(
        point.as_byte_slice(),
        self.numeric_type,
      ));
    }
    sb.push('}');
    Ok(sb)
  }
}

impl Accountable for PointInSetIncludingScoreQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(self.ram_bytes_used)
  }
}

impl HasIdentity for PointInSetIncludingScoreQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Debug for PointInSetIncludingScoreQuery {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.to_string("").map_err(|_| fmt::Error)?)
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NumericPointInSetQuery(pub(crate) SortFieldType);

impl PointInSetBase for NumericPointInSetQuery {
  fn to_string(&self, value: &[u8]) -> Result<String> {
    Ok(PointInSetIncludingScoreQuery::point_to_string(
      value, self.0,
    ))
  }
}
