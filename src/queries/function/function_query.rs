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
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::{
  AllDISI, BitSetIteratorAccess, DocIdSetIteratorExtensions,
};
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{QueryBase, QueryRef, QueryWeightSs};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::FixedScore;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::queries::function::function_values::FunctionValues;
use crate::queries::function::value_source::{ValueSource, ValueSourceEnum, dispatch_value_source};
use std::fmt::{self, Debug, Formatter};
use std::hash::{Hash, Hasher};

/// Scores each document using a [`ValueSource`], often a function of a field value.
///
/// See also [`ValueSourceScorer`](super::value_source_scorer::ValueSourceScorer).
///
/// This API is experimental.
#[derive(Clone)]
pub struct FunctionQuery {
  func: ValueSourceEnum,
  id: Identity,
}
impl FunctionQuery {
  /// Creates a query using `func` as its scoring function.
  pub fn new<S: Into<ValueSourceEnum>>(func: S) -> Self {
    Self {
      func: func.into(),
      id: Identity::new(),
    }
  }
  /// Returns the value source used for scoring.
  pub fn get_value_source(&self) -> &ValueSourceEnum {
    &self.func
  }
}

/// Creates scorers for [`FunctionQuery`].
///
/// This API is for internal use.
pub struct FunctionWeight {
  query: FunctionQuery,
  boost: f32,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM> for FunctionWeight {
  type ScorerSupplier = QueryWeightSs<IRC, SIM>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let supplier = dispatch_value_source!(scorer, &self.query.func, |func| {
      let scorer = AllScorer::new(searcher, context, func, self.boost)?;
      #[cfg(test)]
      let scorer = crate::core::search::query::QueryWeightSsScorer::<IRC, SIM>::for_test(scorer);
      DefaultScorerSupplier::new(scorer).into()
    });
    Ok(Some(supplier))
  }

  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    dispatch_value_source!(scorer, &self.query.func, |func| {
      let mut scorer = AllScorer::new(searcher, context, func, self.boost)?;
      scorer.explain(doc, &self.query.func)
    })
  }
  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for FunctionWeight {
  fn is_cacheable(&self, _context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}

/// Scores all documents, applying the function to each document.
///
/// This API is for internal use.
pub struct AllScorer<V> {
  boost: f32,
  iterator: AllDISI,
  vals: V,
}

impl<V> DocIdSetIterator for AllScorer<V> {
  fn doc_id(&self) -> i32 {
    self.iterator.doc_id()
  }
  fn next_doc(&mut self) -> Result<i32> {
    self.iterator.next_doc()
  }
  fn advance(&mut self, target: i32) -> Result<i32> {
    self.iterator.advance(target)
  }
  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&self.iterator)
  }
}
impl<V> DocIdSetIteratorExtensions for AllScorer<V> {}
impl<V> BitSetIteratorAccess for AllScorer<V> {}
impl<V> FixedScore for AllScorer<V> {}
impl<V: FunctionValues> Scorable for AllScorer<V> {
  type Child<'a>
    = DummyScorable
  where
    Self: 'a;
  fn score(&mut self) -> Result<f32> {
    let val = self.vals.float_val(self.iterator.doc_id())?;
    // This also rejects NaN because ordering comparisons with NaN are false.
    Ok(if val >= 0.0 { self.boost * val } else { 0.0 })
  }
  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}
impl<V: FunctionValues> Scorer for AllScorer<V> {
  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.doc_id())
  }
  fn get_max_score(&mut self, _up_to: i32) -> Result<f32> {
    Ok(f32::INFINITY)
  }
  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    TwoPhaseState::No
  }
}

impl<V: FunctionValues> AllScorer<V> {
  fn new<
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    S: ValueSource<Values<IRC::LeafReader> = V>,
  >(
    searcher: &IndexSearcher<IRC, SIM>,
    context: &LeafReaderContext<IRC::LeafReader>,
    func: &S,
    boost: f32,
  ) -> Result<Self> {
    Ok(Self {
      boost,
      iterator: AllDISI::new(context.reader().max_doc()?),
      vals: func.get_values(searcher, context)?,
    })
  }

  fn explain(&mut self, doc: i32, func: &ValueSourceEnum) -> Result<Explanation> {
    let mut expl = self.vals.explain(doc)?;
    let value = expl
      .get_value()
      .to_f32()
      .ok_or_else(|| LuceneError::illegal_state("non-numeric score explanation"))?;
    if value < 0.0 {
      expl = Explanation::match_(
        0,
        "truncated score, max of:",
        [Explanation::match_no_details(0.0f32, "minimum score"), expl],
      );
    } else if value.is_nan() {
      expl = Explanation::match_(
        0,
        "score, computed as (score == NaN ? 0 : score) since NaN is an illegal score from:",
        [expl],
      );
    }
    Ok(Explanation::match_(
      self.boost
        * expl
          .get_value()
          .to_f32()
          .ok_or_else(|| LuceneError::illegal_state("non-numeric score explanation"))?,
      format!("FunctionQuery({func}), product of:"),
      [
        self.vals.explain(doc)?,
        Explanation::match_no_details(self.boost, "boost"),
      ],
    ))
  }
}
impl<V> TwoPhaseIterator for AllScorer<V> {
  fn matches(&mut self) -> Result<bool> {
    Ok(true)
  }
  fn match_cost(&self) -> f32 {
    0.0
  }
}
impl<V> ApproximationDISI for AllScorer<V> {
  fn approx_doc_id(&self) -> i32 {
    self.iterator.doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.iterator.next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.iterator.advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.iterator.slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.iterator.cost()
  }
}

impl<V> ApproximationBitSetAccess for AllScorer<V> {
  fn approx_is_bit_iter(&self) -> bool {
    self.iterator.is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.iterator.get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.iterator.set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.iterator.bit_set_length()
  }
}

impl QueryBase for FunctionQuery {
  type Weight<IRC, SIM>
    = FunctionWeight
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity;
  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    visitor.visit_leaf(self.into())
  }
  fn create_weight<IRC, SIM>(
    mut self,
    searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.func.create_weight(searcher)?;
    Ok(FunctionWeight { query: self, boost })
  }
  /// Returns a user-readable description of this query.
  fn to_string(&self, _field: &str) -> Result<String> {
    Ok(self.func.to_string())
  }
}
impl PartialEq for FunctionQuery {
  /// Returns true if the queries have equal value sources.
  fn eq(&self, other: &Self) -> bool {
    self.func == other.func
  }
}
impl Eq for FunctionQuery {}
impl Hash for FunctionQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.func.hash(state)
  }
}
impl Debug for FunctionQuery {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.to_string("").map_err(|_| fmt::Error)?)
  }
}
impl HasIdentity for FunctionQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}
impl Accountable for FunctionQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
