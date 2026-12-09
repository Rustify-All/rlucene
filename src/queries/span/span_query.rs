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
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::span::span_or_query::{SpanOrQuery, SpanOrWeight};
use crate::queries::span::span_term_query::{SpanTermQuery, SpanTermWeight};
use crate::queries::span::span_weight::SpanWeight;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Base trait for span-based queries.
pub trait SpanQuery: QueryBase {
  /// Returns the name of the field matched by this query.
  fn get_field(&self) -> Option<&str>;
}

/// Concrete span queries accepted as clauses of a composite span query.
/// Each variant retains the concrete query so its associated weight type
/// remains available when constructing the composite weight.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SpanQueryEnum {
  Term(SpanTermQuery),
  Or(SpanOrQuery),
}

impl From<SpanTermQuery> for SpanQueryEnum {
  fn from(query: SpanTermQuery) -> Self {
    Self::Term(query)
  }
}

impl From<SpanOrQuery> for SpanQueryEnum {
  fn from(query: SpanOrQuery) -> Self {
    Self::Or(query)
  }
}

impl SpanQueryEnum {
  /// Returns the name of the field matched by this query.
  pub fn get_field(&self) -> Option<&str> {
    match self {
      Self::Term(query) => query.get_field(),
      Self::Or(query) => query.get_field(),
    }
  }

  pub(crate) fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<SpanQueryWeight<SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Term(query) => query
        .create_weight(searcher, score_mode, boost)
        .map(SpanQueryWeight::Term),
      Self::Or(query) => query
        .create_weight(searcher, score_mode, boost)
        .map(SpanQueryWeight::Or),
    }
  }

  pub(crate) fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Self>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let rewritten = match self {
      Self::Term(query) => query.rewrite(searcher)?,
      Self::Or(query) => query.rewrite(searcher)?,
    };
    // Java casts rewritten clauses back to SpanQuery before adding them.
    match rewritten {
      None => Ok(None),
      Some(Query::SpanTerm(query)) => Ok(Some(query.into())),
      Some(Query::SpanOr(query)) => Ok(Some(query.into())),
      Some(_) => Err(LuceneError::illegal_state(
        "span clause rewrote to a query that is not a SpanQuery",
      )),
    }
  }

  pub(crate) fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    match self {
      Self::Term(query) => query.visit(visitor),
      Self::Or(query) => query.visit(visitor),
    }
  }

  pub(crate) fn to_string(&self, field: &str) -> Result<String> {
    match self {
      Self::Term(query) => query.to_string(field),
      Self::Or(query) => query.to_string(field),
    }
  }
}

/// Builds a map of terms to [`TermStates`] for use in constructing span weights.
/// The map is ordered by term, as in Java's TreeMap.
///
/// @lucene.internal
pub(crate) fn get_term_states<SIM: Similarity>(
  weights: &[SpanQueryWeight<SIM>],
) -> BTreeMap<Arc<Term>, Arc<TermStates>> {
  let mut terms = BTreeMap::new();
  for weight in weights {
    weight.extract_term_states(&mut terms);
  }
  terms
}

pub(crate) enum SpanQueryWeight<SIM: Similarity> {
  Term(SpanWeight<SpanTermWeight, SIM>),
  Or(SpanWeight<SpanOrWeight<SIM>, SIM>),
}

impl<SIM: Similarity> SpanQueryWeight<SIM> {
  pub(crate) fn is_cacheable<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
  ) -> Result<bool> {
    match self {
      Self::Term(weight) => weight.is_leaf_cacheable(context),
      Self::Or(weight) => weight.is_leaf_cacheable(context),
    }
  }

  pub(crate) fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {
    match self {
      Self::Term(weight) => weight.extract_term_states(contexts),
      Self::Or(weight) => weight.extract_term_states(contexts),
    }
  }
}
