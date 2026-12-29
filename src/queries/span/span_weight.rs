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

use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::{LRNormNumericDocValues, LeafReader};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::postings_enum::{self, PostingsEnum};
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::dummy::dummy_matches_iterator::DummyMatchesIterator;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::matches_iterator::MatchesIterator;
use crate::core::search::matches_utils::for_field;
use crate::core::search::query::{Query, QueryRef, QueryWeightMatches, QueryWeightMatchesIterator};
use crate::core::search::query_matches::FieldMatchesSupplier;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::bm25_similarity::BM25Similarity;
use crate::core::search::similarities_impl::similarities::{
  SimScorer, Similarity, SimilaritySimScorer,
};
use crate::core::search::term_query::TermQuery;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::span_scorer::SpanScorer;
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::slice;
use std::sync::Arc;

/// Defines the postings information to retrieve from the index for given spans.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Postings {
  Positions,
  Payloads,
  Offsets,
}

impl Postings {
  pub fn get_required_postings(self) -> i32 {
    match self {
      Self::Positions => i32::from(postings_enum::POSITIONS),
      Self::Payloads => i32::from(postings_enum::PAYLOADS),
      Self::Offsets => i32::from(postings_enum::PAYLOADS | postings_enum::OFFSETS),
    }
  }

  pub fn at_least(self, postings: Self) -> Self {
    self.max(postings)
  }
}

pub type SpanWeightScorer<W, LR, SIM = BM25Similarity> = SpanScorer<
  <W as SpanWeightBase>::Spans<LR>,
  Arc<SimilaritySimScorer<SIM>>,
  LRNormNumericDocValues<LR>,
>;

/// Expert-only. Public for use by other weight implementations.
pub struct SpanWeight<W, SIM = BM25Similarity>
where
  SIM: Similarity,
{
  sub: W,
  similarity: Arc<SIM>,
  sim_scorer: Option<Arc<SimilaritySimScorer<SIM>>>,
  field: Option<String>,
}

impl<W, SIM> SpanWeight<W, SIM>
where
  W: SpanWeightBase,
  SIM: Similarity,
{
  /// Creates a weight from `sub`, the parent query's specific weight, and
  /// the `searcher` against which the query will run.
  ///
  /// `term_states` maps terms to the [`TermStates`] used to build the
  /// similarity scorer with the given `boost`. It may be absent when scores
  /// are unnecessary. Propagates I/O errors while reading query statistics.
  pub fn new<IRC>(
    sub: W,
    searcher: &IndexSearcher<IRC, SIM>,
    term_states: Option<&BTreeMap<Arc<Term>, Arc<TermStates>>>,
    boost: f32,
  ) -> Result<Self>
  where
    IRC: IndexReaderContext + 'static,
  {
    let field = sub.get_field().map(str::to_owned);
    let similarity = searcher.get_similarity();
    let sim_scorer =
      Self::build_sim_weight(field.as_deref(), searcher, &similarity, term_states, boost)?;
    Ok(Self {
      sub,
      similarity,
      sim_scorer,
      field,
    })
  }

  fn build_sim_weight<IRC>(
    field: Option<&str>,
    searcher: &IndexSearcher<IRC, SIM>,
    similarity: &SIM,
    term_states: Option<&BTreeMap<Arc<Term>, Arc<TermStates>>>,
    boost: f32,
  ) -> Result<Option<Arc<SimilaritySimScorer<SIM>>>>
  where
    IRC: IndexReaderContext + 'static,
  {
    let (Some(term_states), Some(field)) = (term_states, field) else {
      return Ok(None);
    };
    if term_states.is_empty() {
      return Ok(None);
    }
    let mut term_stats = Vec::with_capacity(term_states.len());
    for (term, states) in term_states {
      if states.doc_freq()? > 0 {
        term_stats.push(searcher.term_statistics(
          Arc::clone(term),
          states.doc_freq()?,
          states.total_term_freq()?,
        )?);
      }
    }
    let collection_stats = searcher.collection_statistics(field)?;
    if term_stats.is_empty() {
      return Ok(None); // No terms at all exist, so we won't use similarity.
    }
    let collection_stats = collection_stats
      .ok_or_else(|| LuceneError::illegal_state("could not get collection stats"))?;
    Ok(Some(Arc::new(similarity.scorer(
      boost,
      &collection_stats,
      &term_stats,
    )?)))
  }

  /// Adds all term states used by this weight to `contexts`.
  pub fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {
    self.sub.extract_term_states(contexts);
  }

  /// **Expert** Returns spans iterating over this weight's matches in the
  /// leaf identified by `context`, or `None` when no iterator is available.
  /// `required_postings` specifies the postings data needed by the caller.
  /// Propagates I/O errors while accessing the leaf.
  pub fn get_spans<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    required_postings: Postings,
  ) -> Result<Option<W::Spans<LR>>> {
    self.sub.get_spans(context, required_postings)
  }

  /// Returns the similarity scorer, or `None` if scoring is unnecessary
  /// or none of the terms occurs in the index.
  pub fn get_sim_scorer(&self) -> Option<&Arc<SimilaritySimScorer<SIM>>> {
    self.sim_scorer.as_ref()
  }

  pub(crate) fn sub(&self) -> &W {
    &self.sub
  }

  pub fn get_query(&self) -> QueryRef<'_> {
    self.sub.get_query()
  }

  // Child span weights receive a leaf context from their parent. The reader
  // type is sufficient to dispatch is_cacheable to the query-specific weight.
  pub(crate) fn is_leaf_cacheable<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
  ) -> Result<bool> {
    self.sub.is_cacheable(context)
  }
}

