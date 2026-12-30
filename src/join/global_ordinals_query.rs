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
use crate::core::index::doc_values::{DocValues, SortedDocValuesWithEmpty};
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::ordinal_map::{OrdinalMap, SegmentToGlobalOrds};
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::term::Term;
use crate::core::search::constant_score_weight::ConstantScoreWeight;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase, QueryRef, QueryWeight, QueryWeightSsScorer};
use crate::core::search::query_scorer::{BuiltinQueryScorer, IntoQueryScorer};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer_types::ScorerTypes;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::long_bit_set::LongBitSet;
use crate::core::util::long_values::LongValues;
use crate::core::util::ram_usage_estimator::size_of_string;
use crate::join::base_global_ordinal_scorer::{BaseGlobalOrdinalScorer, GlobalOrdinalMatcher};
use std::fmt::{self, Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Clone)]
pub struct GlobalOrdinalsQuery {
  // All the ords of matching docs found with OrdinalsCollector.
  found_ords: Arc<LongBitSet>,
  join_field: String,
  global_ords: Option<Arc<OrdinalMap>>,
  // Also an approximation of the matching docs. This can be all docs that have
  // the target field or something more specific.
  to_query: Box<Query>,

  // The source query identifies the collected ordinals for equality and hashing.
  from_query: Box<Query>,
  // Reject a different reader in create_weight without retaining the original reader.
  index_reader_context_id: Identity,
  // Cache the memory estimate computed when the query is built.
  ram_bytes_used: i64,
  id: Identity,
}

impl GlobalOrdinalsQuery {
  const BASE_RAM_BYTES: i64 = size_of::<Self>() as i64;

  pub(super) fn new(
    found_ords: Arc<LongBitSet>,
    join_field: &str,
    global_ords: Option<Arc<OrdinalMap>>,
    to_query: Query,
    from_query: Query,
    index_reader_context_id: Identity,
  ) -> Result<Self> {
    let join_field = join_field.to_owned();
    let ram_bytes_used = Self::BASE_RAM_BYTES
      .saturating_add(found_ords.ram_bytes_used()?)
      .saturating_add(
        global_ords
          .as_ref()
          .map_or(Ok(0), Accountable::ram_bytes_used)?,
      )
      .saturating_add(size_of_string(&join_field))
      .saturating_add(from_query.ram_bytes_used()?)
      .saturating_add(to_query.ram_bytes_used()?);
    Ok(Self {
      found_ords,
      join_field,
      global_ords,
      to_query: Box::new(to_query),
      from_query: Box::new(from_query),
      index_reader_context_id,
      ram_bytes_used,
      id: Identity::new(),
    })
  }
}

impl QueryBase for GlobalOrdinalsQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> = GlobalOrdinalsWeight<IRC, SIM>;

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    visitor.visit_leaf(self.into())
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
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
    let approximation_weight =
      self
        .to_query
        .as_ref()
        .clone()
        .create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    Ok(GlobalOrdinalsWeight::new(self, approximation_weight, boost))
  }

  fn to_string(&self, _field: &str) -> Result<String> {
    Ok(format!(
      "GlobalOrdinalsQuery{{joinField={}}}",
      self.join_field
    ))
  }
}

impl PartialEq for GlobalOrdinalsQuery {
  fn eq(&self, other: &Self) -> bool {
    self.equals_to(other)
  }
}

impl GlobalOrdinalsQuery {
  fn equals_to(&self, other: &Self) -> bool {
    self.from_query == other.from_query
      && self.join_field == other.join_field
      && self.to_query == other.to_query
      && self.index_reader_context_id == other.index_reader_context_id
  }
}

impl Eq for GlobalOrdinalsQuery {}

impl Hash for GlobalOrdinalsQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    std::any::type_name::<Self>().hash(state);
    self.join_field.hash(state);
    self.to_query.hash(state);
    self.from_query.hash(state);
    self.index_reader_context_id.hash(state);
  }
}

impl Debug for GlobalOrdinalsQuery {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.to_string("").map_err(|_| fmt::Error)?)
  }
}

impl Accountable for GlobalOrdinalsQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(self.ram_bytes_used)
  }
}

impl HasIdentity for GlobalOrdinalsQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

