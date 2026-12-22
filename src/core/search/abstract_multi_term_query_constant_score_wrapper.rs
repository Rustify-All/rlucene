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
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::term::Term;
use crate::core::index::term_states::{TermStateEnum, TermStates};
use crate::core::index::terms::{Terms, TermsPosting};
#[cfg(not(test))]
pub(crate) use crate::core::index::terms_enum as rewrite;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::index::{BytesRef, BytesRefValue};
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::bulk_scorer::BulkScorerEnum4;
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::constant_score_scorer::ConstantScoreDisiScorer;
use crate::core::search::constant_score_scorer::ConstantScoreScorer;
use crate::core::search::constant_score_weight::ConstantScoreWeight;
use crate::core::search::disjunction_matches_iterator::from_terms_enum;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, EmptyDISI};
use crate::core::search::dummy::dummy_disi::DummyDISI;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::{IndexSearcher, get_max_clause_count};
use crate::core::search::matches_utils::for_field;
use crate::core::search::multi_term_query::MultiTermQuery;
use crate::core::search::multi_term_query_constant_score_blended_wrapper::BlendedRewritingWeight;
use crate::core::search::multi_term_query_constant_score_wrapper::StandardRewritingWeight;
use crate::core::search::query::QueryRef;
use crate::core::search::query::QueryWeightMatches;
use crate::core::search::query::QueryWeightMatchesIterator;
use crate::core::search::query::QueryWeightSs;
use crate::core::search::query::{
  QueryBase, QueryWeight, QueryWeightSsBulkScorer, QueryWeightSsScorer,
};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::ScorerEnum4;
use crate::core::search::scorer_supplier::ScorerSupplier;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::term_query::TermQuery;
use crate::core::search::weight::{DefaultBulkScorer, Weight};
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::impl_from_for_enum;
#[cfg(test)]
pub(crate) use crate::test_framework::core::search::multi_term::rewrite;
use std::rc::Rc;
use std::sync::Arc;

pub(crate) const BOOLEAN_REWRITE_TERM_COUNT_THRESHOLD: usize = 16;
/// Contains functionality shared by both
/// [`MultiTermQueryConstantScoreBlendedWrapper`](crate::core::search::multi_term_query_constant_score_blended_wrapper::MultiTermQueryConstantScoreBlendedWrapper) and
/// [`MultiTermQueryConstantScoreWrapper`](crate::core::search::multi_term_query_constant_score_wrapper::MultiTermQueryConstantScoreWrapper).
///
/// This is an internal implementation detail and is not intended to be used
/// or extended by users.
#[allow(dead_code)]
pub struct AbstractMultiTermQueryConstantScoreWrapper {}

pub struct RewritingWeight<Q> {
  score_mode: ScoreMode,
  q: Q,
  base: ConstantScoreWeight,
  sub: RewritingWeightBaseEnum,
}
impl<Q> RewritingWeight<Q>
where
  Q: MultiTermQuery,
  for<'a> QueryRef<'a>: From<&'a Q>,
{
  pub(crate) fn new(score: f32, score_mode: ScoreMode, q: Q, sub: RewritingWeightBaseEnum) -> Self {
    let base = ConstantScoreWeight::new(score);
    Self {
      score_mode,
      q,
      base,
      sub,
    }
  }
  fn collect_terms<TE>(
    field_doc_count: i32,
    terms_enum: &mut TE,
    terms: &mut Vec<TermAndState>,
  ) -> Result<bool>
  where
    TE: TermsEnum,
  {
    let threshold = std::cmp::min(BOOLEAN_REWRITE_TERM_COUNT_THRESHOLD, get_max_clause_count());
    terms.reserve(threshold);

    for _ in 0..threshold {
      let term = match terms_enum.next()? {
        Some(t) => t.into_owned(),
        None => return Ok(true),
      };

      let state = terms_enum.term_state()?;
      let doc_freq = terms_enum.doc_freq()?;
      let total_term_freq = terms_enum.total_term_freq()?;

      let term_and_state = TermAndState::new(term, state, doc_freq, total_term_freq);

      if field_doc_count == doc_freq {
        // If the term contains every document with a value for the field, we can ignore all
        // other terms:
        terms.clear();
        terms.push(term_and_state);
        return Ok(true);
      }

      terms.push(term_and_state);
    }

    Ok(terms_enum.next()?.is_none())
  }
}

impl<IRC, Q> SegmentCacheable<IRC> for RewritingWeight<Q>
where
  IRC: IndexReaderContext + 'static,
  Q: MultiTermQuery,
  for<'a> QueryRef<'a>: From<&'a Q>,
{
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}