/// Per-query operations implemented by a span weight.
pub trait SpanWeightBase {
  type Spans<LR: LeafReader>: Spans;

  fn get_field(&self) -> Option<&str>;

  fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>);

  fn get_spans<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    required_postings: Postings,
  ) -> Result<Option<Self::Spans<LR>>>;

  fn get_query(&self) -> QueryRef<'_>;

  fn is_cacheable<LR: LeafReader>(&self, context: &LeafReaderContext<LR>) -> Result<bool>;
}

impl<W, IRC, SIM> SegmentCacheable<IRC> for SpanWeight<W, SIM>
where
  W: SpanWeightBase,
  IRC: IndexReaderContext,
  SIM: Similarity,
{
  fn is_cacheable(&self, context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    self.is_leaf_cacheable(context)
  }
}

impl<W, IRC, SIM> Weight<IRC, SIM> for SpanWeight<W, SIM>
where
  W: SpanWeightBase,
  IRC: IndexReaderContext + 'static,
  SIM: Similarity,
  W::Spans<IRCLeafReader<IRC>>: 'static,
  for<'a> FieldMatchesSupplier<'a, IRC, SIM>:
    From<(&'a Self, &'a LeafReaderContext<IRCLeafReader<IRC>>, i32)>,
{
  type ScorerSupplier = DefaultScorerSupplier<SpanWeightScorer<W, IRCLeafReader<IRC>, SIM>>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>> {
    let Some(spans) = self.get_spans(context, Postings::Positions)? else {
      return Ok(None);
    };
    let norms = match self.field.as_deref() {
      Some(field) => context.reader().get_norm_values(field)?,
      None => None,
    };
    let scorer = SpanScorer::new(spans, self.sim_scorer.clone(), norms);
    // The supplier exposes the iterator cost and transfers ownership of
    // the scorer on the single get call.
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }

  fn get_query(&self) -> QueryRef<'_> {
    self.get_query()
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
    self.explain_with_scorer(context, doc, self.scorer(context, searcher)?)
  }

  fn matches<'a>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    _searcher: &'a IndexSearcher<IRC, SIM>,
  ) -> Result<Option<QueryWeightMatches<'a, IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let Some(field) = self.field.as_ref() else {
      return Ok(None);
    };
    for_field(field, (self, context, doc).into())
  }
}

