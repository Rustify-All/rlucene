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
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::terms::{Terms, TermsPosting};
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::automaton_query::AutomatonQuery;
use crate::core::search::fuzzy_query::FuzzyQuery;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::multi_term_query_constant_score_blended_wrapper::MultiTermQueryConstantScoreBlendedWrapper;
use crate::core::search::multi_term_query_constant_score_wrapper::MultiTermQueryConstantScoreWrapper;
use crate::core::search::prefix_query::PrefixQuery;
use crate::core::search::query::{IntoQuery, Query, QueryBase, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::regexp_query::RegexpQuery;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::term_in_set_query::TermInSetQuery;
use crate::core::search::term_range_query::TermRangeQuery;
use crate::core::search::wildcard_query::WildcardQuery;
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::error::lucene_error::Result;
use crate::impl_from_for_enum;
use crate::join::terms_query::TermsQuery;
#[cfg(test)]
use crate::test_framework::core::search::multi_term::BoostCheckingQuery;
#[cfg(test)]
use crate::test_framework::core::search::multi_term::DumbPrefixQuery;
#[cfg(test)]
use crate::test_framework::core::search::multi_term::DumbRegexpQuery;
use std::fmt::Debug;
use std::sync::Arc;
/// A query that matches documents containing any of a selected set of terms.
///
/// Implement [`MultiTermQuery::get_terms_enum`] to enumerate the matching terms,
/// for example with a [`FilteredTermsEnum`](crate::core::index::filtered_terms_enum::FilteredTermsEnum).
///
/// **NOTE**: if [`RewriteMethod`] is either [`CONSTANT_SCORE_BOOLEAN_REWRITE`] or
/// [`SCORING_BOOLEAN_REWRITE`], you may encounter a
/// [`LuceneErrorKind::TooManyClauses`](crate::core::util::error::lucene_error::LuceneErrorKind::TooManyClauses)
/// error during searching, which happens when the number of terms to be searched exceeds
/// [`index_searcher::get_max_clause_count`]. Setting [`RewriteMethod`]
/// to [`ConstantScoreBlendedRewrite`] or [`ConstantScoreRewrite`] prevents this.
///
/// The recommended rewrite method is [`ConstantScoreBlendedRewrite`]: it doesn't
/// spend CPU computing unhelpful scores, and is the most performant rewrite method given the query.
/// If you need scoring, as for [`FuzzyQuery`], [`TopTermsScoringBooleanQueryRewrite`]
/// uses a priority queue to collect only competitive terms within the clause limit.
///
/// The classic [`QueryParser`](crate::queryparser::classic::query_parser::QueryParser) uses
/// [`ConstantScoreBlendedRewrite`] by default.
pub trait MultiTermQuery: QueryBase + Clone {
  /// Returns the field name for this query
  fn get_field(&self) -> &str;
  type TermsEnum<T>: TermsEnum<PostingsEnum = TermsPosting<T>>
  where
    T: Terms;
  /// Expands the pattern over the terms of an existing field. The first
  /// call to `next` should yield the first matching term. If no terms match,
  /// return an empty iterator, such as [`EmptyTermsEnum`](crate::core::index::terms_enum::EmptyTermsEnum).
  ///
  /// A top-terms rewrite can share competitive boosts across segments
  /// by setting a competitive threshold on the term iterator.
  fn get_terms_enum<T>(&self, terms: T) -> Result<Self::TermsEnum<T>>
  where
    T: Terms + Clone;
  /// Return the number of unique terms contained in this query, if known up-front. If not known, -1 will be returned.
  fn get_terms_count(&self) -> i64 {
    -1
  }

  fn to_query(&self) -> Query;
}
/// Trait defining how the query is rewritten.
pub trait RewriteMethod {
  fn rewrite<IRC, Q, SIM>(
    &self,
    index_searcher: &IndexSearcher<IRC, SIM>,
    query: &Q,
  ) -> Result<Query>
  where
    SIM: Similarity,
    Q: MultiTermQuery + Into<MultiTermQuerySet>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync;
  /// Returns the term iterator for this multi-term query.
  ///
  /// See [`MultiTermQuery::get_terms_enum`].
  fn get_terms_enum<M, T>(&self, query: &M, terms: T) -> Result<<M as MultiTermQuery>::TermsEnum<T>>
  where
    M: MultiTermQuery,
    T: Terms + Clone,
  {
    query.get_terms_enum(terms)
  }
}
/// A rewrite method where documents are assigned a constant score equal to the query's boost.
/// Maintains a boolean query-like implementation over the most costly terms while pre-processing
/// the less costly terms into a filter bitset. Enforces an upper-limit on the number of terms
/// allowed in the boolean query-like implementation.
///
/// This method aims to balance the benefits of both [`ConstantScoreRewrite`] and
/// [`ConstantScoreRewrite`] by enabling skipping and early termination over costly terms
/// while limiting the overhead of a BooleanQuery with many terms. It also ensures you cannot hit
/// [`LuceneErrorKind::TooManyClauses`](crate::core::util::error::lucene_error::LuceneErrorKind::TooManyClauses).
/// For some use-cases with all low
/// cost terms, [`ConstantScoreRewrite`] may be more performant. While for some use-cases
/// with all high cost terms, `ConstantScoreBooleanRewrite` may be better.
#[derive(Default, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConstantScoreBlendedRewrite;
impl RewriteMethod for ConstantScoreBlendedRewrite {
  fn rewrite<IRC, Q, SIM>(
    &self,
    _index_searcher: &IndexSearcher<IRC, SIM>,
    query: &Q,
  ) -> Result<Query>
  where
    SIM: Similarity,
    Q: MultiTermQuery + Into<MultiTermQuerySet>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(MultiTermQueryConstantScoreBlendedWrapper::new(query.clone()).into())
  }
}
/// Visits matching terms in sequence and marks the documents containing each
/// term. Every matching document receives a constant score equal to the query's boost.
///
/// This method is faster than the BooleanQuery rewrite methods when the number of matched terms
/// or matched documents is non-trivial. Also, it will never return
/// [`LuceneErrorKind::TooManyClauses`](crate::core::util::error::lucene_error::LuceneErrorKind::TooManyClauses).
#[derive(Default, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConstantScoreRewrite;
impl RewriteMethod for ConstantScoreRewrite {
  fn rewrite<IRC, Q, SIM>(
    &self,
    _index_searcher: &IndexSearcher<IRC, SIM>,
    query: &Q,
  ) -> Result<Query>
  where
    SIM: Similarity,
    Q: MultiTermQuery + Into<MultiTermQuerySet>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(MultiTermQueryConstantScoreWrapper::new(query.clone()).into())
  }
}