impl<IRC, Q, SIM> Weight<IRC, SIM> for RewritingWeight<Q>
where
SIM: Similarity,

  IRC: IndexReaderContext + 'static,
  Q: MultiTermQuery,
  for<'a> QueryRef<'a>: From<&'a Q>,
  <Q as MultiTermQuery>::TermsEnum<<<IRC as IndexReaderContext>::LeafReader as LeafReader>::Terms>:
    'static,
  <Q as MultiTermQuery>::TermsEnum<
    Rc<<<IRC as IndexReaderContext>::LeafReader as LeafReader>::Terms>,
  >: 'static,
  for<'a> crate::core::search::query_matches::FieldMatchesSupplier<'a, IRC, SIM>: From<(&'a RewritingWeight<Q>, &'a LeafReaderContext<IRCLeafReader<IRC>>, i32, Rc<<IRCLeafReader<IRC> as LeafReader>::Terms>)>,
  for<'a> QueryWeightMatchesIterator<'a, IRCLeafReader<IRC>, SIM>: From<Box<crate::core::search::disjunction_matches_iterator::TermsEnumDisjunctionMatchesIterator<crate::core::index::terms_enum::TermsEnumWithUnsupportedPostingsAndAttributesWithEmpty<<<IRCLeafReader<IRC> as LeafReader>::Terms as crate::core::index::terms::Terms>::TermsEnum>, Q::TermsEnum<Rc<<IRCLeafReader<IRC> as LeafReader>::Terms>>>>>,
{
  fn matches<'a>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    _searcher: &'a IndexSearcher<IRC, SIM>,
  ) -> Result<Option<crate::core::search::query::QueryWeightMatches<'a, IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let field = self.q.get_field();
    let Some(terms) = context.reader().terms(field)? else {
      return Ok(None);
    };
    let terms = Rc::new(terms);
    for_field(field.to_owned(), (self, context, doc, terms).into())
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
    let scorer = self.scorer(context, searcher)?;
    self.base.explain(scorer, doc, self.q.to_string("")?)
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.q).into()
  }

  #[cfg(test)]
  type ScorerSupplier = crate::test_framework::core::search::multi_term::RewriteSupplier<Rc<<IRCLeafReader<IRC> as LeafReader>::Terms>>;
  #[cfg(not(test))]
  type ScorerSupplier = ScorerSupplierImpl<
    Rc<<IRCLeafReader<IRC> as LeafReader>::Terms>,
    Q::TermsEnum<Rc<<IRCLeafReader<IRC> as LeafReader>::Terms>>,
    Q,
  >;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let terms = match context.reader().terms(self.q.get_field())? {
      Some(t) => t,
      None => return Ok(None),
    };
    let terms = Rc::new(terms);
    let field_doc_count = terms.get_doc_count()?;
    let mut terms_enum = self.q.get_terms_enum(terms.clone())?;
    let mut collected_terms = Vec::new();

    let collect_result =
      Self::collect_terms(field_doc_count, &mut terms_enum, &mut collected_terms)?;

    let cost = if collect_result {
      if collected_terms.is_empty() {
        return Ok(None);
      }

      let mut sum_term_cost: i64 = 0;
      for collected_term in &collected_terms {
        sum_term_cost += collected_term.doc_freq as i64;
      }
      sum_term_cost
    } else {
      estimate_cost(&terms, self.q.get_terms_count())?
    };
    let v = Self::ScorerSupplier::new(
      cost,
      self.score_mode,
      terms,
      collected_terms,
      #[cfg(not(test))]
      terms_enum,
      #[cfg(test)]
      Box::new(terms_enum),
      self.base.score(),
      collect_result,
      self.q.get_field().to_string(),
      self.sub.clone(),
    );
    Ok(Some(v))
  }

  fn default_count(&self, context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<i32> {
    let reader = context.reader();
    if reader.has_deletions()? {
      return Ok(-1);
    }
    let Some(terms) = reader.terms(self.q.get_field())? else {
      return Ok(0);
    };
    let doc_count = terms.get_doc_count()?;
    if doc_count < 0 || terms.get_sum_doc_freq()? != i64::from(doc_count) {
      return Ok(-1);
    }

    // Each document with the field contributes to exactly one term's doc frequency.
    // Summing matching frequencies therefore counts the union without reading postings.
    let mut terms_enum = self.q.get_terms_enum(Rc::new(terms))?;
    let mut count = 0;
    while terms_enum.next()?.is_some() {
      count += terms_enum.doc_freq()?;
    }
    Ok(count)
  }
}
fn rewrite_as_boolean_query<IRC, SIM>(
  context: &LeafReaderContext<IRCLeafReader<IRC>>,
  collected_terms: Vec<TermAndState>,
  searcher: &IndexSearcher<IRC, SIM>,
  score_mode: &ScoreMode,
  score: f32,
  field: &str,
) -> Result<WeightOrDocIdSetIterator<IRC, DummyDISI, SIM>>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
  IndexSearcher<IRC, SIM>: Sync,
{
  let mut builder = Builder::new();

  for t in collected_terms {
    let mut term_states = TermStates::new(searcher.get_top_reader_context())?;
    let term = Term::new(field, t.term);
    term_states.register_with_stats(t.state, context.ord, t.doc_freq, t.total_term_freq);
    let tq = TermQuery::with_term_state(term, Some(Arc::new(term_states)));
    builder.add(tq, Occur::Should)?;
  }

  let bq = builder.build();
  let query = ConstantScoreQuery::new(bq);

  let rewritten = searcher.rewrite(query)?;
  let weight = rewritten.create_weight(searcher, score_mode, score)?;

  Ok(WeightOrDocIdSetIterator::from_weight(weight))
}
/// Estimate the cost. If the MTQ can provide its term count, we can do a better job
/// estimating.
/// Cost estimation reasoning is:
/// 1. If we don't know how many query terms there are, we assume that every term could be
///    in the MTQ and estimate the work as the total docs across all terms.
/// 2. If we know how many query terms there are...
///    2a. Assume every query term matches at least one document (queryTermsCount).
///    2b. Determine the total number of docs beyond the first one for each term.
///    That count provides a ceiling on the number of extra docs that could match beyond
///    that first one. (We omit the first since it's already been counted in 2a).
///    See: LUCENE-10207
pub(crate) fn estimate_cost<T>(terms: &T, query_terms_count: i64) -> Result<i64>
where
  T: Terms,
{
  let cost = if query_terms_count == -1 {
    terms.get_sum_doc_freq()?
  } else {
    let mut potential_extra_cost = terms.get_sum_doc_freq()?;
    let indexed_term_count = terms.size()?;
    if indexed_term_count != -1 {
      potential_extra_cost -= indexed_term_count;
    }
    query_terms_count + potential_extra_cost
  };
  Ok(cost)
}
pub trait RewritingWeightBase {
  type Iter<T>: DocIdSetIterator
  where
    T: Terms,
    TermsPosting<T>: 'static;
  /// Rewrite the query as either a [`Weight`] or a [`DocIdSetIterator`], wrapped in a
  /// [`WeightOrDocIdSetIterator`].
  ///
  /// Before this is called, the weight attempts to collect found terms up to a
  /// threshold. If fewer terms than the threshold are found, the query is rewritten
  /// into a [`BooleanQuery`](crate::core::search::boolean_query::BooleanQuery) and this method is not called. This is only called if it
  /// is determined that there are more found terms.
  ///
  /// When this method is invoked, `terms_enum` is positioned on the next
  /// "uncollected" term. Terms that were already collected are provided in
  /// `collected_terms`.
  #[allow(clippy::too_many_arguments)]
  fn rewrite_inner<T, TE, IRC, SIM>(
    &self,
    field_doc_count: i32,
    terms: &mut T,
    terms_enum: &mut TE,
    collected_terms: &[TermAndState],
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
    field: &str,
    score_mode: &ScoreMode,
    score: f32,
  ) -> Result<WeightOrDocIdSetIterator<IRC, Self::Iter<T>, SIM>>
  where
    SIM: Similarity,
    T: Terms,
    TE: rewrite::TermsEnum<PostingsEnum = TermsPosting<T>>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync;
}

