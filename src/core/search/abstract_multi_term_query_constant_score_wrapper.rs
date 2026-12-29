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
#[cfg(test)]
use crate::core::index::BytesRefValueEnum;
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
#[cfg(test)]
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::index::term_states::{TermStateEnum, TermStates};
use crate::core::index::terms::{Terms, TermsPosting};
#[cfg(not(test))]
pub(crate) use crate::core::index::terms_enum as rewrite;
#[cfg(not(test))]
use crate::core::index::terms_enum::TermsEnum;
use crate::core::index::{BytesRef, BytesRefValue};
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::bulk_scorer::BulkScorerEnum3;
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::constant_score_scorer::ConstantScoreDisiScorer;
use crate::core::search::constant_score_scorer::ConstantScoreScorer;
use crate::core::search::constant_score_weight::ConstantScoreWeight;
use crate::core::search::disjunction_matches_iterator::from_terms_enum;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, EmptyDISI};
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::{IndexSearcher, get_max_clause_count};
use crate::core::search::matches_utils::for_field;
#[cfg(test)]
use crate::core::search::multi_term_query::dispatch_multi_term_query;
use crate::core::search::multi_term_query::{MultiTermQuery, MultiTermQuerySet};
use crate::core::search::query::QueryRef;
use crate::core::search::query::QueryWeightMatches;
use crate::core::search::query::QueryWeightMatchesIterator;
use crate::core::search::query::{
  QueryBase, QueryWeight, QueryWeightSsBulkScorer, QueryWeightSsScorer,
};
use crate::core::search::query_matches::FieldMatchesSupplier;
#[cfg(not(test))]
use crate::core::search::query_matches::RewriteIterator;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::ScorerEnum3;
use crate::core::search::scorer_supplier::ScorerSupplier;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::term_query::TermQuery;
use crate::core::search::weight::{DefaultBulkScorer, Weight};
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::error::lucene_error::Result;
#[cfg(test)]
pub(crate) use crate::test_framework::core::search::multi_term::rewrite;
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

// Multi-term queries matching 16 terms or fewer run as a regular disjunction.
pub(crate) const BOOLEAN_REWRITE_TERM_COUNT_THRESHOLD: usize = 16;

/// Shared state and operations of the standard and blended constant-score rewrites.
///
/// This internal implementation is not an extension point for custom queries.
#[derive(Clone)]
pub struct AbstractMultiTermQueryConstantScoreWrapper {
  pub(super) query: MultiTermQuerySet,
  id: Identity,
}

impl AbstractMultiTermQueryConstantScoreWrapper {
  pub(super) fn new(query: MultiTermQuerySet) -> Self {
    Self {
      query,
      id: Identity::new(),
    }
  }
}

impl Accountable for AbstractMultiTermQueryConstantScoreWrapper {
  fn ram_bytes_used(&self) -> Result<i64> {
    // The enum is stored inline. Each query accounts for its own retained storage.
    Ok((size_of::<Self>() as i64).saturating_add(self.query.ram_bytes_used()?))
  }
}

impl AbstractMultiTermQueryConstantScoreWrapper {
  pub(super) fn to_string(&self, field: &str) -> Result<String> {
    // Display the wrapped multi-term query without introducing a separate filter boost.
    self.query.to_string(field)
  }
}

impl PartialEq for AbstractMultiTermQueryConstantScoreWrapper {
  fn eq(&self, other: &Self) -> bool {
    self.query == other.query
  }
}

impl Eq for AbstractMultiTermQueryConstantScoreWrapper {}

impl Hash for AbstractMultiTermQueryConstantScoreWrapper {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.query.hash(state);
  }
}

impl AbstractMultiTermQueryConstantScoreWrapper {
  /// Borrows the wrapped multi-term query.
  pub(super) fn get_query(&self) -> &MultiTermQuerySet {
    &self.query
  }

  /// Returns the field searched by the wrapped query.
  pub(super) fn get_field(&self) -> &str {
    self.query.get_field()
  }