/// Filters candidates using sorted or sorted-set doc values. Each matching
/// document receives a constant score equal to the query boost. This can be
/// slow on its own but is often efficient alongside a sparse query clause.
///
/// For fields without doc values, choose a postings-based rewrite such as
/// [`ConstantScoreBlendedRewrite`] or [`SCORING_BOOLEAN_REWRITE`], depending
/// on whether the term scores are useful.
pub const DOC_VALUES_REWRITE: DocValuesRewriteMethod = DocValuesRewriteMethod;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RewriteMethodEnum {
  Blended(ConstantScoreBlendedRewrite),
  ConstantScoreBoolean(ConstantScoreBooleanRewrite),
  DocValues(DocValuesRewriteMethod),
  ScoringBoolean(ScoringBooleanRewrite),
  Standard(ConstantScoreRewrite),
  TopTermsBlendedFreqScoring(TopTermsBlendedFreqScoringRewrite),
  TopTermsBoostOnlyBoolean(TopTermsBoostOnlyBooleanQueryRewrite),
  TopTermsScoringBoolean(TopTermsScoringBooleanQueryRewrite),
}
impl RewriteMethodEnum {
  pub(crate) fn top_terms_size(&self) -> Option<usize> {
    match self {
      Self::TopTermsBlendedFreqScoring(rewrite) => Some(rewrite.get_size()),
      Self::TopTermsBoostOnlyBoolean(rewrite) => Some(rewrite.get_size()),
      Self::TopTermsScoringBoolean(rewrite) => Some(rewrite.get_size()),
      _ => None,
    }
  }
}
impl RewriteMethod for RewriteMethodEnum {
  fn rewrite<IRC, Q, SIM>(
    &self,
    index_searcher: &IndexSearcher<IRC, SIM>,
    query: &Q,
  ) -> Result<Query>
  where
    SIM: Similarity,
    Q: MultiTermQuery + Into<MultiTermQuerySet>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      RewriteMethodEnum::Blended(r) => r.rewrite(index_searcher, query),
      RewriteMethodEnum::ConstantScoreBoolean(r) => r.rewrite(index_searcher, query),
      RewriteMethodEnum::DocValues(r) => r.rewrite(index_searcher, query),
      RewriteMethodEnum::ScoringBoolean(r) => r.rewrite(index_searcher, query),
      RewriteMethodEnum::Standard(r) => r.rewrite(index_searcher, query),
      RewriteMethodEnum::TopTermsBlendedFreqScoring(r) => r.rewrite(index_searcher, query),
      RewriteMethodEnum::TopTermsBoostOnlyBoolean(r) => r.rewrite(index_searcher, query),
      RewriteMethodEnum::TopTermsScoringBoolean(r) => r.rewrite(index_searcher, query),
    }
  }
}
/// A rewrite method that first translates each term into [`Occur::Should`] clause
/// in a [`BooleanQuery`](crate::core::search::boolean_query::BooleanQuery), and keeps the scores as computed by the query. Note that typically such
/// scores are meaningless to the user, and require non-trivial CPU to compute, so it's almost
/// always better to use [`ConstantScoreRewrite`] instead.
///
/// **NOTE**: This rewrite method will return
/// [`LuceneErrorKind::TooManyClauses`](crate::core::util::error::lucene_error::LuceneErrorKind::TooManyClauses)
/// if the number of terms exceeds [`index_searcher::get_max_clause_count`].
pub const SCORING_BOOLEAN_REWRITE: ScoringBooleanRewrite = ScoringBooleanRewrite;
/// Like [`SCORING_BOOLEAN_REWRITE`] except scores are not computed. Instead, each matching
/// document receives a constant score equal to the query's boost.
///
/// **NOTE**: This rewrite method will return
/// [`LuceneErrorKind::TooManyClauses`](crate::core::util::error::lucene_error::LuceneErrorKind::TooManyClauses)
/// if the number of terms exceeds [`index_searcher::get_max_clause_count`].
pub const CONSTANT_SCORE_BOOLEAN_REWRITE: ConstantScoreBooleanRewrite = ConstantScoreBooleanRewrite;
impl_from_for_enum!(
    RewriteMethodEnum,
    ConstantScoreBlendedRewrite => Blended,
    ConstantScoreBooleanRewrite => ConstantScoreBoolean,
    DocValuesRewriteMethod => DocValues,
    ScoringBooleanRewrite => ScoringBoolean,
    ConstantScoreRewrite => Standard,
    TopTermsBlendedFreqScoringRewrite => TopTermsBlendedFreqScoring,
    TopTermsBoostOnlyBooleanQueryRewrite => TopTermsBoostOnlyBoolean,
    TopTermsScoringBooleanQueryRewrite => TopTermsScoringBoolean,
);