#[derive(Clone)]
pub(crate) enum RewritingWeightBaseEnum {
  Blended(BlendedRewritingWeight),
  Standard(StandardRewritingWeight),
}
impl_from_for_enum!(
    RewritingWeightBaseEnum,
    BlendedRewritingWeight => Blended,
    StandardRewritingWeight => Standard,
);
pub struct ScorerSupplierImpl<T, TE, Q> {
  query_type: std::marker::PhantomData<fn() -> Q>,
  cost: i64,
  score_mode: ScoreMode,
  terms: T,
  collected_terms: Vec<TermAndState>,
  terms_enum: TE,
  score: f32,
  collect_result: bool,
  field: String,
  sub: RewritingWeightBaseEnum,
}
impl<T, TE, Q> ScorerSupplierImpl<T, TE, Q> {
  #[allow(clippy::too_many_arguments)]
  fn new(
    cost: i64,
    score_mode: ScoreMode,
    terms: T,
    collected_terms: Vec<TermAndState>,
    terms_enum: TE,
    score: f32,
    collect_result: bool,
    field: String,
    sub: RewritingWeightBaseEnum,
  ) -> Self {
    Self {
      query_type: std::marker::PhantomData,
      cost,
      score_mode,
      terms,
      collected_terms,
      terms_enum,
      score,
      collect_result,
      field,
      sub,
    }
  }
}