  pub(super) fn visit<QV: QueryVisitor>(
    &self,
    visitor: &mut QV,
    wrapper: QueryRef<'_>,
  ) -> Result<()> {
    if visitor.accept_field(self.get_field()) {
      self
        .query
        .visit(&mut visitor.get_sub_visitor(Occur::Filter, wrapper))?;
    }
    Ok(())
  }
}

impl HasIdentity for AbstractMultiTermQueryConstantScoreWrapper {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Debug for AbstractMultiTermQueryConstantScoreWrapper {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

pub struct TermAndState {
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

pub enum WeightOrDocIdSetIterator<IRC: IndexReaderContext + 'static, D, SIM: Similarity> {
  Weight(QueryWeight<IRC, SIM>),
  Iterator(D),
}

pub trait RewritingWeightBase {
  type Iter<T>: DocIdSetIterator + 'static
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
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    field_doc_count: i32,
    terms: &mut T,
    terms_enum: &mut TE,
    collected_terms: &[TermAndState],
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

pub struct RewritingWeight<Q, R> {
  q: Q,
  score_mode: ScoreMode,
  base: ConstantScoreWeight,
  rewrite: R,
}

impl<Q, R> RewritingWeight<Q, R> {
  pub(super) fn new(q: Q, boost: f32, score_mode: ScoreMode, rewrite: R) -> Self {
    Self {
      q,
      score_mode,
      base: ConstantScoreWeight::new(boost),
      rewrite,
    }
  }

  fn rewrite_as_boolean_query<IRC, SIM, D>(
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    collected_terms: Vec<TermAndState>,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    score: f32,
    field: &str,
  ) -> Result<WeightOrDocIdSetIterator<IRC, D, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let mut builder = Builder::new();

    for t in collected_terms {
      let mut term_states = TermStates::new(searcher.get_top_reader_context())?;
      term_states.register_with_stats(t.state, context.ord, t.doc_freq, t.total_term_freq);
      let term = Term::new(field, t.term);
      let tq = TermQuery::with_term_state(term, Some(Arc::new(term_states)));
      builder.add(tq, Occur::Should)?;
    }

    let bq = builder.build();
    let query = ConstantScoreQuery::new(bq);

    let rewritten = searcher.rewrite(query)?;
    let weight = rewritten.create_weight(searcher, score_mode, score)?;

    Ok(WeightOrDocIdSetIterator::Weight(weight))
  }

  fn collect_terms<TE>(
    field_doc_count: i32,
    terms_enum: &mut TE,
    terms: &mut Vec<TermAndState>,
  ) -> Result<bool>
  where
    TE: rewrite::TermsEnum,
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
}

// Keep one rewrite algorithm while tests share a weight across concrete query kinds.
macro_rules! impl_rewriting_weight {
  ([$($generic:ident),*] $query:ty, $context:ident [$($query_bounds:tt)*]) => {
    impl<$context, $($generic,)* R, SIM> Weight<$context, SIM> for RewritingWeight<$query, R>
    where
      SIM: Similarity,
      $context: IndexReaderContext + 'static,
      R: RewritingWeightBase + Copy,
      $($query_bounds)*
      for<'a> FieldMatchesSupplier<'a, $context, SIM>: From<(
        &'a Self,
        &'a LeafReaderContext<IRCLeafReader<$context>>,
        i32,
        Rc<<IRCLeafReader<$context> as LeafReader>::Terms>,
      )>,
    {
      fn matches<'a>(
        &'a self,
        context: &'a LeafReaderContext<IRCLeafReader<$context>>,
        doc: i32,
        _searcher: &'a IndexSearcher<$context, SIM>,
      ) -> Result<Option<QueryWeightMatches<'a, $context, SIM>>>
      where
        IndexSearcher<$context, SIM>: Sync,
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
        context: &LeafReaderContext<IRCLeafReader<$context>>,
        doc: i32,
        searcher: &IndexSearcher<$context, SIM>,
      ) -> Result<Explanation>
      where
        IndexSearcher<$context, SIM>: Sync,
      {
        let scorer = self.scorer(context, searcher)?;
        self.base.explain(scorer, doc, self.q.to_string("")?)
      }

      #[cfg(not(test))]
      fn get_query(&self) -> QueryRef<'_> {
        (&self.q).into()
      }