macro_rules! dispatch_multi_term_query {
  ($self:expr, |$inner:ident| $body:expr) => {{
    match $self {
      MultiTermQuerySet::Prefix($inner) => $body,
      MultiTermQuerySet::TermRange($inner) => $body,
      MultiTermQuerySet::Automaton($inner) => $body,
      MultiTermQuerySet::Fuzzy($inner) => $body,
      MultiTermQuerySet::TermInSet($inner) => $body,
      MultiTermQuerySet::Terms($inner) => $body,
      MultiTermQuerySet::Wildcard($inner) => $body,
      MultiTermQuerySet::Regexp($inner) => $body,
      #[cfg(test)]
      MultiTermQuerySet::BoostChecking($inner) => $body,
      #[cfg(test)]
      MultiTermQuerySet::DumbPrefix($inner) => $body,
      #[cfg(test)]
      MultiTermQuerySet::DumbRegexp($inner) => $body,
    }
  }};
}

/// A rewrite method that first translates each term into [`Occur::Should`] clause
/// in a [`BooleanQuery`](crate::core::search::boolean_query::BooleanQuery), and keeps the scores as computed by the query.
///
/// This rewrite method only uses the top scoring terms so it will not overflow the boolean max
/// clause count.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TopTermsScoringBooleanQueryRewrite {
  size: usize,
}