struct TermMatch {
  term: Arc<Term>,
  position: i32,
  start_offset: i32,
  end_offset: i32,
}

impl<W, SIM> SpanWeight<W, SIM>
where
  W: SpanWeightBase,
  SIM: Similarity,
{
  pub(crate) fn explain_with_scorer<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    doc: i32,
    scorer: Option<SpanWeightScorer<W, LR, SIM>>,
  ) -> Result<Explanation>
  where
    W::Spans<LR>: 'static,
  {
    if let Some(mut scorer) = scorer
      && scorer.advance(doc)? == doc
    {
      if let Some(sim_scorer) = self.get_sim_scorer() {
        let freq = scorer.sloppy_freq()?;
        let freq_explanation = Explanation::match_no_details(freq, format!("phraseFreq={freq:?}"));
        let mut norms = match self.field.as_deref() {
          Some(field) => context.reader().get_norm_values(field)?,
          None => None,
        };
        let mut norm = 1;
        if let Some(norms) = &mut norms
          && norms.advance_exact(doc)?
        {
          norm = norms.long_value()?;
        }
        let score_explanation = sim_scorer.explain(freq_explanation, norm)?;
        let similarity = std::any::type_name_of_val(self.similarity.as_ref());
        let similarity = similarity.split('<').next().unwrap_or(similarity);
        let similarity = similarity.rsplit("::").next().unwrap_or(similarity);
        return Ok(Explanation::match_(
          score_explanation.get_value().clone(),
          format!(
            "weight({} in {doc}) [{similarity}], result of:",
            self.get_query().to_string("")?,
          ),
          [score_explanation],
        ));
      }
      // The similarity scorer won't be set when scoring isn't needed.
      return Ok(Explanation::match_no_details(
        0.0f32,
        format!(
          "match {} in {doc} without score",
          self.get_query().to_string("")?
        ),
      ));
    }
    Ok(Explanation::no_match_no_details("no matching term"))
  }

  pub(crate) fn matches_iterator<'a, IRC: IndexReaderContext + 'static>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
  ) -> Result<Option<QueryWeightMatchesIterator<'a, IRCLeafReader<IRC>, SIM>>>
  where
    QueryWeightMatchesIterator<'a, IRCLeafReader<IRC>, SIM>:
      From<Box<SpanWeightMatchesIterator<W::Spans<IRCLeafReader<IRC>>>>>,
  {
    let Some(mut spans) = self.get_spans(context, Postings::Offsets)? else {
      return Ok(None);
    };
    if spans.advance(doc)? != doc {
      return Ok(None);
    }
    let query = self.get_query().into();
    Ok(Some(
      Box::new(SpanWeightMatchesIterator::new(spans, Arc::new(query))).into(),
    ))
  }
}

/// Iterates over matches supplied by a span weight for one document.
pub(crate) struct SpanWeightMatchesIterator<S> {
  spans: RefCell<S>,
  term_collector: RefCell<SpanMatchCollector>,
  query: Arc<Query>,
}

impl<S: Spans> SpanWeightMatchesIterator<S> {
  fn new(spans: S, query: Arc<Query>) -> Self {
    Self {
      spans: RefCell::new(spans),
      term_collector: RefCell::new(SpanMatchCollector::default()),
      query,
    }
  }

  fn collect_inner_terms(&self) -> Result<()> {
    let mut term_collector = self.term_collector.borrow_mut();
    term_collector.reset();
    self.spans.borrow_mut().collect(&mut *term_collector)?;
    let count = term_collector.inner_term_count;
    term_collector.inner_terms[..count].sort_by_key(|term| term.position);
    Ok(())
  }
}