      #[cfg(test)]
      fn get_query(&self) -> QueryRef<'_> {
        dispatch_multi_term_query!(&self.q, |query| query.into())
      }

      #[cfg(test)]
      type ScorerSupplier = crate::test_framework::core::search::multi_term::RewriteSupplier<
        Rc<<IRCLeafReader<$context> as LeafReader>::Terms>,
        R,
      >;
      #[cfg(not(test))]
      type ScorerSupplier = ScorerSupplierImpl<
        Rc<<IRCLeafReader<$context> as LeafReader>::Terms>,
        <$query as MultiTermQuery>::TermsEnum<Rc<<IRCLeafReader<$context> as LeafReader>::Terms>>,
        $query,
        R,
      >;

      fn scorer_supplier(
        &self,
        context: &LeafReaderContext<IRCLeafReader<$context>>,
        _searcher: &IndexSearcher<$context, SIM>,
      ) -> Result<Option<Self::ScorerSupplier>>
      where
        IndexSearcher<$context, SIM>: Sync,
      {
        let terms = match context.reader().terms(self.q.get_field())? {
          Some(t) => t,
          None => return Ok(None),
        };
        let terms = Rc::new(terms);
        let field_doc_count = terms.get_doc_count()?;
        #[cfg(not(test))]
        let mut terms_enum = self.q.get_terms_enum(terms.clone())?;
        #[cfg(test)]
        let mut terms_enum = test_query_cursor(&self.q, terms.clone())?;
        let mut collected_terms = Vec::new();

        let collect_result =
          Self::collect_terms(field_doc_count, &mut terms_enum, &mut collected_terms)?;

        let cost = if collect_result {
          // Return None if no query terms were present in the segment.
          if collected_terms.is_empty() {
            return Ok(None);
          }

          // Estimate the Boolean query's cost here and defer rewriting until get() or bulk_scorer().
          let mut sum_term_cost: i64 = 0;
          for collected_term in &collected_terms {
            sum_term_cost += collected_term.doc_freq as i64;
          }
          sum_term_cost
        } else {
          #[cfg(not(test))]
          let query_terms_count = self.q.get_terms_count();
          #[cfg(test)]
          let query_terms_count = dispatch_multi_term_query!(&self.q, |query| MultiTermQuery::get_terms_count(query));
          Self::estimate_cost(&terms, query_terms_count)?
        };
        let v = Self::ScorerSupplier::new(
          cost,
          self.score_mode,
          terms,
          collected_terms,
          terms_enum,
          self.base.score(),
          collect_result,
          self.q.get_field().to_string(),
          self.rewrite,
        );
        Ok(Some(v))
      }

      fn default_count(&self, context: &LeafReaderContext<IRCLeafReader<$context>>) -> Result<i32> {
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
        #[cfg(not(test))]
        let mut terms_enum = self.q.get_terms_enum(Rc::new(terms))?;
        #[cfg(test)]
        let mut terms_enum = test_query_cursor(&self.q, Rc::new(terms))?;
        let mut count = 0;
        #[cfg(test)]
        use rewrite::TermsEnum as _;
        while terms_enum.next()?.is_some() {
          count += terms_enum.doc_freq()?;
        }
        Ok(count)
      }
    }
  };
}

#[cfg(not(test))]
impl_rewriting_weight!([Q] Q, IRC [
  Q: MultiTermQuery,
  for<'a> QueryRef<'a>: From<&'a Q>,
  Q::TermsEnum<Rc<<IRCLeafReader<IRC> as LeafReader>::Terms>>: 'static,
]);
#[cfg(test)]
impl_rewriting_weight!([] MultiTermQuerySet, IRC []);

