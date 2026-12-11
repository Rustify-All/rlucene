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
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::constant_score_scorer::{
  ConstantScoreScorer, ConstantScoreTwoPhaseScorer,
};
use crate::core::search::constant_score_weight::ConstantScoreWeight;
use crate::core::search::doc_id_set_iterator::{AllDISI, BitSetIteratorAccess, DocIdSetIterator};
use crate::core::search::double_values::{DoubleValues, EmptyDoubleValues};
use crate::core::search::double_values_source::{
  DoubleValuesSource, DoubleValuesSourceEnum, FieldDoubleValues, FieldValueDecoder,
  FieldValuesSource,
};
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{QueryBase, QueryRef, QueryWeightSsScorer};
use crate::core::search::query_scorer::IntoQueryScorer;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer_types::LeafScorerTypes;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use std::fmt::{self, Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

pub const DEFAULT_MATCH_COST: f32 = 100.0;

/// A predicate applied to the per-document value. Query equality uses its shared identity.
pub type FunctionMatchPredicate = Arc<dyn Fn(f64) -> bool + Send + Sync>;

/// A query that retrieves documents whose [`DoubleValues`] value matches a predicate.
///
/// This query scans the index linearly. It works best in conjunction with
/// other queries that can restrict the number of documents visited.
#[derive(Clone)]
pub struct FunctionMatchQuery {
  source: DoubleValuesSourceEnum,
  filter: FunctionMatchPredicate,
  match_cost: f32, // Excluded from equality and hashing.
  id: Identity,
}

impl FunctionMatchQuery {
  /// Creates a query with [`DEFAULT_MATCH_COST`] as its two-phase match cost.
  ///
  /// The predicate `filter` is applied to the values produced by `source`.
  pub fn new(source: DoubleValuesSourceEnum, filter: FunctionMatchPredicate) -> Self {
    Self::with_match_cost(source, filter, DEFAULT_MATCH_COST)
  }

  /// Creates a query using `source` for values and `filter` to match them.
  ///
  /// The cost returned by [`TwoPhaseIterator::match_cost`] is `match_cost`.
  pub fn with_match_cost(
    source: DoubleValuesSourceEnum,
    filter: FunctionMatchPredicate,
    match_cost: f32,
  ) -> Self {
    Self {
      source,
      filter,
      match_cost,
      id: Identity::new(),
    }
  }
}

impl QueryBase for FunctionMatchQuery {
  type Weight<IRC, SIM>
    = FunctionMatchWeight
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity;

  fn to_string(&self, _field: &str) -> Result<String> {
    Ok(format!("FunctionMatchQuery({})", self.source))
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    visitor.visit_leaf(self.into())
  }

  fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let source = self.source.rewrite(searcher)?;
    Ok(FunctionMatchWeight {
      base: ConstantScoreWeight::new(boost),
      query: self,
      source,
      score_mode: *score_mode,
    })
  }
}

impl PartialEq for FunctionMatchQuery {
  fn eq(&self, other: &Self) -> bool {
    self.source == other.source && Arc::ptr_eq(&self.filter, &other.filter)
  }
}

impl Eq for FunctionMatchQuery {}

impl Hash for FunctionMatchQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.source.hash(state);
    Arc::as_ptr(&self.filter).cast::<()>().hash(state);
  }
}

impl Debug for FunctionMatchQuery {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
    formatter.write_str(&self.to_string("").map_err(|_| fmt::Error)?)
  }
}

impl HasIdentity for FunctionMatchQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for FunctionMatchQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

/// The constant-score weight created by [`FunctionMatchQuery`].
pub struct FunctionMatchWeight {
  base: ConstantScoreWeight,
  query: FunctionMatchQuery,
  source: DoubleValuesSourceEnum,
  score_mode: ScoreMode,
}

