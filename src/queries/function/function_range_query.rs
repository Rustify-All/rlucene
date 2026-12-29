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
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{QueryBase, QueryRef, QueryWeightSs};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::queries::function::function_values::FunctionValues;
use crate::queries::function::value_source::{ValueSource, ValueSourceEnum, dispatch_value_source};
use std::fmt::{self, Debug, Formatter};
use std::hash::{Hash, Hasher};

/// Matches documents whose [`ValueSource`] produces a value within the configured
/// range and scores them with [`FunctionValues::float_val`].
///
/// This query wraps [`FunctionValues::get_range_scorer`]. Used alone, it must
/// visit every document and can be slow. Combine it with other queries to
/// restrict the number of documents visited.
///
/// See also [`FunctionQuery`](super::function_query::FunctionQuery)
/// for function scoring without a range restriction.
///
/// This API is experimental.
#[derive(Clone)]
pub struct FunctionRangeQuery {
  value_source: ValueSourceEnum,
  // Store both endpoints as strings because FunctionValues::get_range_scorer
  // parses them according to the underlying field type.
  lower_val: Option<String>,
  upper_val: Option<String>,
  include_lower: bool,
  include_upper: bool,
  id: Identity,
}
impl FunctionRangeQuery {
  pub fn new<T: ToString, S: Into<ValueSourceEnum>>(
    value_source: S,
    lower_val: Option<T>,
    upper_val: Option<T>,
    include_lower: bool,
    include_upper: bool,
  ) -> Self {
    Self {
      value_source: value_source.into(),
      lower_val: lower_val.map(|v| v.to_string()),
      upper_val: upper_val.map(|v| v.to_string()),
      include_lower,
      include_upper,
      id: Identity::new(),
    }
  }
  pub fn get_value_source(&self) -> &ValueSourceEnum {
    &self.value_source
  }
  pub fn get_lower_val(&self) -> Option<&str> {
    self.lower_val.as_deref()
  }
  pub fn get_upper_val(&self) -> Option<&str> {
    self.upper_val.as_deref()
  }
  pub fn is_include_lower(&self) -> bool {
    self.include_lower
  }
  pub fn is_include_upper(&self) -> bool {
    self.include_upper
  }
}
impl PartialEq for FunctionRangeQuery {
  fn eq(&self, other: &Self) -> bool {
    self.include_lower == other.include_lower
      && self.include_upper == other.include_upper
      && self.value_source == other.value_source
      && self.lower_val == other.lower_val
      && self.upper_val == other.upper_val
  }
}
impl Eq for FunctionRangeQuery {}
impl Hash for FunctionRangeQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.value_source.hash(state);
    self.lower_val.hash(state);
    self.upper_val.hash(state);
    self.include_lower.hash(state);
    self.include_upper.hash(state);
  }
}
impl QueryBase for FunctionRangeQuery {
  type Weight<IRC, SIM>
    = FunctionRangeWeight
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity;
  fn to_string(&self, _field: &str) -> Result<String> {
    Ok(format!(
      "frange({}):{}{} TO {}{}",
      self.value_source,
      if self.include_lower { '[' } else { '{' },
      self.get_lower_val().unwrap_or("*"),
      self.get_upper_val().unwrap_or("*"),
      if self.include_upper { ']' } else { '}' }
    ))
  }
  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    visitor.visit_leaf(self.into())
  }
  fn create_weight<IRC, SIM>(
    mut self,
    searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    _boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    // Prepare the entire value source tree.
    self.value_source.create_weight(searcher)?;
    Ok(FunctionRangeWeight { query: self })
  }
}

pub struct FunctionRangeWeight {
  query: FunctionRangeQuery,
}
impl FunctionRangeWeight {
  fn get_range_scorer<V: FunctionValues, LR: LeafReader>(
    &self,
    values: V,
    context: &LeafReaderContext<LR>,
  ) -> Result<V::RangeScorer> {
    values.get_range_scorer(
      context,
      self.query.get_lower_val(),
      self.query.get_upper_val(),
      self.query.include_lower,
      self.query.include_upper,
    )
  }
}
impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM> for FunctionRangeWeight {
  type ScorerSupplier = QueryWeightSs<IRC, SIM>;

  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    dispatch_value_source!(scorer, &self.query.value_source, |source| {
      let mut function_values = source.get_values(searcher, context)?;
      // Check this document directly. Advancing to the next match may require a linear scan.
      let mut scorer = self.get_range_scorer(source.get_values(searcher, context)?, context)?;
      if scorer.matches(doc)? {
        scorer.advance(doc)?;
        Ok(Explanation::match_(
          scorer.score()?,
          self.query.to_string("")?,
          [function_values.explain(doc)?],
        ))
      } else {
        Ok(Explanation::no_match(
          self.query.to_string("")?,
          [function_values.explain(doc)?],
        ))
      }
    })
  }
  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let supplier = dispatch_value_source!(scorer, &self.query.value_source, |source| {
      let function_values = source.get_values(searcher, context)?;
      let scorer = self.get_range_scorer(function_values, context)?;
      #[cfg(test)]
      let scorer = crate::core::search::query::QueryWeightSsScorer::<IRC, SIM>::for_test(scorer);
      DefaultScorerSupplier::new(scorer).into()
    });
    Ok(Some(supplier))
  }
  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }
}
impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for FunctionRangeWeight {
  fn is_cacheable(&self, _context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}
impl Debug for FunctionRangeQuery {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.to_string("").map_err(|_| fmt::Error)?)
  }
}
impl HasIdentity for FunctionRangeQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}
impl Accountable for FunctionRangeQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