#[cfg(not(test))]
impl<Q: MultiTermQuery, R> RewritingWeight<Q, R> {
  pub(crate) fn matches_iterator<'a, IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    terms: Rc<<IRCLeafReader<IRC> as LeafReader>::Terms>,
  ) -> Result<Option<QueryWeightMatchesIterator<'a, IRCLeafReader<IRC>, SIM>>>
  where
    QueryWeightMatchesIterator<'a, IRCLeafReader<IRC>, SIM>:
      From<Box<RewriteIterator<IRCLeafReader<IRC>, Q>>>,
  {
    let field = self.q.get_field();
    let terms_enum = self.q.get_terms_enum(terms)?;
    from_terms_enum(context, doc, Arc::new(self.q.to_query()), field, terms_enum)
      .map(|value| value.map(|iterator| Box::new(iterator).into()))
  }
}

#[cfg(test)]
type TestQueryCursor<T> = Box<dyn rewrite::TermsEnum<PostingsEnum = TermsPosting<T>>>;

#[cfg(test)]
fn test_query_cursor<T>(query: &MultiTermQuerySet, terms: T) -> Result<TestQueryCursor<T>>
where
  T: Terms + Clone + 'static,
  T::TermsEnum: 'static,
  T::IntersectIter: 'static,
{
  dispatch_multi_term_query!(query, |query| {
    let cursor: TestQueryCursor<T> = Box::new(query.get_terms_enum(terms)?);
    Ok(cursor)
  })
}

#[cfg(test)]
pub(crate) struct TestRewriteMatchesCursor<P: PostingsEnum>(
  Box<dyn rewrite::TermsEnum<PostingsEnum = P>>,
);

#[cfg(test)]
impl<P: PostingsEnum> BytesRefIterator for TestRewriteMatchesCursor<P> {
  type Value<'a>
    = BytesRefValueEnum<'a>
  where
    Self: 'a;

  fn next(&mut self) -> Result<Option<Self::Value<'_>>> {
    self.0.as_mut().next()
  }
}

#[cfg(test)]
impl<R> RewritingWeight<MultiTermQuerySet, R> {
  pub(crate) fn matches_iterator<'a, IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    terms: Rc<<IRCLeafReader<IRC> as LeafReader>::Terms>,
  ) -> Result<Option<QueryWeightMatchesIterator<'a, IRCLeafReader<IRC>, SIM>>> {
    let field = self.q.get_field();
    let cursor = TestRewriteMatchesCursor(test_query_cursor(&self.q, terms)?);
    let query = dispatch_multi_term_query!(&self.q, |query| query.to_query());
    from_terms_enum(context, doc, Arc::new(query), field, cursor)
      .map(|value| value.map(|iterator| Box::new(iterator).into()))
  }
}

pub struct ScorerSupplierImpl<T, TE, Q, R> {
  query_type: std::marker::PhantomData<fn() -> Q>,
  cost: i64,
  score_mode: ScoreMode,
  terms: T,
  collected_terms: Vec<TermAndState>,
  terms_enum: TE,
  score: f32,
  collect_result: bool,
  field: String,
  rewrite: R,
}

impl<T, TE, Q, R> ScorerSupplierImpl<T, TE, Q, R> {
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
    rewrite: R,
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
      rewrite,
    }
  }

  // Defer both rewrite paths until get() or bulk_scorer() requests a scorer.
  fn weight_or_iterator<IRC, SIM>(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<WeightOrDocIdSetIterator<IRC, R::Iter<T>, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
    T: Terms,
    TE: rewrite::TermsEnum<PostingsEnum = TermsPosting<T>>,
    TermsPosting<T>: 'static,
    R: RewritingWeightBase,
  {
    if self.collect_result {
      // The supplier is consumed once. Transfer the terms to the Boolean query.
      RewritingWeight::<Q, R>::rewrite_as_boolean_query(
        context,
        std::mem::take(&mut self.collected_terms),
        searcher,
        &self.score_mode,
        self.score,
        &self.field,
      )
    } else {
      // Too many terms for a simple Boolean query. Continue at the first uncollected term.
      self.rewrite.rewrite_inner(
        context,
        self.terms.get_doc_count()?,
        &mut self.terms,
        &mut self.terms_enum,
        &self.collected_terms,
        searcher,
        &self.field,
        &self.score_mode,
        self.score,
      )
    }
  }
}