impl TopTermsScoringBooleanQueryRewrite {
  /// Create a [`TopTermsScoringBooleanQueryRewrite`] for at most `size` terms.
  ///
  /// NOTE: if [`index_searcher::get_max_clause_count`] is smaller than `size`, then
  /// it will be used instead.
  pub fn new(size: usize) -> Self {
    Self { size }
  }
}

impl TermCollectingRewrite for TopTermsScoringBooleanQueryRewrite {
  type B = boolean_query::Builder;

  fn get_top_level_builder(&self) -> Result<Self::B> {
    Ok(boolean_query::Builder::new())
  }

  fn build(&self, builder: Self::B) -> Result<Query> {
    Ok(builder.build().into())
  }

  fn add_clause_with_states(
    &self,
    top_level: &mut Self::B,
    term: Term,
    _doc_count: i32,
    boost: f32,
    states: Option<TermStates>,
  ) -> Result<()> {
    let tq = TermQuery::with_term_state(term, states.map(Arc::new));
    top_level.add(BoostQuery::new(tq, boost)?, Occur::Should)?;
    Ok(())
  }
}

impl RewriteMethod for TopTermsScoringBooleanQueryRewrite {
  fn rewrite<IRC, Q, SIM>(
    &self,
    index_searcher: &IndexSearcher<IRC, SIM>,
    query: &Q,
  ) -> Result<Query>
  where
    SIM: Similarity,
    Q: MultiTermQuery + Into<MultiTermQuerySet>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.default_rewrite(index_searcher, query)
  }
}

impl TopTermsRewrite for TopTermsScoringBooleanQueryRewrite {
  fn get_size(&self) -> usize {
    self.size
  }

  fn get_max_size(&self) -> usize {
    index_searcher::get_max_clause_count()
  }
}
/// A rewrite method that first translates each term into [`Occur::Should`] clause
/// in a [`BooleanQuery`](crate::core::search::boolean_query::BooleanQuery), but adjusts the frequencies used for scoring to be blended across the
/// terms, otherwise the rarest term typically ranks highest (often not useful eg in the set of
/// expanded terms in a [`FuzzyQuery`]).
///
/// This rewrite method only uses the top scoring terms so it will not overflow the boolean max
/// clause count.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TopTermsBlendedFreqScoringRewrite {
  size: usize,
}

impl TopTermsBlendedFreqScoringRewrite {
  /// Create a [`TopTermsBlendedFreqScoringRewrite`] for at most `size` terms.
  ///
  /// NOTE: if [`index_searcher::get_max_clause_count`] is smaller than `size`, then
  /// it will be used instead.
  pub fn new(size: usize) -> Self {
    Self { size }
  }
}

