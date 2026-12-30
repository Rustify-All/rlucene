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
use crate::core::index::index_reader_context::IRCLeafReader;
use crate::core::search::query_bulk_scorer::BuiltinQueryBulkScorer;
use crate::core::search::query_scorer::QueryScorer;
use crate::core::search::scorer_types::LeafScorerTypes;
use crate::core::search::similarities_impl::similarities::Similarity;

use crate::core::document::double_range_slow_range_query::DoubleRangeSlowRangeQuery;
use crate::core::document::feature_query::FeatureQuery;
use crate::core::document::float_range_slow_range_query::FloatRangeSlowRangeQuery;
use crate::core::document::int_range_slow_range_query::IntRangeSlowRangeQuery;
use crate::core::document::lat_lon_doc_values_box_query::LatLonDocValuesBoxQuery;
use crate::core::document::lat_lon_doc_values_query::LatLonDocValuesQuery;
use crate::core::document::lat_lon_point_distance_feature_query::LatLonPointDistanceFeatureQuery;
use crate::core::document::lat_lon_point_distance_query::LatLonPointDistanceQuery;
use crate::core::document::long_range_slow_range_query::LongRangeSlowRangeQuery;
use crate::core::document::range_field_query::RangeFieldQuery;
use crate::core::document::sorted_numeric_doc_values_range_query::SortedNumericDocValuesRangeQuery;
use crate::core::document::sorted_numeric_doc_values_set_query::SortedNumericDocValuesSetQuery;
use crate::core::document::sorted_set_doc_values_range_query::SortedSetDocValuesRangeQuery;
use crate::core::document::xy_doc_values_point_in_geometry_query::XYDocValuesPointInGeometryQuery;
use crate::core::document::xy_point_in_geometry_query::XYPointInGeometryQuery;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::search::boolean_query::BooleanQuery;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::doc_values_rewrite_method::MultiTermQueryDocValuesWrapper;
use crate::core::search::dummy::dummy_query::DummyQuery;
use crate::core::search::field_exists_query::FieldExistsQuery;
use crate::core::search::float_vector_similarity_query::FloatVectorSimilarityQuery;
use crate::core::search::index_searcher::IndexSearcher;

