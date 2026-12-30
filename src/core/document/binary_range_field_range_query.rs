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
use crate::core::document::binary_range_doc_values::BinaryRangeDocValues;
use crate::core::document::range_field_query::QueryType;
use crate::core::index::binary_doc_values::BinaryDocValues;
use crate::core::index::doc_values::{Binary, DocValues};
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::approximation_disi::ApproximationBitSetAccess;
use crate::core::search::approximation_disi::ApproximationDISI;
use crate::core::search::constant_score_scorer::ConstantScoreScorer;
use crate::core::search::constant_score_scorer::ConstantScoreTwoPhaseScorer;
use crate::core::search::constant_score_weight::ConstantScoreWeight;
use crate::core::search::doc_id_set_iterator::{BitSetIteratorAccess, DocIdSetIterator};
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
use crate::core::util::array_util::{ArrayUtil, ByteArrayComparatorEnum};
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::fmt::Debug;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Shares the packed query bounds and unsigned byte comparator across
/// binary range queries. This path supports only [`QueryType::Intersects`].
#[derive(Clone)]
pub struct BinaryRangeFieldRangeQuery {
  pub(crate) field: Arc<str>,
  query_packed_value: Arc<[u8]>,
  num_bytes_per_dimension: usize,
  comparator: ByteArrayComparatorEnum,
  pub(crate) num_dims: usize,
  query_type: QueryType,
  id: Identity,
}

impl BinaryRangeFieldRangeQuery {
  pub(crate) fn new(
    field: String,
    query_packed_value: Vec<u8>,
    num_bytes_per_dimension: usize,
    num_dims: usize,
    query_type: QueryType,
  ) -> Result<Self> {
    let comparator = ArrayUtil::get_unsigned_comparator(num_bytes_per_dimension);
    if query_type != QueryType::Intersects {
      return Err(LuceneError::unsupported_operation(
        "INTERSECTS is the only query type supported for this field type right now",
      ));
    }
    Ok(Self {
      field: field.into(),
      query_packed_value: query_packed_value.into(),
      num_bytes_per_dimension,
      comparator,
      num_dims,
      query_type,
      id: Identity::new(),
    })
  }
}

impl Debug for BinaryRangeFieldRangeQuery {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("BinaryRangeFieldRangeQuery")
      .field("field", &self.field)
      .finish()
  }
}

impl PartialEq for BinaryRangeFieldRangeQuery {
  fn eq(&self, other: &Self) -> bool {
    self.field == other.field && self.query_packed_value == other.query_packed_value
  }
}

impl Eq for BinaryRangeFieldRangeQuery {}

impl Hash for BinaryRangeFieldRangeQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.field.hash(state);
    self.query_packed_value.hash(state);
  }
}

impl HasIdentity for BinaryRangeFieldRangeQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl BinaryRangeFieldRangeQuery {
  pub(crate) fn visit<QV: QueryVisitor>(
    &self,
    visitor: &mut QV,
    query: QueryRef<'_>,
  ) -> Result<()> {
    if visitor.accept_field(&self.field) {
      visitor.visit_leaf(query)?;
    }
    Ok(())
  }

  fn get_values<LR: LeafReader>(
    &self,
    reader: &LR,
  ) -> Result<Option<BinaryRangeDocValues<Binary<LR>>>> {
    if reader
      .get_field_infos()?
      .field_info_by_name(&self.field)?
      .is_none()
    {
      // No field in this segment, so we can skip creating a scorer.
      return Ok(None);
    }
    Ok(Some(BinaryRangeDocValues::new(
      DocValues::get_binary(reader, &self.field)?,
      self.num_dims,
      self.num_bytes_per_dimension,
    )))
  }

  pub(crate) fn create_weight<Q: BinaryRangeFieldRangeQueryBase>(
    query: Q,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> BinaryRangeFieldRangeWeight<Q> {
    BinaryRangeFieldRangeWeight {
      base: ConstantScoreWeight::new(boost),
      parent_query: query,
      score_mode: *score_mode,
    }
  }
}

pub(crate) trait BinaryRangeFieldRangeQueryBase {
  fn binary_range_query(&self) -> &BinaryRangeFieldRangeQuery;
}

pub struct BinaryRangeFieldRangeWeight<Q> {
  base: ConstantScoreWeight,
  parent_query: Q,
  score_mode: ScoreMode,
}

impl<Q, IRC> SegmentCacheable<IRC> for BinaryRangeFieldRangeWeight<Q>
where
  Q: BinaryRangeFieldRangeQueryBase,
  IRC: IndexReaderContext + 'static,
{
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    DocValues::is_cacheable(ctx, [self.parent_query.binary_range_query().field.as_ref()])
  }
}

impl<Q, IRC, SIM> Weight<IRC, SIM> for BinaryRangeFieldRangeWeight<Q>
where
  Q: QueryBase + BinaryRangeFieldRangeQueryBase,
  for<'a> QueryRef<'a>: From<&'a Q>,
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
    (&self.parent_query).into()
  }

  type ScorerSupplier = DefaultScorerSupplier<
    ConstantScoreTwoPhaseScorer<BinaryRangeFieldRangeTPI<Binary<IRCLeafReader<IRC>>>>,
  >;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let query = self.parent_query.binary_range_query();
    let Some(values) = query.get_values(context.reader())? else {
      return Ok(None);
    };
    let tpi = BinaryRangeFieldRangeTPI::new(values, query);
    let scorer = ConstantScoreScorer::from_tpi(self.base.score(), self.score_mode, tpi);
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }
}

/// Uses documents with a binary value as candidate matches. The second
/// phase compares the candidate's packed bounds to the query bounds with
/// [`QueryType::matches`] across all dimensions.
pub struct BinaryRangeFieldRangeTPI<T> {
  values: BinaryRangeDocValues<T>,
  query_packed_value: Arc<[u8]>,
  num_dims: usize,
  num_bytes_per_dimension: usize,
  query_type: QueryType,
  comparator: ByteArrayComparatorEnum,
}

impl<T> BinaryRangeFieldRangeTPI<T> {
  fn new(values: BinaryRangeDocValues<T>, query: &BinaryRangeFieldRangeQuery) -> Self {
    Self {
      values,
      query_packed_value: query.query_packed_value.clone(),
      num_dims: query.num_dims,
      num_bytes_per_dimension: query.num_bytes_per_dimension,
      query_type: query.query_type,
      comparator: query.comparator.clone(),
    }
  }
}

impl<T> ApproximationDISI for BinaryRangeFieldRangeTPI<T>
where
  T: BinaryDocValues,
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

impl<T> ApproximationBitSetAccess for BinaryRangeFieldRangeTPI<T>
where
  T: BinaryDocValues,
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

impl<T> TwoPhaseIterator for BinaryRangeFieldRangeTPI<T>
where
  T: BinaryDocValues,
{
  fn matches(&mut self) -> Result<bool> {
    let packed_value = self.values.get_packed_value();
    self.query_type.matches(
      &self.query_packed_value,
      packed_value,
      self.num_dims,
      self.num_bytes_per_dimension,
      &self.comparator,
    )
  }

  fn match_cost(&self) -> f32 {
    self.query_packed_value.len() as f32
  }
}
