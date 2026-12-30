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
use crate::core::index::bytes_ref::BytesRefValue;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::ordinal_map::{OrdinalMap, SegmentToGlobalOrds};
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::term::Term;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{
  Query, QueryBase, QueryRef, QueryWeight, QueryWeightMatches, QueryWeightSsScorer,
};
use crate::core::search::query_scorer::{BuiltinQueryScorer, IntoQueryScorer};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode as SearchScoreMode;
use crate::core::search::scorer_types::ScorerTypes;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::long_values::LongValues;
use crate::core::util::number::format_java_float;
use crate::core::util::ram_usage_estimator::size_of_string;
use crate::join::ScoreMode;
use crate::join::base_global_ordinal_scorer::{BaseGlobalOrdinalScorer, GlobalOrdinalMatcher};
use crate::join::global_ordinals_query::GlobalOrdinalsQuery;
use crate::join::global_ordinals_with_score_collector::CollectedOrds;
use std::fmt::{self, Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Clone)]
pub struct GlobalOrdinalsWithScoreQuery {
  collector: Arc<CollectedOrds>,
  join_field: String,
  global_ords: Option<Arc<OrdinalMap>>,
  // Also an approximation of the matching docs. This can be all docs that have
  // the target field or something more specific.
  to_query: Box<Query>,

  // These settings identify the source aggregation and its inclusive count limits.
  score_mode: ScoreMode,
  from_query: Box<Query>,
  min: i32,
  max: i32,
  // Reject a different reader in create_weight without retaining the original reader.
  index_reader_context_id: Identity,
  // Cache the memory estimate computed when the query is built.
  ram_bytes_used: i64,
  id: Identity,
}

impl GlobalOrdinalsWithScoreQuery {
  const BASE_RAM_BYTES: i64 = size_of::<Self>() as i64;

  #[allow(clippy::too_many_arguments)]
  pub(super) fn new(
    collector: Arc<CollectedOrds>,
    score_mode: ScoreMode,
    join_field: &str,
    global_ords: Option<Arc<OrdinalMap>>,
    to_query: Query,
    from_query: Query,
    min: i32,
    max: i32,
    index_reader_context_id: Identity,
  ) -> Result<Self> {
    let join_field = join_field.to_owned();
    let ram_bytes_used = Self::BASE_RAM_BYTES
      .saturating_add(from_query.ram_bytes_used()?)
      .saturating_add(
        global_ords
          .as_ref()
          .map_or(Ok(0), Accountable::ram_bytes_used)?,
      )
      .saturating_add(size_of_string(&join_field))
      .saturating_add(to_query.ram_bytes_used()?);
    Ok(Self {
      collector,
      join_field,
      global_ords,
      to_query: Box::new(to_query),
      score_mode,
      from_query: Box::new(from_query),
      min,
      max,
      index_reader_context_id,
      ram_bytes_used,
      id: Identity::new(),
    })
  }
}

impl QueryBase for GlobalOrdinalsWithScoreQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> = QueryWeight<IRC, SIM>;

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    visitor.visit_leaf(self.into())
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &SearchScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    if searcher.get_top_reader_context().base().id() != &self.index_reader_context_id {
      return Err(LuceneError::illegal_state(
        "Creating the weight against a different index reader than this query has been built for.",
      ));
    }
    let do_no_min_max = self.min <= 1 && self.max == i32::MAX;
    if !score_mode.needs_scores() && do_no_min_max {
      // A collected ordinal already implies at least one source hit. With no
      // tighter bounds or score requirement, the bit set alone suffices.
      let global_ordinals_query = GlobalOrdinalsQuery::new(
        Arc::clone(&self.collector.collected_ords),
        &self.join_field,
        self.global_ords,
        *self.to_query,
        *self.from_query,
        self.index_reader_context_id,
      )?;
      return Ok(
        global_ordinals_query
          .create_weight(searcher, &SearchScoreMode::CompleteNoScores, boost)?
          .into(),
      );
    }
    let approximation_weight = self.to_query.as_ref().clone().create_weight(
      searcher,
      &SearchScoreMode::CompleteNoScores,
      1.0,
    )?;
    Ok(GlobalOrdinalsWithScoreWeight::new(self, approximation_weight, boost).into())
  }

  fn to_string(&self, _field: &str) -> Result<String> {
    Ok(format!(
      "GlobalOrdinalsQuery{{joinField={},min={},max={},fromQuery={}}}",
      self.join_field,
      self.min,
      self.max,
      self.from_query.to_string("")?
    ))
  }
}

