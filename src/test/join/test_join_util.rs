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
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IRCNDV, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions,
};
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::explanation::Explanation;
use crate::core::search::field_exists_query::{FieldExistsQuery, FieldExistsWeight};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase, QueryRef, QueryWeightSsScorer};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::core::util::sparse_fixed_bit_set::SparseFixedBitSet;
use std::hash::{Hash, Hasher};

#[allow(dead_code)] // for quick search
struct TestJoinUtil;

// FunctionQuery would be helpful, but join module doesn't depend on queries module.
pub(crate) fn numeric_doc_values_score_query(field: &str) -> Query {
  NumericDocValuesScoreQuery {
    field_query: FieldExistsQuery::new(field),
    id: Identity::new(),
  }
  .into()
}

#[derive(Clone, Debug)]
pub struct NumericDocValuesScoreQuery {
  field_query: FieldExistsQuery,
  id: Identity,
}

impl QueryBase for NumericDocValuesScoreQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> = NumericDocValuesScoreWeight;

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let field_weight =
      self
        .field_query
        .clone()
        .create_weight(searcher, &ScoreMode::CompleteNoScores, boost)?;
    Ok(NumericDocValuesScoreWeight {
      query: self,
      field_weight,
    })
  }

  fn visit<QV: QueryVisitor>(&self, _visitor: &mut QV) -> Result<()> {
    Ok(())
  }

  fn to_string(&self, field: &str) -> Result<String> {
    self.field_query.to_string(field)
  }
}

impl PartialEq for NumericDocValuesScoreQuery {
  fn eq(&self, other: &Self) -> bool {
    self.id == other.id
  }
}

impl Eq for NumericDocValuesScoreQuery {}

impl Hash for NumericDocValuesScoreQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.id.hash(state);
  }
}

impl HasIdentity for NumericDocValuesScoreQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for NumericDocValuesScoreQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

pub struct NumericDocValuesScoreWeight {
  query: NumericDocValuesScoreQuery,
  field_weight: FieldExistsWeight,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for NumericDocValuesScoreWeight
{
  fn explain(
    &self,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _doc: i32,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation> {
    // The fixture returns null in Java. Weight requires a non-null Explanation.
    Err(LuceneError::unsupported_operation(
      "No explanation for this test query",
    ))
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }

  type ScorerSupplier =
    DefaultScorerSupplier<NumericDocValuesScoreScorer<QueryWeightSsScorer<IRC, SIM>, IRCNDV<IRC>>>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let Some(field_scorer) = self.field_weight.scorer(context, searcher)? else {
      return Ok(None);
    };
    let price = context
      .reader()
      .get_numeric_doc_values(self.query.field_query.get_field())?
      .ok_or_else(|| LuceneError::illegal_state("Expected numeric doc values"))?;
    let scorer = NumericDocValuesScoreScorer {
      inner: field_scorer,
      price,
    };
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for NumericDocValuesScoreWeight {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}

pub struct NumericDocValuesScoreScorer<S, N> {
  inner: S,
  price: N,
}

impl<S: Scorer, N: NumericDocValues> Scorable for NumericDocValuesScoreScorer<S, N> {
  type Child<'a>
    = DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    assert_eq!(
      self.inner.scoring_doc_id()?,
      self.price.advance(self.inner.scoring_doc_id()?)?
    );
    Ok(self.price.long_value()? as f32)
  }

  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}

impl<S, N> FixedScore for NumericDocValuesScoreScorer<S, N> {}

impl<S: Scorer, N: NumericDocValues> Scorer for NumericDocValuesScoreScorer<S, N> {
  fn get_max_score(&mut self, _up_to: i32) -> Result<f32> {
    Ok(f32::INFINITY)
  }

  fn scoring_doc_id(&mut self) -> Result<i32> {
    self.inner.scoring_doc_id()
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    self.inner.has_two_phase_iterator()
  }
}

impl<S: DocIdSetIterator, N> DocIdSetIterator for NumericDocValuesScoreScorer<S, N> {
  fn doc_id(&self) -> i32 {
    self.inner.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.inner.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.inner.advance(target)
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.slow_advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.inner.cost()
  }
}

impl<S: DocIdSetIterator, N> DocIdSetIteratorExtensions for NumericDocValuesScoreScorer<S, N> {
  fn or_into_bit_set(&mut self, up_to: i32, words: &mut [u64]) -> Result<Option<i32>> {
    self.inner.or_into_bit_set(up_to, words)
  }

  fn get_fixed_bit_set(&self) -> Option<&FixedBitSet> {
    self.inner.get_fixed_bit_set()
  }

  fn get_sparse_fixed_bit_set(&self) -> Option<&SparseFixedBitSet> {
    self.inner.get_sparse_fixed_bit_set()
  }

  fn get_doc_base_fixed_bit_set(&self) -> Option<(usize, &FixedBitSet)> {
    self.inner.get_doc_base_fixed_bit_set()
  }
}

impl<S: DocIdSetIterator, N> BitSetIteratorAccess for NumericDocValuesScoreScorer<S, N> {
  fn is_bit_iter(&self) -> bool {
    self.inner.is_bit_iter()
  }

  fn get(&self, index: usize) -> Result<bool> {
    self.inner.get(index)
  }

  fn set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.inner.set_doc_id(doc)
  }

  fn bit_set_length(&self) -> Result<usize> {
    self.inner.bit_set_length()
  }
}

impl<S: TwoPhaseIterator, N> ApproximationDISI for NumericDocValuesScoreScorer<S, N> {
  fn approx_doc_id(&self) -> i32 {
    self.inner.approx_doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.inner.approx_next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.approx_advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.approx_slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.inner.approx_cost()
  }
}

impl<S: TwoPhaseIterator, N> ApproximationBitSetAccess for NumericDocValuesScoreScorer<S, N> {
  fn approx_is_bit_iter(&self) -> bool {
    self.inner.approx_is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.inner.approx_get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.inner.approx_set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.inner.approx_bit_set_length()
  }
}

impl<S: TwoPhaseIterator, N> TwoPhaseIterator for NumericDocValuesScoreScorer<S, N> {
  fn matches(&mut self) -> Result<bool> {
    self.inner.matches()
  }

  fn match_cost(&self) -> f32 {
    self.inner.match_cost()
  }
}