use crate::core::document::lat_lon_point_query::LatLonPointQuery;
use crate::core::document::lat_lon_shape_bounding_box_query::LatLonShapeBoundingBoxQuery;
use crate::core::document::lat_lon_shape_doc_values_query::LatLonShapeDocValuesQuery;
use crate::core::document::lat_lon_shape_query::LatLonShapeQuery;
use crate::core::document::xy_shape_doc_values_query::XYShapeDocValuesQuery;
use crate::core::document::xy_shape_query::XYShapeQuery;
use crate::core::search::abstract_knn_vector_query::DocAndScoreQuery;
use crate::core::search::automaton_query::AutomatonQuery;
use crate::core::search::blended_term_query::BlendedTermQuery;
use crate::core::search::byte_vector_similarity_query::ByteVectorSimilarityQuery;
use crate::core::search::disjunction_max_query::DisjunctionMaxQuery;
use crate::core::search::fuzzy_query::FuzzyQuery;
use crate::core::search::index_or_doc_values_query::IndexOrDocValuesQuery;
use crate::core::search::index_sort_sorted_numeric_doc_values_range_query::IndexSortSortedNumericDocValuesRangeQuery;
use crate::core::search::knn_byte_vector_query::KnnByteVectorQuery;
use crate::core::search::knn_float_vector_query::KnnFloatVectorQuery;
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::match_no_docs_query::MatchNoDocsQuery;
use crate::core::search::multi_phrase_query::MultiPhraseQuery;
use crate::core::search::multi_term_query::MultiTermQuerySet;
use crate::core::search::multi_term_query_constant_score_blended_wrapper::MultiTermQueryConstantScoreBlendedWrapper;
use crate::core::search::multi_term_query_constant_score_wrapper::MultiTermQueryConstantScoreWrapper;
use crate::core::search::n_gram_phrase_query::NGramPhraseQuery;
use crate::core::search::named_matches::NamedQuery;
use crate::core::search::phrase_query::PhraseQuery;
use crate::core::search::point_in_set_query::PointInSetQuery;
use crate::core::search::point_range_query::PointRangeQuery;
use crate::core::search::prefix_query::PrefixQuery;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::regexp_query::RegexpQuery;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::synonym_query::SynonymQuery;
use crate::core::search::term_in_set_query::TermInSetQuery;
use crate::core::search::term_query::TermQuery;
use crate::core::search::term_range_query::TermRangeQuery;
use crate::core::search::wildcard_query::WildcardQuery;
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::join::global_ordinals_query::GlobalOrdinalsQuery;
use crate::join::global_ordinals_with_score_query::GlobalOrdinalsWithScoreQuery;
use crate::join::point_in_set_including_score_query::PointInSetIncludingScoreQuery;
use crate::join::terms_including_score_query::TermsIncludingScoreQuery;
use crate::join::terms_query::TermsQuery;
use crate::join::{
  DiversifyingChildrenByteKnnVectorQuery, DiversifyingChildrenFloatKnnVectorQuery,
  ParentChildrenBlockJoinQuery, ToChildBlockJoinQuery, ToParentBlockJoinQuery,
};
use crate::queries::common_terms_query::CommonTermsQuery;
use crate::queries::function::function_match_query::FunctionMatchQuery;
use crate::queries::function::function_query::FunctionQuery;
use crate::queries::function::function_range_query::FunctionRangeQuery;
use crate::queries::function::function_score_query::FunctionScoreQuery;
use crate::queries::intervals::IntervalQuery;
use crate::queries::mlt::more_like_this_query::MoreLikeThisQuery;
use crate::queries::payloads::payload_score_query::PayloadScoreQuery;
use crate::queries::payloads::span_payload_check_query::SpanPayloadCheckQuery;
use crate::queries::span::field_masking_span_query::FieldMaskingSpanQuery;
use crate::queries::span::span_containing_query::SpanContainingQuery;
use crate::queries::span::span_first_query::SpanFirstQuery;
use crate::queries::span::span_multi_term_query_wrapper::SpanMultiTermQueryWrapper;
use crate::queries::span::span_near_query::{SpanGapQuery, SpanNearQuery};
use crate::queries::span::span_not_query::SpanNotQuery;
use crate::queries::span::span_or_query::SpanOrQuery;
use crate::queries::span::span_position_range_query::SpanPositionRangeQuery;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::queries::span::span_within_query::SpanWithinQuery;
use crate::sandbox::search::phrase_wildcard_query::PhraseWildcardQuery;
use crate::sandbox::search::term_automaton_query::TermAutomatonQuery;
use crate::spatial3d::point_in_geo_3d_shape_query::PointInGeo3DShapeQuery;
#[cfg(test)]
use crate::test::highlighter::search::highlight::custom::test_highlight_custom_query::HighlightCustomQuery;
#[cfg(test)]
use crate::test::highlighter::search::highlight::test_highlighter::HighlightUnknownQuery;
#[cfg(test)]
use crate::test::join::test_join_util::NumericDocValuesScoreQuery;
#[cfg(test)]
use crate::test::queries::span::asserting_span_query::AssertingSpanQuery;
#[cfg(test)]
use crate::test_framework::core::search::asserting_query::AssertingQuery;
#[cfg(test)]
use crate::test_framework::core::search::base_vector_similarity_query_test_case::CountingQuery;
#[cfg(test)]
use crate::test_framework::core::search::block_score_query_wrapper::BlockScoreQueryWrapper;
#[cfg(test)]
use crate::test_framework::core::search::multi_term::{
  BoostCheckingQuery, DumbPrefixQuery, DumbRegexpQuery,
};
#[cfg(test)]
use crate::test_framework::core::search::query::AssertNeedsScores;
#[cfg(test)]
use crate::test_framework::core::search::query::BitSetQuery;
#[cfg(test)]
use crate::test_framework::core::search::query::BrokenExplainTermQuery;
#[cfg(test)]
use crate::test_framework::core::search::query::CrazyMustUseBulkScorerQuery;
#[cfg(test)]
use crate::test_framework::core::search::query::DummyQuery1;
#[cfg(test)]
use crate::test_framework::core::search::query::RandomQuery;
#[cfg(test)]
use crate::test_framework::core::search::query::TestRewriteQuery;
#[cfg(test)]
use crate::test_framework::core::search::query::{DVCacheQuery, TestLRUQuery};
#[cfg(test)]
use crate::test_framework::core::search::query::{MaxScoreWrapperQuery, WANDScorerQuery};
#[cfg(test)]
use crate::test_framework::core::search::random_approximation_query::RandomApproximationQuery;
use std::cmp::PartialEq;
use std::fmt::Debug;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