impl TermCollectingRewrite for TopTermsBlendedFreqScoringRewrite {
  type B = blended_term_query::Builder;

  fn get_top_level_builder(&self) -> Result<Self::B> {
    let mut builder = blended_term_query::Builder::new();
    builder.set_rewrite_method(BooleanRewrite);
    Ok(builder)
  }

  fn build(&self, builder: Self::B) -> Result<Query> {
    Ok(builder.build()?.into())
  }

  fn add_clause_with_states(
    &self,
    top_level: &mut Self::B,
    term: Term,
    _doc_count: i32,
    boost: f32,
    states: Option<TermStates>,
  ) -> Result<()> {
    top_level.add_with_term_states(term, boost, states.map(Arc::new))?;
    Ok(())
  }
}

impl RewriteMethod for TopTermsBlendedFreqScoringRewrite {
  fn rewrite<IRC, Q, SIM>(
    &self,
    index_searcher: &IndexSearcher<IRC, SIM>,
    query: &Q,
  ) -> Result<Query>
  where
    SIM: Similarity,
    Q: MultiTermQuery + Into<MultiTermQuerySet>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.default_rewrite(index_searcher, query)
  }
}

impl TopTermsRewrite for TopTermsBlendedFreqScoringRewrite {
  fn get_size(&self) -> usize {
    self.size
  }

  fn get_max_size(&self) -> usize {
    index_searcher::get_max_clause_count()
  }
}

/// Rewrites each selected term as an [`Occur::Should`] clause of a
/// [`BooleanQuery`](crate::core::search::boolean_query::BooleanQuery). Each
/// clause scores only its boost. Keeping the highest-scoring terms limits
/// the number of clauses to the configured maximum.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TopTermsBoostOnlyBooleanQueryRewrite {
  size: usize,
}
impl TopTermsBoostOnlyBooleanQueryRewrite {
  /// Creates a [`TopTermsBoostOnlyBooleanQueryRewrite`] for at most `size` terms.
  ///
  /// NOTE: if [`index_searcher::get_max_clause_count`] is smaller than `size`, then
  /// it will be used instead.
  pub fn new(size: usize) -> Self {
    Self { size }
  }
}

impl TermCollectingRewrite for TopTermsBoostOnlyBooleanQueryRewrite {
  type B = boolean_query::Builder;

  fn get_top_level_builder(&self) -> Result<Self::B> {
    Ok(boolean_query::Builder::new())
  }

  fn build(&self, builder: Self::B) -> Result<Query> {
    Ok(builder.build().into())
  }

  fn add_clause_with_states(
    &self,
    top_level: &mut Self::B,
    term: Term,
    _doc_count: i32,
    boost: f32,
    states: Option<TermStates>,
  ) -> Result<()> {
    let tq = TermQuery::with_term_state(term, states.map(Arc::new));
    let q = ConstantScoreQuery::new(tq);
    top_level.add(BoostQuery::new(q, boost)?, Occur::Should)?;
    Ok(())
  }
}

impl RewriteMethod for TopTermsBoostOnlyBooleanQueryRewrite {
  fn rewrite<IRC, Q, SIM>(
    &self,
    index_searcher: &IndexSearcher<IRC, SIM>,
    query: &Q,
  ) -> Result<Query>
  where
    SIM: Similarity,
    Q: MultiTermQuery + Into<MultiTermQuerySet>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.default_rewrite(index_searcher, query)
  }
}

impl TopTermsRewrite for TopTermsBoostOnlyBooleanQueryRewrite {
  fn get_size(&self) -> usize {
    self.size
  }

  fn get_max_size(&self) -> usize {
    index_searcher::get_max_clause_count()
  }
}