impl<S: Spans> MatchesIterator for SpanWeightMatchesIterator<S> {
  type SubMatches<'a>
    = SpanWeightSubMatchesIterator<'a>
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    self.term_collector.get_mut().reset();
    Ok(self.spans.get_mut().next_start_position()? != NO_MORE_POSITIONS)
  }

  fn start_position(&self) -> Result<i32> {
    Ok(self.spans.borrow().start_position())
  }

  fn end_position(&self) -> Result<i32> {
    Ok(self.spans.borrow().end_position() - 1)
  }

  fn start_offset(&self) -> Result<i32> {
    if self.term_collector.borrow().inner_term_count == 0 {
      self.collect_inner_terms()?;
    }
    self
      .term_collector
      .borrow()
      .inner_terms()
      .first()
      .map(|term| term.start_offset)
      .ok_or_else(|| LuceneError::illegal_state("span match has no terms"))
  }

  fn end_offset(&self) -> Result<i32> {
    if self.term_collector.borrow().inner_term_count == 0 {
      self.collect_inner_terms()?;
    }
    self
      .term_collector
      .borrow()
      .inner_terms()
      .last()
      .map(|term| term.end_offset)
      .ok_or_else(|| LuceneError::illegal_state("span match has no terms"))
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    if self.term_collector.get_mut().inner_term_count == 0 {
      self.collect_inner_terms()?;
    }
    Ok(Some(SpanWeightSubMatchesIterator {
      inner_terms: self.term_collector.get_mut().inner_terms().iter(),
      current: None,
      query: OnceCell::new(),
    }))
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    Ok(&self.query)
  }
}

#[derive(Default)]
struct SpanMatchCollector {
  inner_term_count: usize,
  inner_terms: Vec<TermMatch>,
}

impl SpanMatchCollector {
  fn inner_terms(&self) -> &[TermMatch] {
    &self.inner_terms[..self.inner_term_count]
  }
}

impl SpanCollector for SpanMatchCollector {
  fn collect_leaf<P: PostingsEnum>(
    &mut self,
    postings: &mut P,
    position: i32,
    term: &Term,
  ) -> Result<()> {
    self.inner_term_count += 1;
    let term = Arc::new(term.clone());
    if self.inner_term_count > self.inner_terms.len() {
      self.inner_terms.push(TermMatch {
        term,
        position,
        start_offset: 0,
        end_offset: 0,
      });
    } else {
      let term_match = &mut self.inner_terms[self.inner_term_count - 1];
      term_match.term = term;
      term_match.position = position;
    }
    let term_match = &mut self.inner_terms[self.inner_term_count - 1];
    term_match.start_offset = postings.start_offset()?;
    term_match.end_offset = postings.end_offset()?;
    Ok(())
  }

  fn reset(&mut self) {
    self.inner_term_count = 0;
  }
}

/// Iterates over the individual term matches returned by `get_sub_matches`.
pub(crate) struct SpanWeightSubMatchesIterator<'a> {
  inner_terms: slice::Iter<'a, TermMatch>,
  current: Option<&'a TermMatch>,
  query: OnceCell<Arc<Query>>,
}

impl SpanWeightSubMatchesIterator<'_> {
  fn current(&self) -> Result<&TermMatch> {
    self
      .current
      .ok_or_else(|| LuceneError::illegal_state("span term matches iterator is not positioned"))
  }
}

impl MatchesIterator for SpanWeightSubMatchesIterator<'_> {
  type SubMatches<'a>
    = DummyMatchesIterator
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    self.query = OnceCell::new();
    self.current = self.inner_terms.next();
    Ok(self.current.is_some())
  }

  fn start_position(&self) -> Result<i32> {
    Ok(self.current()?.position)
  }

  fn end_position(&self) -> Result<i32> {
    Ok(self.current()?.position)
  }

  fn start_offset(&self) -> Result<i32> {
    Ok(self.current()?.start_offset)
  }

  fn end_offset(&self) -> Result<i32> {
    Ok(self.current()?.end_offset)
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    Ok(None)
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    let term = self.current()?;
    Ok(
      self
        .query
        .get_or_init(|| Arc::new(TermQuery::new(term.term.clone()).into())),
    )
  }
}