pub type QueryWeight<
  IRC,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> = crate::core::search::query_weight::BuiltinQueryWeight<IRC, SIM>;
pub use crate::core::search::query_matches::{QueryWeightMatches, QueryWeightMatchesIterator};
pub type QueryWeightSs<
  IRC,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> = crate::core::search::query_scorer_supplier::BuiltinQueryScorerSupplier<IRC, SIM>;
pub type QueryWeightSsBulkScorer<
  IRC,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> = BuiltinQueryBulkScorer<LeafScorerTypes<IRCLeafReader<IRC>, SIM>>;
pub type QueryWeightSsScorer<
  IRC,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> = QueryScorer<IRCLeafReader<IRC>, SIM>;
macro_rules! impl_into_box_query {
    ($($ty:ty),* $(,)?) => {
        $(
            impl IntoBoxQuery for $ty {
                fn into_box_query(self) -> Box<Query> {
                    Box::new(self.into())
                }
            }
        )*
    };
}
impl_into_box_query!(
  DoubleRangeSlowRangeQuery,
  FloatRangeSlowRangeQuery,
  IntRangeSlowRangeQuery,
  LongRangeSlowRangeQuery,
  BlendedTermQuery,
  BooleanQuery,
  BoostQuery,
  ByteVectorSimilarityQuery,
  CommonTermsQuery,
  ConstantScoreQuery,
  DisjunctionMaxQuery,
  DocAndScoreQuery,
  DummyQuery,
  FeatureQuery,
  FieldExistsQuery,
  FieldMaskingSpanQuery,
  FloatVectorSimilarityQuery,
  FunctionMatchQuery,
  FunctionQuery,
  FunctionRangeQuery,
  FunctionScoreQuery,
  GlobalOrdinalsQuery,
  GlobalOrdinalsWithScoreQuery,
  IndexOrDocValuesQuery,
  IndexSortSortedNumericDocValuesRangeQuery,
  IntervalQuery,
  DiversifyingChildrenByteKnnVectorQuery,
  DiversifyingChildrenFloatKnnVectorQuery,
  KnnByteVectorQuery,
  KnnFloatVectorQuery,
  LatLonDocValuesBoxQuery,
  LatLonDocValuesQuery,
  LatLonPointDistanceFeatureQuery,
  LatLonPointDistanceQuery,
  LatLonPointQuery,
  LatLonShapeBoundingBoxQuery,
  LatLonShapeQuery,
  LatLonShapeDocValuesQuery,
  MatchAllDocsQuery,
  MatchNoDocsQuery,
  MoreLikeThisQuery,
  MultiTermQueryDocValuesWrapper,
  MultiTermQueryConstantScoreBlendedWrapper,
  MultiTermQueryConstantScoreWrapper,
  NGramPhraseQuery,
  ParentChildrenBlockJoinQuery,
  PhraseQuery,
  PhraseWildcardQuery,
  PointInSetIncludingScoreQuery,
  PointInSetQuery,
  PointInGeo3DShapeQuery,
  PointRangeQuery,
  RangeFieldQuery,
  SortedNumericDocValuesRangeQuery,
  SortedNumericDocValuesSetQuery,
  SortedSetDocValuesRangeQuery,
  SpanContainingQuery,
  SpanFirstQuery,
  SpanGapQuery,
  SpanMultiTermQueryWrapper,
  SpanNearQuery,
  SpanNotQuery,
  SpanOrQuery,
  PayloadScoreQuery,
  SpanPayloadCheckQuery,
  SpanPositionRangeQuery,
  SpanTermQuery,
  SpanWithinQuery,
  SynonymQuery,
  TermQuery,
  TermAutomatonQuery,
  TermsIncludingScoreQuery,
  ToChildBlockJoinQuery,
  ToParentBlockJoinQuery,
  XYDocValuesPointInGeometryQuery,
  XYPointInGeometryQuery,
  XYShapeQuery,
  XYShapeDocValuesQuery,
);