impl<IRC, SIM> Weight<IRC, SIM> for FunctionMatchWeight
where
  IRC: IndexReaderContext + 'static,
  SIM: Similarity,
{
  type ScorerSupplier = DefaultScorerSupplier<QueryWeightSsScorer<IRC, SIM>>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    // Select the concrete values before constructing the leaf scorer.
    let scorer = match &self.source {
      DoubleValuesSourceEnum::DoubleField(source) => {
        self.scorer_for_field::<IRC, SIM, _>(source, context)?
      },
      DoubleValuesSourceEnum::FloatField(source) => {
        self.scorer_for_field::<IRC, SIM, _>(source, context)?
      },
      DoubleValuesSourceEnum::LongField(source) => {
        self.scorer_for_field::<IRC, SIM, _>(source, context)?
      },
      DoubleValuesSourceEnum::Constant(source) => {
        let values = DoubleValuesSource::<IRC>::get_values(source, context, None)?;
        self.scorer_for_values::<IRC, SIM, _>(values, context.reader().max_doc()?)
      },
    };
    Ok(Some(DefaultScorerSupplier::new(scorer)))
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
    self.base.explain(
      self.scorer(context, searcher)?,
      doc,
      self.query.to_string("")?,
    )
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for FunctionMatchWeight {
  fn is_cacheable(&self, context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    SegmentCacheable::<IRC>::is_cacheable(&self.query.source, context)
  }
}

impl FunctionMatchWeight {
  fn scorer_for_field<IRC, SIM, D>(
    &self,
    source: &FieldValuesSource<D>,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
  ) -> Result<QueryWeightSsScorer<IRC, SIM>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    D: FieldValueDecoder,
    ConstantScoreTwoPhaseScorer<
      FunctionMatchTwoPhaseIterator<
        FieldDoubleValues<<IRCLeafReader<IRC> as LeafReader>::NumericDocValues, D>,
      >,
    >: IntoQueryScorer<LeafScorerTypes<IRCLeafReader<IRC>, SIM>>,
  {
    let values = DoubleValuesSource::<IRC>::get_values(source, context, None)?;
    let max_doc = context.reader().max_doc()?;
    Ok(match values.into_present() {
      Some(values) => self.scorer_for_values::<IRC, SIM, _>(values, max_doc),
      // Keep the all-documents approximation and its cost on leaves without the field.
      None => self.scorer_for_values::<IRC, SIM, EmptyDoubleValues>(EmptyDoubleValues, max_doc),
    })
  }

  fn scorer_for_values<IRC, SIM, V>(&self, values: V, max_doc: i32) -> QueryWeightSsScorer<IRC, SIM>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    V: DoubleValues,
    ConstantScoreTwoPhaseScorer<FunctionMatchTwoPhaseIterator<V>>:
      IntoQueryScorer<LeafScorerTypes<IRCLeafReader<IRC>, SIM>>,
  {
    let two_phase = FunctionMatchTwoPhaseIterator {
      approximation: AllDISI::new(max_doc),
      values,
      filter: Arc::clone(&self.query.filter),
      match_cost: self.query.match_cost,
    };
    let scorer = ConstantScoreScorer::from_tpi(self.base.score(), self.score_mode, two_phase);
    QueryWeightSsScorer::<IRC, SIM>::new(scorer)
  }
}

/// Visits all candidate documents and applies the predicate to those with a value.
pub struct FunctionMatchTwoPhaseIterator<V> {
  approximation: AllDISI,
  values: V,
  filter: FunctionMatchPredicate,
  match_cost: f32,
}

impl<V: DoubleValues> TwoPhaseIterator for FunctionMatchTwoPhaseIterator<V> {
  fn matches(&mut self) -> Result<bool> {
    Ok(
      self.values.advance_exact(self.approximation.doc_id())?
        && (self.filter)(self.values.double_value()?),
    )
  }

  fn match_cost(&self) -> f32 {
    // TODO: Should DoubleValuesSource provide a match cost?
    self.match_cost
  }
}

impl<V> ApproximationDISI for FunctionMatchTwoPhaseIterator<V> {
  fn approx_doc_id(&self) -> i32 {
    self.approximation.doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.approximation.next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.approximation.advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.approximation.slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.approximation.cost()
  }
}

impl<V> ApproximationBitSetAccess for FunctionMatchTwoPhaseIterator<V> {
  fn approx_is_bit_iter(&self) -> bool {
    self.approximation.is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.approximation.get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.approximation.set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.approximation.bit_set_length()
  }
}