impl<IRC, T, TE, Q, R, SIM> ScorerSupplier<IRC, SIM> for ScorerSupplierImpl<T, TE, Q, R>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
  T: Terms<TermsEnum = <<IRCLeafReader<IRC> as LeafReader>::Terms as Terms>::TermsEnum>,
  TE: rewrite::TermsEnum<PostingsEnum = TermsPosting<T>>,
  TermsPosting<T>: 'static,
  R: RewritingWeightBase,
{
  type Scorer = ScorerEnum3<
    ConstantScoreDisiScorer<EmptyDISI>,
    QueryWeightSsScorer<IRC, SIM>,
    ConstantScoreDisiScorer<R::Iter<T>>,
  >;
  type BulkScorer = BulkScorerEnum3<
    DefaultBulkScorer<ConstantScoreDisiScorer<EmptyDISI>>,
    QueryWeightSsBulkScorer<IRC, SIM>,
    DefaultBulkScorer<ConstantScoreDisiScorer<R::Iter<T>>>,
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
    let scorer = match self.weight_or_iterator(context, searcher)? {
      WeightOrDocIdSetIterator::Weight(weight) => {
        weight.scorer(context, searcher)?.map(ScorerEnum3::B)
      },
      WeightOrDocIdSetIterator::Iterator(iter) => Some(ScorerEnum3::C(
        RewritingWeight::<Q, R>::scorer_for_iterator(iter, self.score_mode, self.score),
      )),
    };
    // A supplier must return a scorer even if the rewrite finds no hits.
    Ok(scorer.unwrap_or_else(|| ScorerEnum3::A(empty_scorer(self.score_mode, self.score))))
  }

  fn bulk_scorer(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::BulkScorer>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let bulk_scorer = match self.weight_or_iterator(context, searcher)? {
      WeightOrDocIdSetIterator::Weight(weight) => weight
        .bulk_scorer(context, searcher)?
        .map(BulkScorerEnum3::B),
      WeightOrDocIdSetIterator::Iterator(iter) => Some(BulkScorerEnum3::C(DefaultBulkScorer::new(
        ConstantScoreScorer::from_disi(self.score, self.score_mode, iter),
      ))),
    };
    // The same contract applies when the rewritten weight has no bulk scorer.
    Ok(Some(bulk_scorer.unwrap_or_else(|| {
      BulkScorerEnum3::A(DefaultBulkScorer::new(empty_scorer(
        self.score_mode,
        self.score,
      )))
    })))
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

impl<Q, R> RewritingWeight<Q, R> {
  /// Estimate the cost. If the MTQ can provide its term count, we can do a better job
  /// estimating.
  /// Cost estimation reasoning is:
  /// 1. If we don't know how many query terms there are, we assume that every term could be
  ///    in the MTQ and estimate the work as the total docs across all terms.
  /// 2. If we know how many query terms there are...
  ///    2a. Assume every query term matches at least one document (`query_terms_count`).
  ///    2b. Determine the total number of docs beyond the first one for each term.
  ///    That count provides a ceiling on the number of extra docs that could match beyond
  ///    that first one. (We omit the first since it's already been counted in 2a).
  ///    See: LUCENE-10207
  fn estimate_cost<T>(terms: &T, query_terms_count: i64) -> Result<i64>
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
}

impl<IRC, Q, R> SegmentCacheable<IRC> for RewritingWeight<Q, R>
where
  IRC: IndexReaderContext + 'static,
{
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}