use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::search::blended_term_query::BooleanRewrite;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::doc_values_rewrite_method::DocValuesRewriteMethod;
use crate::core::search::scoring_rewrite::{ConstantScoreBooleanRewrite, ScoringBooleanRewrite};
use crate::core::search::term_collecting_rewrite::TermCollectingRewrite;
use crate::core::search::term_query::TermQuery;
use crate::core::search::top_terms_rewrite::TopTermsRewrite;
use crate::core::search::{blended_term_query, boolean_query, index_searcher};
pub(crate) use dispatch_multi_term_query;

/// Queries whose matches may span multiple terms in a field.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MultiTermQuerySet {
  Automaton(AutomatonQuery),
  Fuzzy(FuzzyQuery),
  Prefix(PrefixQuery),
  Regexp(RegexpQuery),
  TermInSet(TermInSetQuery),
  TermRange(TermRangeQuery),
  Terms(TermsQuery),
  Wildcard(WildcardQuery),

  #[cfg(test)]
  BoostChecking(BoostCheckingQuery),
  #[cfg(test)]
  DumbPrefix(DumbPrefixQuery),
  #[cfg(test)]
  DumbRegexp(DumbRegexpQuery),
}

impl MultiTermQuerySet {
  pub(crate) fn get_field(&self) -> &str {
    dispatch_multi_term_query!(self, |query| query.get_field())
  }

  /// Returns the rewrite method used to build the final query.
  pub(crate) fn get_rewrite_method(&self) -> &RewriteMethodEnum {
    dispatch_multi_term_query!(self, |query| query.get_rewrite_method())
  }
}

impl QueryBase for MultiTermQuerySet {
  type Weight<IRC, SIM>
    = QueryWeight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    dispatch_multi_term_query!(self, |q| q.to_string(field))
  }

  fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
    Self: Sized,
  {
    dispatch_multi_term_query!(self, |q| q.create_weight(searcher, score_mode, boost))
  }

  /// Applies the query's rewrite method. To simplify an expansion, return
  /// a suitable iterator from `get_terms_enum`, for example `SingleTermsEnum`
  /// when a pattern represents just one term.
  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
    Self: Sized,
  {
    dispatch_multi_term_query!(self, |q| q.rewrite(searcher))
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    dispatch_multi_term_query!(self, |q| q.visit(visitor))
  }
}

impl Accountable for MultiTermQuerySet {
  fn ram_bytes_used(&self) -> Result<i64> {
    dispatch_multi_term_query!(self, |q| q.ram_bytes_used())
  }
}

impl HasIdentity for MultiTermQuerySet {
  fn identity(&self) -> &Identity {
    dispatch_multi_term_query!(self, |q| q.identity())
  }
}

impl_from_for_enum!(
    MultiTermQuerySet,
    AutomatonQuery => Automaton,
    FuzzyQuery => Fuzzy,
    PrefixQuery => Prefix,
    RegexpQuery => Regexp,
    TermInSetQuery => TermInSet,
    TermRangeQuery => TermRange,
    TermsQuery => Terms,
    WildcardQuery => Wildcard,
);

#[cfg(test)]
impl_from_for_enum!(
    MultiTermQuerySet,
    BoostCheckingQuery => BoostChecking,
    DumbPrefixQuery => DumbPrefix,
    DumbRegexpQuery => DumbRegexp,
);

macro_rules! impl_into_query_for_multi_term_query {
    ($($ty:ty),* $(,)?) => {
        $(
            impl IntoQuery for $ty {
                fn into_query(self) -> Query {
                    MultiTermQuerySet::from(self).into()
                }
            }
        )*
    };
}

impl_into_query_for_multi_term_query!(
  AutomatonQuery,
  FuzzyQuery,
  PrefixQuery,
  RegexpQuery,
  TermInSetQuery,
  TermRangeQuery,
  TermsQuery,
  WildcardQuery,
);

#[cfg(test)]
impl_into_query_for_multi_term_query!(BoostCheckingQuery, DumbPrefixQuery, DumbRegexpQuery,);