impl<IRC, T, TE, Q, SIM> ScorerSupplier<IRC, SIM> for ScorerSupplierImpl<T, TE, Q>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
  T: Terms<TermsEnum = <<IRCLeafReader<IRC> as LeafReader>::Terms as Terms>::TermsEnum>,
  TE: rewrite::TermsEnum<PostingsEnum = TermsPosting<T>>,
  TermsPosting<T>: 'static,
{
  type Scorer = ScorerEnum4<
    ConstantScoreDisiScorer<EmptyDISI>,
    QueryWeightSsScorer<IRC, SIM>,
    ConstantScoreDisiScorer<
      crate::core::search::disjunction_disi_approximation::DisjunctionDISIApproximation<
        ConstantScoreScorer<
          crate::core::search::constant_score_scorer::DisiState<
            crate::core::search::doc_id_set_iterator::DocIdSetIteratorEnum2<
              crate::core::util::doc_id_set_builder::OwnedDocIdSetBuilderIterator,
              TermsPosting<T>,
            >,
          >,
        >,
      >,
    >,
    ConstantScoreDisiScorer<crate::core::util::doc_id_set_builder::OwnedDocIdSetBuilderIterator>,
  >;
  type BulkScorer = BulkScorerEnum4<
    DefaultBulkScorer<ConstantScoreDisiScorer<EmptyDISI>>,
    QueryWeightSsBulkScorer<IRC, SIM>,
    DefaultBulkScorer<
      ConstantScoreDisiScorer<
        crate::core::search::disjunction_disi_approximation::DisjunctionDISIApproximation<
          ConstantScoreScorer<
            crate::core::search::constant_score_scorer::DisiState<
              crate::core::search::doc_id_set_iterator::DocIdSetIteratorEnum2<
                crate::core::util::doc_id_set_builder::OwnedDocIdSetBuilderIterator,
                TermsPosting<T>,
              >,
            >,
          >,
        >,
      >,
    >,
    DefaultBulkScorer<
      ConstantScoreDisiScorer<crate::core::util::doc_id_set_builder::OwnedDocIdSetBuilderIterator>,
    >,
  >;

  fn get(
    &mut self,
    _lead_cost: i64,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Scorer>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let s = match self.collect_result {
      true => {
        // ScorerSupplier is consumed once, so transfer the collected terms into the query.
        let v = rewrite_as_boolean_query(
          context,
          std::mem::take(&mut self.collected_terms),
          searcher,
          &self.score_mode,
          self.score,
          &self.field,
        )?;
        match v.weight {
          Some(weight) => match weight.scorer(context, searcher)? {
            Some(scorer) => ScorerEnum4::B(scorer),
            None => {
              let s = empty_scorer(self.score_mode, self.score);
              ScorerEnum4::A(s)
            },
          },
          None => return Err(LuceneError::illegal_state("weight is None")),
        }
      },
      false => match self.sub {
        RewritingWeightBaseEnum::Blended(ref b) => {
          let v = b.rewrite_inner(
            self.terms.get_doc_count()?,
            &mut self.terms,
            &mut self.terms_enum,
            self.collected_terms.as_slice(),
            context,
            searcher,
            &self.field,
            &self.score_mode,
            self.score,
          )?;
          match (v.weight, v.iterator) {
            (Some(weight), None) => match weight.scorer(context, searcher)? {
              Some(scorer) => ScorerEnum4::B(scorer),
              None => {
                let s = empty_scorer(self.score_mode, self.score);
                ScorerEnum4::A(s)
              },
            },
            (None, Some(iter)) => {
              ScorerEnum4::C(scorer_for_iterator(iter, self.score_mode, self.score))
            },
            _ => return Err(LuceneError::illegal_state("")),
          }
        },
        RewritingWeightBaseEnum::Standard(ref s) => {
          let v = s.rewrite_inner(
            self.terms.get_doc_count()?,
            &mut self.terms,
            &mut self.terms_enum,
            self.collected_terms.as_slice(),
            context,
            searcher,
            &self.field,
            &self.score_mode,
            self.score,
          )?;
          match (v.weight, v.iterator) {
            (Some(weight), None) => match weight.scorer(context, searcher)? {
              Some(scorer) => ScorerEnum4::B(scorer),
              None => {
                let s = empty_scorer(self.score_mode, self.score);
                ScorerEnum4::A(s)
              },
            },
            (None, Some(iter)) => {
              ScorerEnum4::D(scorer_for_iterator(iter, self.score_mode, self.score))
            },
            _ => return Err(LuceneError::illegal_state("")),
          }
        },
      },
    };
    Ok(s)
  }

  fn bulk_scorer(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::BulkScorer>>
  where
    <<T as Terms>::TermsEnum as TermsEnum>::PostingsEnum: 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let bs = match self.collect_result {
      true => {
        let v = rewrite_as_boolean_query(
          context,
          std::mem::take(&mut self.collected_terms),
          searcher,
          &self.score_mode,
          self.score,
          &self.field,
        )?;
        match v.weight {
          Some(weight) => match weight.bulk_scorer(context, searcher)? {
            Some(scorer) => BulkScorerEnum4::B(scorer),
            None => {
              let s = empty_scorer(self.score_mode, self.score);
              let v = DefaultBulkScorer::new(s);
              BulkScorerEnum4::A(v)
            },
          },
          None => return Err(LuceneError::illegal_state("weight is None")),
        }
      },
      false => match self.sub {
        RewritingWeightBaseEnum::Blended(ref b) => {
          let v = b.rewrite_inner(
            self.terms.get_doc_count()?,
            &mut self.terms,
            &mut self.terms_enum,
            self.collected_terms.as_slice(),
            context,
            searcher,
            &self.field,
            &self.score_mode,
            self.score,
          )?;
          match (v.weight, v.iterator) {
            (Some(weight), None) => match weight.bulk_scorer(context, searcher)? {
              Some(scorer) => BulkScorerEnum4::B(scorer),
              None => {
                let s = empty_scorer(self.score_mode, self.score);
                let v = DefaultBulkScorer::new(s);
                BulkScorerEnum4::A(v)
              },
            },
            (None, Some(iter)) => {
              let s = ConstantScoreScorer::from_disi(self.score, self.score_mode, iter);
              let v = DefaultBulkScorer::new(s);
              BulkScorerEnum4::C(v)
            },
            _ => return Err(LuceneError::illegal_state("")),
          }
        },
        RewritingWeightBaseEnum::Standard(ref s) => {
          let v = s.rewrite_inner(
            self.terms.get_doc_count()?,
            &mut self.terms,
            &mut self.terms_enum,
            self.collected_terms.as_slice(),
            context,
            searcher,
            &self.field,
            &self.score_mode,
            self.score,
          )?;
          match (v.weight, v.iterator) {
            (Some(weight), None) => match weight.bulk_scorer(context, searcher)? {
              Some(scorer) => BulkScorerEnum4::B(scorer),
              None => {
                let s = empty_scorer(self.score_mode, self.score);
                let v = DefaultBulkScorer::new(s);
                BulkScorerEnum4::A(v)
              },
            },
            (None, Some(iter)) => {
              let s = ConstantScoreScorer::from_disi(self.score, self.score_mode, iter);
              let v = DefaultBulkScorer::new(s);
              BulkScorerEnum4::D(v)
            },
            _ => return Err(LuceneError::illegal_state("")),
          }
        },
      },
    };
    Ok(Some(bs))
  }

  fn cost(
    &mut self,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i64>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(self.cost)
  }
}
fn empty_scorer(score_mode: ScoreMode, score: f32) -> ConstantScoreDisiScorer<EmptyDISI> {
  ConstantScoreScorer::from_disi(score, score_mode, EmptyDISI::default())
}
fn scorer_for_iterator<D>(
  iterator: D,
  score_mode: ScoreMode,
  score: f32,
) -> ConstantScoreDisiScorer<D>
where
  D: DocIdSetIterator,
{
  ConstantScoreScorer::from_disi(score, score_mode, iterator)
}
pub(crate) struct TermAndState {
  pub(crate) term: BytesRef<Vec<u8>>,
  pub(crate) state: TermStateEnum,
  pub(crate) doc_freq: i32,
  pub(crate) total_term_freq: i64,
}