pub struct GlobalOrdinalsWeight<IRC: IndexReaderContext + 'static, SIM: Similarity> {
  query: GlobalOrdinalsQuery,
  base: ConstantScoreWeight,
  approximation_weight: QueryWeight<IRC, SIM>,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> GlobalOrdinalsWeight<IRC, SIM> {
  fn new(
    query: GlobalOrdinalsQuery,
    approximation_weight: QueryWeight<IRC, SIM>,
    boost: f32,
  ) -> Self {
    Self {
      query,
      base: ConstantScoreWeight::new(boost),
      approximation_weight,
    }
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for GlobalOrdinalsWeight<IRC, SIM>
{
  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation> {
    let mut values = DocValues::get_sorted(context.reader(), &self.query.join_field)?;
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
    if !self.query.found_ords.get(ord as usize) {
      return Ok(Explanation::no_match_no_details(format!(
        "Not a match, join value {}",
        Term::get_string(&join_value)?
      )));
    }

    Ok(Explanation::match_no_details(
      self.base.score(),
      format!("A match, join value {}", Term::get_string(&join_value)?),
    ))
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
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
    let values = DocValues::get_sorted(context.reader(), &self.query.join_field)?;
    let Some(approximation_scorer) = self.approximation_weight.scorer(context, searcher)? else {
      return Ok(None);
    };
    // Keep even an empty cursor, and select its concrete type once per leaf.
    let scorer = match values {
      SortedDocValuesWithEmpty::A(values) => {
        self.new_scorer::<false, _, _>(values, approximation_scorer, context.ord)
      },
      SortedDocValuesWithEmpty::B(values) => {
        self.new_scorer::<true, _, _>(values, approximation_scorer, context.ord)
      },
    };
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> GlobalOrdinalsWeight<IRC, SIM> {
  fn new_scorer<const EMPTY: bool, ST: ScorerTypes, D: SortedDocValues>(
    &self,
    values: D,
    approximation_scorer: BuiltinQueryScorer<ST>,
    segment: usize,
  ) -> BuiltinQueryScorer<ST>
  where
    BaseGlobalOrdinalScorer<BuiltinQueryScorer<ST>, D, OrdinalMapScorer<EMPTY>>:
      IntoQueryScorer<ST>,
    BaseGlobalOrdinalScorer<BuiltinQueryScorer<ST>, D, SegmentOrdinalScorer<EMPTY>>:
      IntoQueryScorer<ST>,
  {
    let score = self.base.score();
    let found_ords = Arc::clone(&self.query.found_ords);
    if let Some(global_ords) = &self.query.global_ords {
      let matcher = OrdinalMapScorer::<EMPTY> {
        found_ords,
        segment_ord_to_global_ord_lookup: global_ords.get_global_ords(segment).clone(),
      };
      BaseGlobalOrdinalScorer::new(values, approximation_scorer, 1.0, score, matcher)
        .into_query_scorer()
    } else {
      let matcher = SegmentOrdinalScorer::<EMPTY> { found_ords };
      BaseGlobalOrdinalScorer::new(values, approximation_scorer, 1.0, score, matcher)
        .into_query_scorer()
    }
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> SegmentCacheable<IRC>
  for GlobalOrdinalsWeight<IRC, SIM>
{
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    // Disable caching because this query relies on a top reader context
    // and holds a bitset of matching ordinals that cannot be accounted in
    // the memory used by the cache.
    Ok(false)
  }
}

pub(crate) struct OrdinalMapScorer<const EMPTY: bool> {
  found_ords: Arc<LongBitSet>,
  segment_ord_to_global_ord_lookup: SegmentToGlobalOrds,
}

impl<const EMPTY: bool> GlobalOrdinalMatcher for OrdinalMapScorer<EMPTY> {
  fn matches<D: SortedDocValues>(
    &self,
    values: &mut D,
    doc: i32,
    _score: &mut f32,
  ) -> Result<bool> {
    if values.advance_exact(doc)? {
      let segment_ord = values.ord_value()?;
      let global_ord = self
        .segment_ord_to_global_ord_lookup
        .get(segment_ord as usize)?;
      if self.found_ords.get(global_ord as usize) {
        return Ok(true);
      }
    }
    Ok(false)
  }

  fn match_cost(&self) -> f32 {
    100.0 // TODO: Estimate ordinal lookup, global mapping and the bit test.
  }
}

pub(crate) struct SegmentOrdinalScorer<const EMPTY: bool> {
  found_ords: Arc<LongBitSet>,
}

impl<const EMPTY: bool> GlobalOrdinalMatcher for SegmentOrdinalScorer<EMPTY> {
  fn matches<D: SortedDocValues>(
    &self,
    values: &mut D,
    doc: i32,
    _score: &mut f32,
  ) -> Result<bool> {
    Ok(values.advance_exact(doc)? && self.found_ords.get(values.ord_value()? as usize))
  }

  fn match_cost(&self) -> f32 {
    100.0 // TODO: Estimate local ordinal lookup and the bit test.
  }
}