impl PartialEq for GlobalOrdinalsWithScoreQuery {
  fn eq(&self, other: &Self) -> bool {
    self.equals_to(other)
  }
}

impl GlobalOrdinalsWithScoreQuery {
  fn equals_to(&self, other: &Self) -> bool {
    self.min == other.min
      && self.max == other.max
      && self.score_mode == other.score_mode
      && self.join_field == other.join_field
      && self.from_query == other.from_query
      && self.to_query == other.to_query
      && self.index_reader_context_id == other.index_reader_context_id
  }
}

impl Eq for GlobalOrdinalsWithScoreQuery {}

impl Hash for GlobalOrdinalsWithScoreQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    std::any::type_name::<Self>().hash(state);
    self.score_mode.hash(state);
    self.join_field.hash(state);
    self.to_query.hash(state);
    self.from_query.hash(state);
    self.min.hash(state);
    self.max.hash(state);
    self.index_reader_context_id.hash(state);
  }
}

impl Debug for GlobalOrdinalsWithScoreQuery {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.to_string("").map_err(|_| fmt::Error)?)
  }
}

impl Accountable for GlobalOrdinalsWithScoreQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(self.ram_bytes_used)
  }
}

impl HasIdentity for GlobalOrdinalsWithScoreQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

pub struct GlobalOrdinalsWithScoreWeight<IRC: IndexReaderContext + 'static, SIM: Similarity> {
  query: GlobalOrdinalsWithScoreQuery,
  approximation_weight: QueryWeight<IRC, SIM>,
  boost: f32,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> GlobalOrdinalsWithScoreWeight<IRC, SIM> {
  fn new(
    query: GlobalOrdinalsWithScoreQuery,
    approximation_weight: QueryWeight<IRC, SIM>,
    boost: f32,
  ) -> Self {
    Self {
      query,
      approximation_weight,
      boost,
    }
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for GlobalOrdinalsWithScoreWeight<IRC, SIM>
{
  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation> {
    let Some(mut values) = context
      .reader()
      .get_sorted_doc_values(&self.query.join_field)?
    else {
      return Ok(Explanation::no_match_no_details("Not a match"));
    };
    if values.advance(doc)? != doc {
      return Ok(Explanation::no_match_no_details("Not a match"));
    }

    let segment_ord = values.ord_value()?;
    let join_value = values.lookup_ord(segment_ord)?.into_value().into_cow();

    let ord = if let Some(global_ords) = &self.query.global_ords {
      global_ords
        .get_global_ords(context.ord)
        .get(segment_ord as usize)? as i32
    } else {
      segment_ord
    };
    if !self.query.collector.r#match(ord) {
      return Ok(Explanation::no_match_no_details(format!(
        "Not a match, join value {}",
        Term::get_string(&join_value)?
      )));
    }

    let score = match self.query.score_mode {
      ScoreMode::Avg => self.query.collector.score::<true, false>(ord),
      ScoreMode::None => self.query.collector.score::<false, true>(ord),
      _ => self.query.collector.score::<false, false>(ord),
    };
    if self.boost == 1.0 {
      return Ok(Explanation::match_no_details(
        score,
        format!("A match, join value {}", Term::get_string(&join_value)?),
      ));
    }
    Ok(Explanation::match_no_details(
      score * self.boost,
      format!(
        "A match, join value {}^{}",
        Term::get_string(&join_value)?,
        format_java_float(self.boost)
      ),
    ))
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }

  // FilterWeight delegates matches to the wrapped approximation weight.
  fn matches<'a>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &'a IndexSearcher<IRC, SIM>,
  ) -> Result<Option<QueryWeightMatches<'a, IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.approximation_weight.matches(context, doc, searcher)
  }

  type ScorerSupplier = DefaultScorerSupplier<QueryWeightSsScorer<IRC, SIM>>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let Some(values) = context
      .reader()
      .get_sorted_doc_values(&self.query.join_field)?
    else {
      return Ok(None);
    };

    let Some(approximation_scorer) = self.approximation_weight.scorer(context, searcher)? else {
      return Ok(None);
    };
    let scorer = match self.query.score_mode {
      ScoreMode::Avg => {
        self.new_scorer::<true, false, _>(values, approximation_scorer, context.ord)
      },
      ScoreMode::None => {
        self.new_scorer::<false, true, _>(values, approximation_scorer, context.ord)
      },
      _ => self.new_scorer::<false, false, _>(values, approximation_scorer, context.ord),
    };
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> GlobalOrdinalsWithScoreWeight<IRC, SIM> {
  fn new_scorer<const AVG: bool, const NO_SCORE: bool, ST: ScorerTypes>(
    &self,
    values: ST::Sorted,
    approximation_scorer: BuiltinQueryScorer<ST>,
    segment: usize,
  ) -> BuiltinQueryScorer<ST>
  where
    BaseGlobalOrdinalScorer<BuiltinQueryScorer<ST>, ST::Sorted, OrdinalMapScorer<AVG, NO_SCORE>>:
      IntoQueryScorer<ST>,
    BaseGlobalOrdinalScorer<
      BuiltinQueryScorer<ST>,
      ST::Sorted,
      SegmentOrdinalScorer<AVG, NO_SCORE>,
    >: IntoQueryScorer<ST>,
  {
    let collector = Arc::clone(&self.query.collector);
    if let Some(global_ords) = &self.query.global_ords {
      let matcher = OrdinalMapScorer::<AVG, NO_SCORE> {
        segment_ord_to_global_ord_lookup: global_ords.get_global_ords(segment).clone(),
        collector,
      };
      BaseGlobalOrdinalScorer::new(values, approximation_scorer, self.boost, 0.0, matcher)
        .into_query_scorer()
    } else {
      let matcher = SegmentOrdinalScorer::<AVG, NO_SCORE> { collector };
      BaseGlobalOrdinalScorer::new(values, approximation_scorer, self.boost, 0.0, matcher)
        .into_query_scorer()
    }
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> SegmentCacheable<IRC>
  for GlobalOrdinalsWithScoreWeight<IRC, SIM>
{
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    // Disable caching because this query relies on a top reader context
    // and holds a bitset of matching ordinals that cannot be accounted in
    // the memory used by the cache.
    Ok(false)
  }
}

pub(crate) struct OrdinalMapScorer<const AVG: bool, const NO_SCORE: bool> {
  segment_ord_to_global_ord_lookup: SegmentToGlobalOrds,
  collector: Arc<CollectedOrds>,
}

impl<const AVG: bool, const NO_SCORE: bool> GlobalOrdinalMatcher
  for OrdinalMapScorer<AVG, NO_SCORE>
{
  fn matches<D: SortedDocValues>(&self, values: &mut D, doc: i32, score: &mut f32) -> Result<bool> {
    if values.advance_exact(doc)? {
      let segment_ord = values.ord_value()?;
      let global_ord = self
        .segment_ord_to_global_ord_lookup
        .get(segment_ord as usize)? as i32;
      if self.collector.r#match(global_ord) {
        *score = self.collector.score::<AVG, NO_SCORE>(global_ord);
        return Ok(true);
      }
    }
    Ok(false)
  }

  fn match_cost(&self) -> f32 {
    100.0 // TODO: Estimate ordinal lookup, global mapping, matching and scoring.
  }
}

pub(crate) struct SegmentOrdinalScorer<const AVG: bool, const NO_SCORE: bool> {
  collector: Arc<CollectedOrds>,
}

impl<const AVG: bool, const NO_SCORE: bool> GlobalOrdinalMatcher
  for SegmentOrdinalScorer<AVG, NO_SCORE>
{
  fn matches<D: SortedDocValues>(&self, values: &mut D, doc: i32, score: &mut f32) -> Result<bool> {
    if values.advance_exact(doc)? {
      let segment_ord = values.ord_value()?;
      if self.collector.r#match(segment_ord) {
        *score = self.collector.score::<AVG, NO_SCORE>(segment_ord);
        return Ok(true);
      }
    }
    Ok(false)
  }

  fn match_cost(&self) -> f32 {
    100.0 // TODO: Estimate local ordinal lookup, matching and scoring.
  }
}
