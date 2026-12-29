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

use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::{LRPosting, LeafReader};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{QueryRef, QueryWeightMatches, QueryWeightSs};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::{Similarity, SimilaritySimScorer};
use crate::core::search::weight::Weight;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_query::{SpanQuerySpans, SpanQueryWeight};
use crate::queries::span::span_weight::{Postings, SpanWeight, SpanWeightBase};
use crate::test::queries::span::asserting_spans::AssertingSpans;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A span weight wrapper that asserts spans are consumed according to their contract.
pub struct AssertingSpanWeight<SIM: Similarity> {
  weight: SpanWeight<AssertingSpanWeightBase<SIM>, SIM>,
}

pub(crate) struct AssertingSpanWeightBase<SIM: Similarity> {
  inner: Box<SpanQueryWeight<SIM>>,
}

macro_rules! dispatch_span_weight {
  ($weight:expr, |$inner:ident| $operation:expr) => {
    dispatch_span_weight!($weight, |$inner| $operation, |$inner| $operation)
  };
  ($weight:expr, |$inner:ident| $operation:expr, |$asserting:ident| $asserting_operation:expr $(,)?) => {
    match $weight {
      SpanQueryWeight::Term($inner) => $operation,
      SpanQueryWeight::Or($inner) => $operation,
      SpanQueryWeight::Near($inner) => $operation,
      SpanQueryWeight::Not($inner) => $operation,
      SpanQueryWeight::PayloadCheck($inner) => $operation,
      SpanQueryWeight::PayloadScore($inner) => $operation,
      SpanQueryWeight::PositionRange($inner) => $operation,
      SpanQueryWeight::First($inner) => $operation,
      SpanQueryWeight::Within($inner) => $operation,
      SpanQueryWeight::Containing($inner) => $operation,
      SpanQueryWeight::Gap($inner) => $operation,
      SpanQueryWeight::Asserting($asserting) => $asserting_operation,
    }
  };
}

impl<SIM: Similarity> AssertingSpanWeight<SIM> {
  /// Wraps the span weight `inner` with assertions for `searcher`.
  /// Propagates I/O errors from constructing the weight.
  pub(crate) fn new<IRC>(
    searcher: &IndexSearcher<IRC, SIM>,
    inner: SpanQueryWeight<SIM>,
  ) -> Result<Self>
  where
    IRC: IndexReaderContext + 'static,
  {
    let base = AssertingSpanWeightBase {
      inner: Box::new(inner),
    };
    Ok(Self {
      weight: SpanWeight::new(base, searcher, None, 1.0)?,
    })
  }

  pub(crate) fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {
    self.weight.extract_term_states(contexts);
  }

  pub(crate) fn get_spans<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    required_postings: Postings,
  ) -> Result<Option<SpanQuerySpans<LRPosting<LR>>>> {
    self.weight.get_spans(context, required_postings)
  }

  pub fn get_sim_scorer(&self) -> Option<&Arc<SimilaritySimScorer<SIM>>> {
    self.weight.sub().inner.get_sim_scorer()
  }

  pub(crate) fn is_leaf_cacheable<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
  ) -> Result<bool> {
    self.weight.is_leaf_cacheable(context)
  }

  pub(crate) fn get_query(&self) -> QueryRef<'_> {
    self.weight.get_query()
  }
}

impl<SIM: Similarity> SpanWeightBase for AssertingSpanWeightBase<SIM> {
  type Spans<LR: LeafReader> = SpanQuerySpans<LRPosting<LR>>;

  fn get_field(&self) -> Option<&str> {
    match self.inner.as_ref() {
      SpanQueryWeight::Term(inner) => inner.sub().get_field(),
      SpanQueryWeight::Or(inner) => inner.sub().get_field(),
      SpanQueryWeight::Near(inner) => inner.sub().get_field(),
      SpanQueryWeight::Not(inner) => inner.sub().get_field(),
      SpanQueryWeight::PayloadCheck(inner) => inner.get_field(),
      SpanQueryWeight::PayloadScore(inner) => inner.get_field(),
      SpanQueryWeight::PositionRange(inner) => inner.sub().get_field(),
      SpanQueryWeight::First(inner) => inner.sub().get_field(),
      SpanQueryWeight::Within(inner) => inner.sub().get_field(),
      SpanQueryWeight::Containing(inner) => inner.sub().get_field(),
      SpanQueryWeight::Gap(inner) => inner.sub().get_field(),
      SpanQueryWeight::Asserting(inner) => inner.weight.sub().get_field(),
    }
  }

  fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {
    self.inner.extract_term_states(contexts);
  }

  fn get_spans<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    required_postings: Postings,
  ) -> Result<Option<Self::Spans<LR>>> {
    self
      .inner
      .get_spans(context, required_postings)
      .map(|spans| spans.map(|spans| SpanQuerySpans::from_asserting(AssertingSpans::new(spans))))
  }

  fn get_query(&self) -> QueryRef<'_> {
    dispatch_span_weight!(self.inner.as_ref(), |inner| inner.get_query())
  }

  fn is_cacheable<LR: LeafReader>(&self, context: &LeafReaderContext<LR>) -> Result<bool> {
    self.inner.is_cacheable(context)
  }
}

impl<IRC: IndexReaderContext, SIM: Similarity> SegmentCacheable<IRC> for AssertingSpanWeight<SIM> {
  fn is_cacheable(&self, context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    self.is_leaf_cacheable(context)
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for AssertingSpanWeight<SIM>
{
  type ScorerSupplier = QueryWeightSs<IRC, SIM>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    dispatch_span_weight!(
      self.weight.sub().inner.as_ref(),
      |inner| Weight::<IRC, SIM>::scorer_supplier(inner, context, searcher)
        .map(|supplier| supplier.map(Into::into)),
      |inner| Weight::<IRC, SIM>::scorer_supplier(inner, context, searcher),
    )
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
    self.weight.sub().inner.explain(context, doc, searcher)
  }

  fn matches<'a>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &'a IndexSearcher<IRC, SIM>,
  ) -> Result<Option<QueryWeightMatches<'a, IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.weight.matches(context, doc, searcher)
  }

  fn get_query(&self) -> QueryRef<'_> {
    self.get_query()
  }
}