impl TermAndState {
  pub(crate) fn new(
    term: BytesRef<Vec<u8>>,
    state: TermStateEnum,
    doc_freq: i32,
    total_term_freq: i64,
  ) -> Self {
    Self {
      term,
      state,
      doc_freq,
      total_term_freq,
    }
  }
}
pub(crate) struct WeightOrDocIdSetIterator<
  IRC: IndexReaderContext + 'static,
  D,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: Similarity,
{
  pub(crate) weight: Option<QueryWeight<IRC, SIM>>,
  pub(crate) iterator: Option<D>,
}

impl<IRC, D, SIM> WeightOrDocIdSetIterator<IRC, D, SIM>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
  D: DocIdSetIterator,
{
  pub(crate) fn from_weight(weight: QueryWeight<IRC, SIM>) -> Self {
    Self {
      weight: Some(weight),
      iterator: None,
    }
  }

  pub(crate) fn from_iterator(iterator: D) -> Self {
    Self {
      weight: None,
      iterator: Some(iterator),
    }
  }
}

impl<Q: MultiTermQuery> RewritingWeight<Q> {
  pub(crate) fn matches_iterator<'a, IRC: IndexReaderContext + 'static, SIM>(&'a self, context: &'a LeafReaderContext<IRCLeafReader<IRC>>, doc: i32, terms: Rc<<IRCLeafReader<IRC> as LeafReader>::Terms>) -> Result<Option<crate::core::search::query::QueryWeightMatchesIterator<'a, IRCLeafReader<IRC>, SIM>>>
  where
SIM: Similarity,
 QueryWeightMatchesIterator<'a, IRCLeafReader<IRC>, SIM>: From<Box<crate::core::search::disjunction_matches_iterator::TermsEnumDisjunctionMatchesIterator<crate::core::index::terms_enum::TermsEnumWithUnsupportedPostingsAndAttributesWithEmpty<<<IRCLeafReader<IRC> as LeafReader>::Terms as crate::core::index::terms::Terms>::TermsEnum>, Q::TermsEnum<Rc<<IRCLeafReader<IRC> as LeafReader>::Terms>>>>>
  {
    let field = self.q.get_field();
    let terms_enum = self.q.get_terms_enum(terms)?;
    from_terms_enum(context, doc, Arc::new(self.q.to_query()), field, terms_enum)
      .map(|value| value.map(|iterator| Box::new(iterator).into()))
  }
}