/// Operations shared by search queries.
///
/// Term and phrase queries include `TermQuery`, `PhraseQuery`, and `MultiPhraseQuery`.
/// Use `PrefixQuery`, `WildcardQuery`, `FuzzyQuery`, `RegexpQuery`, or `TermRangeQuery`
/// to select multiple terms, and `PointRangeQuery` for point values. Other choices
/// include `BooleanQuery`, `ConstantScoreQuery`, `DisjunctionMaxQuery`, and
/// `MatchAllDocsQuery`. See also the [`queries` module](mod@crate::queries).
pub trait QueryBase: Debug + HasIdentity + Accountable {
  /// The concrete weight produced for this reader context.
  type Weight<IRC, SIM>: crate::core::search::weight::Weight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  /// Formats the query, omitting the field name when it matches the default
  /// `field`. Pass an empty string to include nonempty field names.
  fn to_string(&self, field: &str) -> Result<String>;

  /// Builds a weight for a primitive query after rewriting has finished.
  /// The score mode specifies how the scorers will be used. The boost is
  /// the multiplier propagated by the enclosing queries.
  fn create_weight<IRC, SIM>(
    self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    _boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
    Self: Sized;

  /// Performs one step toward a primitive query. For example, a prefix
  /// query using a Boolean rewrite can expand into term queries joined by OR.
  /// `IndexSearcher::rewrite` repeats this operation until the query stops
  /// changing. A rewrite may use the searcher's executor to run in parallel.
  ///
  /// Returns `None` when this query is unchanged, or a replacement query otherwise.
  /// The default leaves this query unchanged. An unchanged result still performs
  /// the rewrite call and its observable side effects.
  fn rewrite<IRC, SIM>(&self, _searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
    Self: Sized,
  {
    Ok(None)
  }

  /// Reports this query to the visitor. Compound queries can obtain subvisitors
  /// for their children, while leaves report terms, an automaton or the leaf itself.
  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor;
}

// Keep owned queries and borrowed views in one variant registry.
macro_rules! define_queries {
  ($d:tt; owned { $( $(#[$attrs:meta])* $variant:ident => $query:ty, )* }
   multi_term { $( $(#[$multi_attrs:meta])* $multi:ident => $multi_query:ty, )* }) => {
    /// An owned search query. The query cache relies on equality and hashing
    /// to identify equivalent queries. Equal queries normally have the same
    /// variant and the same criteria for matching documents. Their hashes must
    /// agree as well.
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub enum Query {
      $( $(#[$attrs])* $variant($query), )*
    }

    /// A borrowed view of a query, including concrete multi-term queries.
    #[derive(Clone, Copy, Debug)]
    pub enum QueryRef<'a> {
      $( $(#[$attrs])* $variant(&'a $query), )*
      $( $(#[$multi_attrs])* $multi(&'a $multi_query), )*
    }

    $( $(#[$attrs])* impl From<$query> for Query {
      fn from(query: $query) -> Self { Self::$variant(query) }
    }
    $(#[$attrs])* impl<'a> From<&'a $query> for QueryRef<'a> {
      fn from(query: &'a $query) -> Self { Self::$variant(query) }
    } )*
    $( $(#[$multi_attrs])* impl<'a> From<&'a $multi_query> for QueryRef<'a> {
      fn from(query: &'a $multi_query) -> Self { Self::$multi(query) }
    } )*

    impl<'a> From<&'a Query> for QueryRef<'a> {
      fn from(query: &'a Query) -> Self {
        match query { $( $(#[$attrs])* Query::$variant(query) => Self::$variant(query), )* }
      }
    }
    impl From<QueryRef<'_>> for Query {
      fn from(query: QueryRef<'_>) -> Self {
        match query {
          $( $(#[$attrs])* QueryRef::$variant(query) => Self::$variant(query.clone()), )*
          $( $(#[$multi_attrs])* QueryRef::$multi(query) => Self::MultiTermQuery(query.clone().into()), )*
        }
      }
    }
    impl QueryRef<'_> {
      /// Formats the borrowed query relative to the default field.
      pub fn to_string(self, field: &str) -> Result<String> {
        match self {
          $( $(#[$attrs])* Self::$variant(query) => QueryBase::to_string(query, field), )*
          $( $(#[$multi_attrs])* Self::$multi(query) => QueryBase::to_string(query, field), )*
        }
      }
    }
    impl Query {
      pub fn name(&self) -> &'static str {
        match self { $( $(#[$attrs])* Self::$variant(_) => stringify!($variant), )* }
      }
    }
    macro_rules! dispatch_query {
      ($d value:expr, |$d inner:ident| $d body:expr) => {
        match $d value { $( $(#[$attrs])* Query::$variant($d inner) => $d body, )* }
      };
    }
  };
}

define_queries! {
  $; owned {
    DoubleRangeSlowRange => DoubleRangeSlowRangeQuery,
    FloatRangeSlowRange => FloatRangeSlowRangeQuery,
    IntRangeSlowRange => IntRangeSlowRangeQuery,
    LongRangeSlowRange => LongRangeSlowRangeQuery,
    BlendedTerm => BlendedTermQuery,
    Boolean => BooleanQuery,
    Boost => BoostQuery,
    ByteVectorSimilarity => ByteVectorSimilarityQuery,
    CommonTerms => CommonTermsQuery,
    ConstantScore => ConstantScoreQuery,
    DisjunctionMax => DisjunctionMaxQuery,
    DocAndScore => DocAndScoreQuery,
    Dummy => DummyQuery,
    Feature => FeatureQuery,
    FieldExists => FieldExistsQuery,
    FieldMaskingSpan => FieldMaskingSpanQuery,
    Interval => IntervalQuery,
    FloatVectorSimilarity => FloatVectorSimilarityQuery,
    FunctionMatch => FunctionMatchQuery,
    Function => FunctionQuery,
    FunctionRange => FunctionRangeQuery,
    FunctionScore => FunctionScoreQuery,
    GlobalOrdinals => GlobalOrdinalsQuery,
    GlobalOrdinalsWithScore => GlobalOrdinalsWithScoreQuery,
    IndexOrDocValues => IndexOrDocValuesQuery,
    IndexSortSortedNumericDocValuesRange => IndexSortSortedNumericDocValuesRangeQuery,
    DiversifyingChildrenByteKnnVector => DiversifyingChildrenByteKnnVectorQuery,
    DiversifyingChildrenFloatKnnVector => DiversifyingChildrenFloatKnnVectorQuery,
    KnnByteVector => KnnByteVectorQuery,
    KnnFloatVector => KnnFloatVectorQuery,
    LatLonDocValues => LatLonDocValuesQuery,
    LatLonDocValuesBox => LatLonDocValuesBoxQuery,
    LatLonPoint => LatLonPointQuery,
    LatLonPointDistance => LatLonPointDistanceQuery,
    LatLonPointDistanceFeature => LatLonPointDistanceFeatureQuery,
    LatLonShapeBoundingBox => LatLonShapeBoundingBoxQuery,
    LatLonShape => LatLonShapeQuery,
    LatLonShapeDocValues => LatLonShapeDocValuesQuery,
    MatchAllDocs => MatchAllDocsQuery,
    MatchNoDocs => MatchNoDocsQuery,
    MoreLikeThis => MoreLikeThisQuery,
    Named => NamedQuery,
    MultiPhrase => MultiPhraseQuery,
    MultiTermQuery => MultiTermQuerySet,
    MultiTermQueryDocValuesWrapper => MultiTermQueryDocValuesWrapper,
    MultiTermQueryConstantScoreBlendedWrapper => MultiTermQueryConstantScoreBlendedWrapper,
    MultiTermQueryConstantScoreWrapper => MultiTermQueryConstantScoreWrapper,
    NGramPhrase => NGramPhraseQuery,
    ParentChildrenBlockJoin => ParentChildrenBlockJoinQuery,
    Phrase => PhraseQuery,
    PhraseWildcard => PhraseWildcardQuery,
    PointInSetIncludingScore => PointInSetIncludingScoreQuery,
    PointInSet => PointInSetQuery,
    PointInGeo3DShape => PointInGeo3DShapeQuery,
    PointRange => PointRangeQuery,
    RangeField => RangeFieldQuery,
    SortedNumericDocValuesRange => SortedNumericDocValuesRangeQuery,
    SortedNumericDocValuesSet => SortedNumericDocValuesSetQuery,
    SortedSetDocValuesRange => SortedSetDocValuesRangeQuery,
    SpanContaining => SpanContainingQuery,
    SpanFirst => SpanFirstQuery,
    SpanGap => SpanGapQuery,
    SpanMultiTerm => SpanMultiTermQueryWrapper,
    SpanNear => SpanNearQuery,
    SpanNot => SpanNotQuery,
    SpanOr => SpanOrQuery,
    PayloadScore => PayloadScoreQuery,
    SpanPayloadCheck => SpanPayloadCheckQuery,
    SpanPositionRange => SpanPositionRangeQuery,
    SpanTerm => SpanTermQuery,
    SpanWithin => SpanWithinQuery,
    Synonym => SynonymQuery,
    Term => TermQuery,
    TermAutomaton => TermAutomatonQuery,
    TermsIncludingScore => TermsIncludingScoreQuery,
    ToChildBlockJoin => ToChildBlockJoinQuery,
    ToParentBlockJoin => ToParentBlockJoinQuery,
    XYDocValuesPointInGeometry => XYDocValuesPointInGeometryQuery,
    XYPointInGeometry => XYPointInGeometryQuery,
    XYShape => XYShapeQuery,
    XYShapeDocValues => XYShapeDocValuesQuery,
    #[cfg(test)]
    Asserting => AssertingQuery,
    #[cfg(test)]
    AssertingSpan => AssertingSpanQuery,
    #[cfg(test)]
    AssertNeedsScores => AssertNeedsScores,
    #[cfg(test)]
    AssertScoreComputedOnce => crate::test::queries::function::test_value_sources::AssertScoreComputedOnceQuery,
    #[cfg(test)]
    BitSet => BitSetQuery,
    #[cfg(test)]
    BlockScoreQueryWrapper => BlockScoreQueryWrapper,
    #[cfg(test)]
    BrokenExplainTerm => BrokenExplainTermQuery,
    #[cfg(test)]
    Counting => CountingQuery,
    #[cfg(test)]
    CrazyMustUseBulkScorer => CrazyMustUseBulkScorerQuery,
    #[cfg(test)]
    Dummy1 => DummyQuery1,
    #[cfg(test)]
    HighlightCustom => HighlightCustomQuery,
    #[cfg(test)]
    HighlightUnknown => HighlightUnknownQuery,
    #[cfg(test)]
    TestLRU => TestLRUQuery,
    #[cfg(test)]
    DVCache => DVCacheQuery,
    #[cfg(test)]
    MaxScoreWrapper => MaxScoreWrapperQuery,
    #[cfg(test)]
    NumericDocValuesScore => NumericDocValuesScoreQuery,
    #[cfg(test)]
    Random => RandomQuery,
    #[cfg(test)]
    RandomApproximation => RandomApproximationQuery,
    #[cfg(test)]
    TestRewrite => TestRewriteQuery,
    #[cfg(test)]
    WANDScorer => WANDScorerQuery,
  }
  multi_term {
    Automaton => AutomatonQuery,
    Fuzzy => FuzzyQuery,
    Prefix => PrefixQuery,
    Regexp => RegexpQuery,
    TermInSet => TermInSetQuery,
    Terms => TermsQuery,
    TermRange => TermRangeQuery,
    Wildcard => WildcardQuery,
    #[cfg(test)]
    BoostChecking => BoostCheckingQuery,
    #[cfg(test)]
    DumbPrefix => DumbPrefixQuery,
    #[cfg(test)]
    DumbRegexp => DumbRegexpQuery,
  }
}

// Use the dummy variant as a placeholder for an unfilled query slot.
impl Default for Query {
  fn default() -> Self {
    Query::Dummy(DummyQuery::default())
  }
}

impl Accountable for Query {
  fn ram_bytes_used(&self) -> Result<i64> {
    dispatch_query!(self, |q| q.ram_bytes_used())
  }
}

impl HasIdentity for Query {
  fn identity(&self) -> &Identity {
    dispatch_query!(self, |q| q.identity())
  }
}
impl QueryBase for Query {
  type Weight<IRC, SIM>
    = QueryWeight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    dispatch_query!(self, |q| q.to_string(field))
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
    match self {
      Self::DoubleRangeSlowRange(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::FloatRangeSlowRange(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::IntRangeSlowRange(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::LongRangeSlowRange(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::BlendedTerm(q) => q.create_weight(searcher, score_mode, boost),
      Self::Boolean(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::Boost(q) => q.create_weight(searcher, score_mode, boost),
      Self::ByteVectorSimilarity(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::CommonTerms(q) => q.create_weight(searcher, score_mode, boost),
      Self::ConstantScore(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::DisjunctionMax(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::DocAndScore(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::Dummy(q) => q.create_weight(searcher, score_mode, boost),
      Self::Feature(q) => q.create_weight(searcher, score_mode, boost),
      Self::FieldExists(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::FieldMaskingSpan(q) => q.create_weight(searcher, score_mode, boost),
      Self::Interval(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::FloatVectorSimilarity(q) => {
        q.create_weight(searcher, score_mode, boost).map(Into::into)
      },
      Self::FunctionMatch(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::Function(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::FunctionRange(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::FunctionScore(q) => q.create_weight(searcher, score_mode, boost),
      Self::GlobalOrdinals(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::GlobalOrdinalsWithScore(q) => q.create_weight(searcher, score_mode, boost),
      Self::IndexOrDocValues(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::IndexSortSortedNumericDocValuesRange(q) => {
        q.create_weight(searcher, score_mode, boost).map(Into::into)
      },
      Self::DiversifyingChildrenByteKnnVector(q) => q.create_weight(searcher, score_mode, boost),
      Self::DiversifyingChildrenFloatKnnVector(q) => q.create_weight(searcher, score_mode, boost),
      Self::KnnByteVector(q) => q.create_weight(searcher, score_mode, boost),
      Self::KnnFloatVector(q) => q.create_weight(searcher, score_mode, boost),
      Self::LatLonDocValues(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::LatLonDocValuesBox(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::LatLonPoint(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::LatLonShapeBoundingBox(q) => {
        q.create_weight(searcher, score_mode, boost).map(Into::into)
      },
      Self::LatLonShape(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::LatLonShapeDocValues(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::LatLonPointDistance(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::LatLonPointDistanceFeature(q) => {
        q.create_weight(searcher, score_mode, boost).map(Into::into)
      },
      Self::MatchAllDocs(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::MatchNoDocs(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::MoreLikeThis(q) => q.create_weight(searcher, score_mode, boost),
      Self::Named(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::MultiPhrase(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::MultiTermQuery(q) => q.create_weight(searcher, score_mode, boost),
      Self::MultiTermQueryDocValuesWrapper(q) => {
        q.create_weight(searcher, score_mode, boost).map(Into::into)
      },
      Self::MultiTermQueryConstantScoreBlendedWrapper(q) => {
        q.create_weight(searcher, score_mode, boost)
      },
      Self::MultiTermQueryConstantScoreWrapper(q) => q.create_weight(searcher, score_mode, boost),
      Self::NGramPhrase(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::ParentChildrenBlockJoin(q) => {
        q.create_weight(searcher, score_mode, boost).map(Into::into)
      },
      Self::Phrase(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::PhraseWildcard(q) => q.create_weight(searcher, score_mode, boost),
      Self::PointInSetIncludingScore(q) => {
        q.create_weight(searcher, score_mode, boost).map(Into::into)
      },
      Self::PointInSet(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::PointInGeo3DShape(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::PointRange(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::RangeField(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::SortedNumericDocValuesRange(q) => {
        q.create_weight(searcher, score_mode, boost).map(Into::into)
      },
      Self::SortedNumericDocValuesSet(q) => {
        q.create_weight(searcher, score_mode, boost).map(Into::into)
      },
      Self::SortedSetDocValuesRange(q) => {
        q.create_weight(searcher, score_mode, boost).map(Into::into)
      },
      Self::SpanContaining(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::SpanFirst(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::SpanGap(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::SpanMultiTerm(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::SpanNear(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::SpanNot(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::SpanOr(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::PayloadScore(q) => q.create_weight(searcher, score_mode, boost),
      Self::SpanPayloadCheck(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::SpanPositionRange(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::SpanTerm(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::SpanWithin(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::Synonym(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::Term(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::TermAutomaton(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::TermsIncludingScore(q) => q.create_weight(searcher, score_mode, boost),
      Self::ToChildBlockJoin(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::ToParentBlockJoin(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::XYDocValuesPointInGeometry(q) => {
        q.create_weight(searcher, score_mode, boost).map(Into::into)
      },
      Self::XYPointInGeometry(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::XYShape(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      Self::XYShapeDocValues(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      #[cfg(test)]
      Self::Asserting(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      #[cfg(test)]
      Self::AssertingSpan(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      #[cfg(test)]
      Self::AssertNeedsScores(q) => q
        .create_weight(searcher, score_mode, boost)
        .map(QueryWeight::<IRC, SIM>::fixture),
      #[cfg(test)]
      Self::AssertScoreComputedOnce(q) => q
        .create_weight(searcher, score_mode, boost)
        .map(QueryWeight::<IRC, SIM>::fixture),
      #[cfg(test)]
      Self::BitSet(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      #[cfg(test)]
      Self::BlockScoreQueryWrapper(q) => {
        q.create_weight(searcher, score_mode, boost).map(Into::into)
      },
      #[cfg(test)]
      Self::BrokenExplainTerm(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      #[cfg(test)]
      Self::Counting(q) => q
        .create_weight(searcher, score_mode, boost)
        .map(QueryWeight::<IRC, SIM>::fixture),
      #[cfg(test)]
      Self::CrazyMustUseBulkScorer(q) => {
        q.create_weight(searcher, score_mode, boost).map(Into::into)
      },
      #[cfg(test)]
      Self::Dummy1(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      #[cfg(test)]
      Self::HighlightCustom(q) => q.create_weight(searcher, score_mode, boost),
      #[cfg(test)]
      Self::HighlightUnknown(q) => q.create_weight(searcher, score_mode, boost),
      #[cfg(test)]
      Self::TestLRU(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      #[cfg(test)]
      Self::DVCache(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      #[cfg(test)]
      Self::MaxScoreWrapper(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      #[cfg(test)]
      Self::NumericDocValuesScore(q) => {
        q.create_weight(searcher, score_mode, boost).map(Into::into)
      },
      #[cfg(test)]
      Self::Random(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      #[cfg(test)]
      Self::RandomApproximation(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
      #[cfg(test)]
      Self::TestRewrite(q) => q.create_weight(searcher, score_mode, boost),
      #[cfg(test)]
      Self::WANDScorer(q) => q.create_weight(searcher, score_mode, boost).map(Into::into),
    }
  }

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    dispatch_query!(self, |q| q.rewrite(searcher))
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    dispatch_query!(self, |query| QueryBase::visit(query, visitor))
  }
}

/// A query keyed by the identity of its shared allocation. Clones of
/// the same `Arc` compare equal even when the query is expensive to compare.
#[derive(Clone, Debug)]
pub struct IdentityQuery {
  /// Retains the allocation whose address supplies both equality and
  /// hashing for this key.
  pub(crate) query: Arc<Query>,
}
impl IdentityQuery {
  pub fn new(query: Arc<Query>) -> Self {
    Self { query }
  }
}

impl PartialEq for IdentityQuery {
  fn eq(&self, other: &Self) -> bool {
    Arc::ptr_eq(&self.query, &other.query)
  }
}
impl Eq for IdentityQuery {}

impl Hash for IdentityQuery {
  fn hash<H>(&self, state: &mut H)
  where
    H: Hasher,
  {
    Arc::as_ptr(&self.query).hash(state);
  }
}
impl<Q> QueryBase for Arc<Q>
where
  Q: QueryBase,
{
  type Weight<IRC, SIM>
    = Q::Weight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    (**self).to_string(field)
  }

  fn create_weight<IRC, SIM>(
    self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    _boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    Self: Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Err(LuceneError::unsupported_operation(format!(
      "Arc<QueryBase> cannot be used to create_weight directly: {}",
      std::any::type_name::<Q>()
    )))
  }

  fn rewrite<IRC, SIM>(&self, _searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Err(LuceneError::unsupported_operation(format!(
      "Arc<QueryBase> cannot be used to rewrite directly: {}",
      std::any::type_name::<Q>()
    )))
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    (**self).visit(visitor)
  }
}
pub trait IntoBoxQuery {
  fn into_box_query(self) -> Box<Query>;
}
pub trait IntoQuery {
  fn into_query(self) -> Query;
}
impl<T> IntoQuery for T
where
  T: Into<Query>,
{
  fn into_query(self) -> Query {
    self.into()
  }
}
impl IntoBoxQuery for Query {
  fn into_box_query(self) -> Box<Query> {
    Box::new(self)
  }
}
impl<T> IntoBoxQuery for T
where
  T: Into<MultiTermQuerySet>,
{
  fn into_box_query(self) -> Box<Query> {
    Box::new(self.into().into())
  }
}

impl IntoBoxQuery for Box<Query> {
  fn into_box_query(self) -> Box<Query> {
    self
  }
}
