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
use crate::core::index::leaf_reader::{LRPosting, LeafReader};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::QueryRef;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::span::span_query::{
  SpanQueryEnum, SpanQuerySpans, SpanQueryWeight, get_term_states,
};
use crate::queries::span::span_weight::Postings;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The container and contained clauses shared by the concrete span queries.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct SpanContainQuery {
  big: Arc<SpanQueryEnum>,
  little: Arc<SpanQueryEnum>,
}

impl SpanContainQuery {
  pub(super) fn new(big: SpanQueryEnum, little: SpanQueryEnum) -> Result<Self> {
    // The owned queries are present by construction. Check each optional
    // field in the same order as Java's non-null field checks.
    let big_field = big
      .get_field()
      .ok_or_else(|| LuceneError::illegal_argument("big must have a field"))?;
    let little_field = little
      .get_field()
      .ok_or_else(|| LuceneError::illegal_argument("little must have a field"))?;
    if big_field != little_field {
      return Err(LuceneError::illegal_argument(
        "big and little not same field",
      ));
    }
    Ok(Self {
      big: Arc::new(big),
      little: Arc::new(little),
    })
  }

  pub(super) fn get_field(&self) -> Option<&str> {
    self.big.get_field()
  }

  pub(super) fn get_big(&self) -> &SpanQueryEnum {
    &self.big
  }

  pub(super) fn get_little(&self) -> &SpanQueryEnum {
    &self.little
  }
}

/// The two child weights of a containment weight.
pub(super) struct SpanContainWeight<SIM: Similarity> {
  // The fixed pair keeps both recursive weights behind one allocation.
  weights: Box<[SpanQueryWeight<SIM>; 2]>,
}

impl<SIM: Similarity> SpanContainWeight<SIM> {
  pub(super) fn new(big_weight: SpanQueryWeight<SIM>, little_weight: SpanQueryWeight<SIM>) -> Self {
    Self {
      weights: Box::new([big_weight, little_weight]),
    }
  }

  pub(super) fn prepare_conjunction<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    required_postings: Postings,
  ) -> Result<Option<[SpanQuerySpans<LRPosting<LR>>; 2]>> {
    let Some(big_spans) = self.big_weight().get_spans(context, required_postings)? else {
      return Ok(None);
    };
    let Some(little_spans) = self.little_weight().get_spans(context, required_postings)? else {
      return Ok(None);
    };
    Ok(Some([big_spans, little_spans]))
  }

  pub(super) fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {
    self.big_weight().extract_term_states(contexts);
    self.little_weight().extract_term_states(contexts);
  }

  pub(super) fn get_term_states(&self) -> BTreeMap<Arc<Term>, Arc<TermStates>> {
    get_term_states(self.weights.as_slice())
  }

  pub(super) fn big_weight(&self) -> &SpanQueryWeight<SIM> {
    &self.weights[0]
  }

  pub(super) fn little_weight(&self) -> &SpanQueryWeight<SIM> {
    &self.weights[1]
  }
}

impl SpanContainQuery {
  pub(super) fn to_string(&self, field: &str, name: &str) -> Result<String> {
    Ok(format!(
      "{name}({}, {})",
      self.big.to_string(field)?,
      self.little.to_string(field)?,
    ))
  }

  pub(super) fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Self>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let rewritten_big = self.big.rewrite(searcher)?;
    let rewritten_little = self.little.rewrite(searcher)?;
    if rewritten_big.is_none() && rewritten_little.is_none() {
      return Ok(None);
    }
    // Java clones the query and replaces both clauses after rewriting.
    Ok(Some(Self {
      big: rewritten_big.map_or_else(|| self.big.clone(), Arc::new),
      little: rewritten_little.map_or_else(|| self.little.clone(), Arc::new),
    }))
  }

  pub(super) fn visit<QV: QueryVisitor>(
    &self,
    visitor: &mut QV,
    parent: QueryRef<'_>,
  ) -> Result<()> {
    if visitor.accept_optional_field(self.get_field()) {
      let mut sub_visitor = visitor.get_sub_visitor(Occur::Must, parent);
      self.big.visit(&mut sub_visitor)?;
      self.little.visit(&mut sub_visitor)?;
    }
    Ok(())
  }
}