/// Weight returned by the actual branches of this query factory.
pub enum MultiTermRewritingWeight {
  Prefix(RewritingWeight<crate::core::search::prefix_query::PrefixQuery>),
  TermRange(RewritingWeight<crate::core::search::term_range_query::TermRangeQuery>),
  Automaton(RewritingWeight<crate::core::search::automaton_query::AutomatonQuery>),
  Fuzzy(RewritingWeight<crate::core::search::fuzzy_query::FuzzyQuery>),
  TermInSet(RewritingWeight<crate::core::search::term_in_set_query::TermInSetQuery>),
  Wildcard(RewritingWeight<crate::core::search::wildcard_query::WildcardQuery>),
  Regexp(RewritingWeight<crate::core::search::regexp_query::RegexpQuery>),
  #[cfg(test)]
  BoostChecking(
    RewritingWeight<crate::test_framework::core::search::multi_term::BoostCheckingQuery>,
  ),
  #[cfg(test)]
  DumbPrefix(RewritingWeight<crate::test_framework::core::search::multi_term::DumbPrefixQuery>),
  #[cfg(test)]
  DumbRegexp(RewritingWeight<crate::test_framework::core::search::multi_term::DumbRegexpQuery>),
}
impl<IRC: IndexReaderContext + 'static> SegmentCacheable<IRC> for MultiTermRewritingWeight {
  fn is_cacheable(&self, context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    match self {
      Self::Prefix(inner) => SegmentCacheable::<IRC>::is_cacheable(inner, context),
      Self::TermRange(inner) => SegmentCacheable::<IRC>::is_cacheable(inner, context),
      Self::Automaton(inner) => SegmentCacheable::<IRC>::is_cacheable(inner, context),
      Self::Fuzzy(inner) => SegmentCacheable::<IRC>::is_cacheable(inner, context),
      Self::TermInSet(inner) => SegmentCacheable::<IRC>::is_cacheable(inner, context),
      Self::Wildcard(inner) => SegmentCacheable::<IRC>::is_cacheable(inner, context),
      Self::Regexp(inner) => SegmentCacheable::<IRC>::is_cacheable(inner, context),
      #[cfg(test)]
      Self::BoostChecking(inner) => SegmentCacheable::<IRC>::is_cacheable(inner, context),
      #[cfg(test)]
      Self::DumbPrefix(inner) => SegmentCacheable::<IRC>::is_cacheable(inner, context),
      #[cfg(test)]
      Self::DumbRegexp(inner) => SegmentCacheable::<IRC>::is_cacheable(inner, context),
    }
  }
}
impl<IRC: IndexReaderContext + 'static, SIM> Weight<IRC, SIM> for MultiTermRewritingWeight
where
  SIM: Similarity,
{
  type ScorerSupplier = QueryWeightSs<IRC, SIM>;
  fn matches<'a>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &'a IndexSearcher<IRC, SIM>,
  ) -> Result<Option<QueryWeightMatches<'a, IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Prefix(inner) => Weight::<IRC, SIM>::matches(inner, context, doc, searcher),
      Self::TermRange(inner) => Weight::<IRC, SIM>::matches(inner, context, doc, searcher),
      Self::Automaton(inner) => Weight::<IRC, SIM>::matches(inner, context, doc, searcher),
      Self::Fuzzy(inner) => Weight::<IRC, SIM>::matches(inner, context, doc, searcher),
      Self::TermInSet(inner) => Weight::<IRC, SIM>::matches(inner, context, doc, searcher),
      Self::Wildcard(inner) => Weight::<IRC, SIM>::matches(inner, context, doc, searcher),
      Self::Regexp(inner) => Weight::<IRC, SIM>::matches(inner, context, doc, searcher),
      #[cfg(test)]
      Self::BoostChecking(inner) => Weight::<IRC, SIM>::matches(inner, context, doc, searcher),
      #[cfg(test)]
      Self::DumbPrefix(inner) => Weight::<IRC, SIM>::matches(inner, context, doc, searcher),
      #[cfg(test)]
      Self::DumbRegexp(inner) => Weight::<IRC, SIM>::matches(inner, context, doc, searcher),
    }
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
    match self {
      Self::Prefix(inner) => Weight::<IRC, SIM>::explain(inner, context, doc, searcher),
      Self::TermRange(inner) => Weight::<IRC, SIM>::explain(inner, context, doc, searcher),
      Self::Automaton(inner) => Weight::<IRC, SIM>::explain(inner, context, doc, searcher),
      Self::Fuzzy(inner) => Weight::<IRC, SIM>::explain(inner, context, doc, searcher),
      Self::TermInSet(inner) => Weight::<IRC, SIM>::explain(inner, context, doc, searcher),
      Self::Wildcard(inner) => Weight::<IRC, SIM>::explain(inner, context, doc, searcher),
      Self::Regexp(inner) => Weight::<IRC, SIM>::explain(inner, context, doc, searcher),
      #[cfg(test)]
      Self::BoostChecking(inner) => Weight::<IRC, SIM>::explain(inner, context, doc, searcher),
      #[cfg(test)]
      Self::DumbPrefix(inner) => Weight::<IRC, SIM>::explain(inner, context, doc, searcher),
      #[cfg(test)]
      Self::DumbRegexp(inner) => Weight::<IRC, SIM>::explain(inner, context, doc, searcher),
    }
  }
  fn get_query(&self) -> QueryRef<'_> {
    match self {
      Self::Prefix(inner) => Weight::<IRC, SIM>::get_query(inner),
      Self::TermRange(inner) => Weight::<IRC, SIM>::get_query(inner),
      Self::Automaton(inner) => Weight::<IRC, SIM>::get_query(inner),
      Self::Fuzzy(inner) => Weight::<IRC, SIM>::get_query(inner),
      Self::TermInSet(inner) => Weight::<IRC, SIM>::get_query(inner),
      Self::Wildcard(inner) => Weight::<IRC, SIM>::get_query(inner),
      Self::Regexp(inner) => Weight::<IRC, SIM>::get_query(inner),
      #[cfg(test)]
      Self::BoostChecking(inner) => Weight::<IRC, SIM>::get_query(inner),
      #[cfg(test)]
      Self::DumbPrefix(inner) => Weight::<IRC, SIM>::get_query(inner),
      #[cfg(test)]
      Self::DumbRegexp(inner) => Weight::<IRC, SIM>::get_query(inner),
    }
  }
  fn scorer(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<QueryWeightSsScorer<IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Prefix(inner) => Weight::<IRC, SIM>::scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsScorer::<IRC, SIM>::new)),
      Self::TermRange(inner) => Weight::<IRC, SIM>::scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsScorer::<IRC, SIM>::new)),
      Self::Automaton(inner) => Weight::<IRC, SIM>::scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsScorer::<IRC, SIM>::new)),
      Self::Fuzzy(inner) => Weight::<IRC, SIM>::scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsScorer::<IRC, SIM>::new)),
      Self::TermInSet(inner) => Weight::<IRC, SIM>::scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsScorer::<IRC, SIM>::new)),
      Self::Wildcard(inner) => Weight::<IRC, SIM>::scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsScorer::<IRC, SIM>::new)),
      Self::Regexp(inner) => Weight::<IRC, SIM>::scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsScorer::<IRC, SIM>::new)),
      #[cfg(test)]
      Self::BoostChecking(inner) => Weight::<IRC, SIM>::scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsScorer::<IRC, SIM>::new)),
      #[cfg(test)]
      Self::DumbPrefix(inner) => Weight::<IRC, SIM>::scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsScorer::<IRC, SIM>::new)),
      #[cfg(test)]
      Self::DumbRegexp(inner) => Weight::<IRC, SIM>::scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsScorer::<IRC, SIM>::new)),
    }
  }
  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Prefix(inner) => Weight::<IRC, SIM>::scorer_supplier(inner, context, searcher)
        .map(|supplier| supplier.map(Into::into)),
      Self::TermRange(inner) => Weight::<IRC, SIM>::scorer_supplier(inner, context, searcher)
        .map(|supplier| supplier.map(Into::into)),
      Self::Automaton(inner) => Weight::<IRC, SIM>::scorer_supplier(inner, context, searcher)
        .map(|supplier| supplier.map(Into::into)),
      Self::Fuzzy(inner) => Weight::<IRC, SIM>::scorer_supplier(inner, context, searcher)
        .map(|supplier| supplier.map(Into::into)),
      Self::TermInSet(inner) => Weight::<IRC, SIM>::scorer_supplier(inner, context, searcher)
        .map(|supplier| supplier.map(Into::into)),
      Self::Wildcard(inner) => Weight::<IRC, SIM>::scorer_supplier(inner, context, searcher)
        .map(|supplier| supplier.map(Into::into)),
      Self::Regexp(inner) => Weight::<IRC, SIM>::scorer_supplier(inner, context, searcher)
        .map(|supplier| supplier.map(Into::into)),
      #[cfg(test)]
      Self::BoostChecking(inner) => Weight::<IRC, SIM>::scorer_supplier(inner, context, searcher)
        .map(|supplier| supplier.map(Into::into)),
      #[cfg(test)]
      Self::DumbPrefix(inner) => Weight::<IRC, SIM>::scorer_supplier(inner, context, searcher)
        .map(|supplier| supplier.map(Into::into)),
      #[cfg(test)]
      Self::DumbRegexp(inner) => Weight::<IRC, SIM>::scorer_supplier(inner, context, searcher)
        .map(|supplier| supplier.map(Into::into)),
    }
  }
  fn bulk_scorer(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<QueryWeightSsBulkScorer<IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Prefix(inner) => Weight::<IRC, SIM>::bulk_scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsBulkScorer::<IRC, SIM>::new)),
      Self::TermRange(inner) => Weight::<IRC, SIM>::bulk_scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsBulkScorer::<IRC, SIM>::new)),
      Self::Automaton(inner) => Weight::<IRC, SIM>::bulk_scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsBulkScorer::<IRC, SIM>::new)),
      Self::Fuzzy(inner) => Weight::<IRC, SIM>::bulk_scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsBulkScorer::<IRC, SIM>::new)),
      Self::TermInSet(inner) => Weight::<IRC, SIM>::bulk_scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsBulkScorer::<IRC, SIM>::new)),
      Self::Wildcard(inner) => Weight::<IRC, SIM>::bulk_scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsBulkScorer::<IRC, SIM>::new)),
      Self::Regexp(inner) => Weight::<IRC, SIM>::bulk_scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsBulkScorer::<IRC, SIM>::new)),
      #[cfg(test)]
      Self::BoostChecking(inner) => Weight::<IRC, SIM>::bulk_scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsBulkScorer::<IRC, SIM>::new)),
      #[cfg(test)]
      Self::DumbPrefix(inner) => Weight::<IRC, SIM>::bulk_scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsBulkScorer::<IRC, SIM>::new)),
      #[cfg(test)]
      Self::DumbRegexp(inner) => Weight::<IRC, SIM>::bulk_scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsBulkScorer::<IRC, SIM>::new)),
    }
  }
  fn count(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i32>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Prefix(inner) => Weight::<IRC, SIM>::count(inner, context, searcher),
      Self::TermRange(inner) => Weight::<IRC, SIM>::count(inner, context, searcher),
      Self::Automaton(inner) => Weight::<IRC, SIM>::count(inner, context, searcher),
      Self::Fuzzy(inner) => Weight::<IRC, SIM>::count(inner, context, searcher),
      Self::TermInSet(inner) => Weight::<IRC, SIM>::count(inner, context, searcher),
      Self::Wildcard(inner) => Weight::<IRC, SIM>::count(inner, context, searcher),
      Self::Regexp(inner) => Weight::<IRC, SIM>::count(inner, context, searcher),
      #[cfg(test)]
      Self::BoostChecking(inner) => Weight::<IRC, SIM>::count(inner, context, searcher),
      #[cfg(test)]
      Self::DumbPrefix(inner) => Weight::<IRC, SIM>::count(inner, context, searcher),
      #[cfg(test)]
      Self::DumbRegexp(inner) => Weight::<IRC, SIM>::count(inner, context, searcher),
    }
  }
  fn default_count(&self, context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<i32> {
    match self {
      Self::Prefix(inner) => Weight::<IRC, SIM>::default_count(inner, context),
      Self::TermRange(inner) => Weight::<IRC, SIM>::default_count(inner, context),
      Self::Automaton(inner) => Weight::<IRC, SIM>::default_count(inner, context),
      Self::Fuzzy(inner) => Weight::<IRC, SIM>::default_count(inner, context),
      Self::TermInSet(inner) => Weight::<IRC, SIM>::default_count(inner, context),
      Self::Wildcard(inner) => Weight::<IRC, SIM>::default_count(inner, context),
      Self::Regexp(inner) => Weight::<IRC, SIM>::default_count(inner, context),
      #[cfg(test)]
      Self::BoostChecking(inner) => Weight::<IRC, SIM>::default_count(inner, context),
      #[cfg(test)]
      Self::DumbPrefix(inner) => Weight::<IRC, SIM>::default_count(inner, context),
      #[cfg(test)]
      Self::DumbRegexp(inner) => Weight::<IRC, SIM>::default_count(inner, context),
    }
  }
  fn is_cache_wrapper(&self) -> bool {
    match self {
      Self::Prefix(inner) => Weight::<IRC, SIM>::is_cache_wrapper(inner),
      Self::TermRange(inner) => Weight::<IRC, SIM>::is_cache_wrapper(inner),
      Self::Automaton(inner) => Weight::<IRC, SIM>::is_cache_wrapper(inner),
      Self::Fuzzy(inner) => Weight::<IRC, SIM>::is_cache_wrapper(inner),
      Self::TermInSet(inner) => Weight::<IRC, SIM>::is_cache_wrapper(inner),
      Self::Wildcard(inner) => Weight::<IRC, SIM>::is_cache_wrapper(inner),
      Self::Regexp(inner) => Weight::<IRC, SIM>::is_cache_wrapper(inner),
      #[cfg(test)]
      Self::BoostChecking(inner) => Weight::<IRC, SIM>::is_cache_wrapper(inner),
      #[cfg(test)]
      Self::DumbPrefix(inner) => Weight::<IRC, SIM>::is_cache_wrapper(inner),
      #[cfg(test)]
      Self::DumbRegexp(inner) => Weight::<IRC, SIM>::is_cache_wrapper(inner),
    }
  }
  fn into_inner_weight(self: Box<Self>) -> Option<QueryWeight<IRC, SIM>> {
    match *self {
      Self::Prefix(_) => None,
      Self::TermRange(_) => None,
      Self::Automaton(_) => None,
      Self::Fuzzy(_) => None,
      Self::TermInSet(_) => None,
      Self::Wildcard(_) => None,
      Self::Regexp(_) => None,
      #[cfg(test)]
      Self::BoostChecking(_) => None,
      #[cfg(test)]
      Self::DumbPrefix(_) => None,
      #[cfg(test)]
      Self::DumbRegexp(_) => None,
    }
  }
  #[cfg(test)]
  fn as_any(&mut self) -> &mut dyn std::any::Any {
    match self {
      Self::Prefix(inner) => Weight::<IRC, SIM>::as_any(inner),
      Self::TermRange(inner) => Weight::<IRC, SIM>::as_any(inner),
      Self::Automaton(inner) => Weight::<IRC, SIM>::as_any(inner),
      Self::Fuzzy(inner) => Weight::<IRC, SIM>::as_any(inner),
      Self::TermInSet(inner) => Weight::<IRC, SIM>::as_any(inner),
      Self::Wildcard(inner) => Weight::<IRC, SIM>::as_any(inner),
      Self::Regexp(inner) => Weight::<IRC, SIM>::as_any(inner),
      #[cfg(test)]
      Self::BoostChecking(inner) => Weight::<IRC, SIM>::as_any(inner),
      #[cfg(test)]
      Self::DumbPrefix(inner) => Weight::<IRC, SIM>::as_any(inner),
      #[cfg(test)]
      Self::DumbRegexp(inner) => Weight::<IRC, SIM>::as_any(inner),
    }
  }
}
impl<IRC: IndexReaderContext + 'static, SIM> From<MultiTermRewritingWeight>
  for QueryWeight<IRC, SIM>
where
  SIM: Similarity,
{
  fn from(value: MultiTermRewritingWeight) -> Self {
    match value {
      MultiTermRewritingWeight::Prefix(inner) => inner.into(),
      MultiTermRewritingWeight::TermRange(inner) => inner.into(),
      MultiTermRewritingWeight::Automaton(inner) => inner.into(),
      MultiTermRewritingWeight::Fuzzy(inner) => inner.into(),
      MultiTermRewritingWeight::TermInSet(inner) => inner.into(),
      MultiTermRewritingWeight::Wildcard(inner) => inner.into(),
      MultiTermRewritingWeight::Regexp(inner) => inner.into(),
      #[cfg(test)]
      MultiTermRewritingWeight::BoostChecking(inner) => inner.into(),
      #[cfg(test)]
      MultiTermRewritingWeight::DumbPrefix(inner) => inner.into(),
      #[cfg(test)]
      MultiTermRewritingWeight::DumbRegexp(inner) => inner.into(),
    }
  }
}
