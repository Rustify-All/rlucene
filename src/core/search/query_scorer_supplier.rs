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
//! Built-in scorer suppliers dispatch through a fixed set of enum variants.
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::abstract_vector_similarity_query::FilteredVectorSupplier;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::multi_term_query_constant_score_blended_wrapper::BlendedRewritingWeight;
use crate::core::search::multi_term_query_constant_score_wrapper::StandardRewritingWeight;
use crate::core::search::query::{QueryWeightSsBulkScorer, QueryWeightSsScorer};
use crate::core::search::scorer_supplier::ScorerSupplier;
use crate::core::search::similarities_impl::similarities::Similarity;
#[cfg(not(test))]
use crate::core::util::array_util::{
  ByteByteArrayComparator, U32byteArrayComparator, U64byteArrayComparator,
};
use crate::core::util::error::lucene_error::Result;
use crate::core::{document, search};

type PointValues<IRC> = <IRCLeafReader<IRC> as LeafReader>::PointValues;
#[cfg(not(test))]
type RewriteSupplier<IRC, Q, R> =
  search::abstract_multi_term_query_constant_score_wrapper::ScorerSupplierImpl<
    std::rc::Rc<<IRCLeafReader<IRC> as LeafReader>::Terms>,
    <Q as search::multi_term_query::MultiTermQuery>::TermsEnum<
      std::rc::Rc<<IRCLeafReader<IRC> as LeafReader>::Terms>,
    >,
    Q,
    R,
  >;
pub struct BuiltinQueryScorerSupplier<
  IRC: IndexReaderContext + 'static,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: Similarity,
{
  pub(crate) inner: SupplierNode<IRC, SIM>,
}
macro_rules! define_nodes {
  (boxed { $( $(#[$attrs:meta])* $variant:ident: $ty:ty, )+ }
   inline { $( $inline:ident: $inline_ty:ty, )+ }) => {
    pub(crate) enum SupplierNode<IRC: IndexReaderContext + 'static, SIM> where SIM: Similarity, {
      $( $(#[$attrs])* $variant(Box<$ty>), )+
      $( $inline($inline_ty), )+
      Default(search::weight::DefaultScorerSupplier<QueryWeightSsScorer<IRC, SIM>>),
    }
    $( $(#[$attrs])* impl<IRC: IndexReaderContext + 'static, SIM> From<$ty> for BuiltinQueryScorerSupplier<IRC, SIM> where SIM: Similarity, {
      fn from(value: $ty) -> Self { Self { inner: SupplierNode::$variant(Box::new(value)) } }
    } )+
    $( $(#[$attrs])* impl<IRC: IndexReaderContext + 'static, SIM> From<Box<$ty>> for BuiltinQueryScorerSupplier<IRC, SIM> where SIM: Similarity, {
      fn from(value: Box<$ty>) -> Self { Self { inner: SupplierNode::$variant(value) } }
    } )+
    $( impl<IRC: IndexReaderContext + 'static, SIM> From<$inline_ty> for BuiltinQueryScorerSupplier<IRC, SIM> where SIM: Similarity, {
      fn from(value: $inline_ty) -> Self { Self { inner: SupplierNode::$inline(value) } }
    } )+
    $( impl<IRC: IndexReaderContext + 'static, SIM> From<Box<$inline_ty>> for BuiltinQueryScorerSupplier<IRC, SIM> where SIM: Similarity, {
      fn from(value: Box<$inline_ty>) -> Self { Self { inner: SupplierNode::$inline(*value) } }
    } )+
    macro_rules! dispatch_supplier {
      ($value:expr, |$inner:ident| $expression:expr) => {
        match $value {
          $( $(#[$attrs])* SupplierNode::$variant($inner) => { let $inner = $inner.as_mut(); $expression }, )+
          $( SupplierNode::$inline($inner) => $expression, )+
          SupplierNode::Default($inner) => $expression,
        }
      };
    }
  };
}
define_nodes! {
  boxed {
    Feature: document::feature_query::FeatureScorerSupplier<IRCLeafReader<IRC>>,
    Term: search::term_query::TermScorerSupplier<IRCLeafReader<IRC>, SIM>,
    Boolean: search::boolean_scorer_supplier::BooleanScorerSupplier<IRC, SIM>,
    Constant: search::constant_score_query::ScorerSupplierImpl<IRC, SIM>,
    ToParentBlockJoin: crate::join::to_parent_block_join_query::BlockJoinScorerSupplier<IRC, SIM>,
    DisjunctionMax: search::disjunction_max_query::ScorerSupplierImpl<IRC, SIM>,
    IndexOrDocValues: search::index_or_doc_values_query::IndexOrDocValuesQuerySs<IRC, SIM>,
    IndexSort: search::index_sort_sorted_numeric_doc_values_range_query::ScorerSupplierImpl<search::index_sort_sorted_numeric_doc_values_range_query::Disi<IRCLeafReader<IRC>>>,
    PointRange: search::point_range_query::ScorerSupplierImpl1<PointValues<IRC>>,
    #[cfg(not(test))] PointRangeU64: search::point_range_query::ScorerSupplierImpl1<PointValues<IRC>, U64byteArrayComparator>,
    #[cfg(not(test))] PointRangeU32: search::point_range_query::ScorerSupplierImpl1<PointValues<IRC>, U32byteArrayComparator>,
    #[cfg(not(test))] PointRangeBytes: search::point_range_query::ScorerSupplierImpl1<PointValues<IRC>, ByteByteArrayComparator>,
    MergePoint: search::point_in_set_query::MergePointScorerSupplier<PointValues<IRC>>,
    SinglePoint: search::point_in_set_query::SinglePointScorerSupplier<PointValues<IRC>>,
    Synonym: search::synonym_query::SynonymScorerSupplier<IRCLeafReader<IRC>, SIM>,
    #[cfg(test)] StandardRewrite: crate::test_framework::core::search::multi_term::RewriteSupplier<std::rc::Rc<<IRCLeafReader<IRC> as LeafReader>::Terms>, StandardRewritingWeight>,
    #[cfg(test)] BlendedRewrite: crate::test_framework::core::search::multi_term::RewriteSupplier<std::rc::Rc<<IRCLeafReader<IRC> as LeafReader>::Terms>, BlendedRewritingWeight>,
    #[cfg(not(test))] StandardRewritePrefix: RewriteSupplier<IRC, search::prefix_query::PrefixQuery, StandardRewritingWeight>,
    #[cfg(not(test))] BlendedRewritePrefix: RewriteSupplier<IRC, search::prefix_query::PrefixQuery, BlendedRewritingWeight>,
    #[cfg(not(test))] StandardRewriteFuzzy: RewriteSupplier<IRC, search::fuzzy_query::FuzzyQuery, StandardRewritingWeight>,
    #[cfg(not(test))] BlendedRewriteFuzzy: RewriteSupplier<IRC, search::fuzzy_query::FuzzyQuery, BlendedRewritingWeight>,
    #[cfg(not(test))] StandardRewriteAutomaton: RewriteSupplier<IRC, search::automaton_query::AutomatonQuery, StandardRewritingWeight>,
    #[cfg(not(test))] BlendedRewriteAutomaton: RewriteSupplier<IRC, search::automaton_query::AutomatonQuery, BlendedRewritingWeight>,
    #[cfg(not(test))] StandardRewriteRegexp: RewriteSupplier<IRC, search::regexp_query::RegexpQuery, StandardRewritingWeight>,
    #[cfg(not(test))] BlendedRewriteRegexp: RewriteSupplier<IRC, search::regexp_query::RegexpQuery, BlendedRewritingWeight>,
    #[cfg(not(test))] StandardRewriteWildcard: RewriteSupplier<IRC, search::wildcard_query::WildcardQuery, StandardRewritingWeight>,
    #[cfg(not(test))] BlendedRewriteWildcard: RewriteSupplier<IRC, search::wildcard_query::WildcardQuery, BlendedRewritingWeight>,
    #[cfg(not(test))] StandardRewriteTermRange: RewriteSupplier<IRC, search::term_range_query::TermRangeQuery, StandardRewritingWeight>,
    #[cfg(not(test))] BlendedRewriteTermRange: RewriteSupplier<IRC, search::term_range_query::TermRangeQuery, BlendedRewritingWeight>,
    #[cfg(not(test))] StandardRewriteTermSet: RewriteSupplier<IRC, search::term_in_set_query::TermInSetQuery, StandardRewritingWeight>,
    #[cfg(not(test))] BlendedRewriteTermSet: RewriteSupplier<IRC, search::term_in_set_query::TermInSetQuery, BlendedRewritingWeight>,
    #[cfg(not(test))] StandardRewriteJoinTerms: RewriteSupplier<IRC, crate::join::terms_query::TermsQuery, StandardRewritingWeight>,
    #[cfg(not(test))] BlendedRewriteJoinTerms: RewriteSupplier<IRC, crate::join::terms_query::TermsQuery, BlendedRewritingWeight>,
    VectorScores: search::abstract_vector_similarity_query::VectorSimilarityScorerSupplier<search::abstract_vector_similarity_query::DocsIteratorImpl>,
    VectorFilteredByte: FilteredVectorSupplier<IRC, search::byte_vector_similarity_query::ByteVectorSimilarityQuery>,
    VectorFilteredFloat: FilteredVectorSupplier<IRC, search::float_vector_similarity_query::FloatVectorSimilarityQuery>,
    CacheMiss: search::lru_query_cache::ScorerSupplierImpl1<<IRCLeafReader<IRC> as LeafReader>::CacheHelper, IRC, SIM>,
    CacheHit: search::lru_query_cache::ScorerSupplierImpl2,
    RangeField: document::range_field_query::RangeFieldScorerSupplier<PointValues<IRC>>,
    #[cfg(not(test))] RangeFieldU64: document::range_field_query::RangeFieldScorerSupplier<PointValues<IRC>, U64byteArrayComparator>,
    #[cfg(not(test))] RangeFieldU32: document::range_field_query::RangeFieldScorerSupplier<PointValues<IRC>, U32byteArrayComparator>,
    #[cfg(not(test))] RangeFieldBytes: document::range_field_query::RangeFieldScorerSupplier<PointValues<IRC>, ByteByteArrayComparator>,
    SortedSetRange: document::sorted_set_doc_values_range_query::ScorerSupplierImpl3<crate::core::index::doc_values::SortedSet<IRCLeafReader<IRC>>>,
    LatLonDistance: document::lat_lon_point_distance_query::ScorerSupplierImpl<PointValues<IRC>>,
    LatLonFeature: document::lat_lon_point_distance_feature_query::ScorerSupplierImpl<document::lat_lon_point_distance_feature_query::SelectValue<IRC>>,
    Spatial: document::spatial_query::RelationScorerSupplier<PointValues<IRC>, std::sync::Arc<<document::lat_lon_point_query::LatLonPointQuery as document::spatial_query::SpatialQueryBase>::SpatialVisitor>>,
    LatLonShapeBoundingBox: document::spatial_query::RelationScorerSupplier<PointValues<IRC>, std::sync::Arc<<document::lat_lon_shape_bounding_box_query::LatLonShapeBoundingBoxQuery as document::spatial_query::SpatialQueryBase>::SpatialVisitor>>,
    LatLonShape: document::spatial_query::RelationScorerSupplier<PointValues<IRC>, std::sync::Arc<<document::lat_lon_shape_query::LatLonShapeQuery as document::spatial_query::SpatialQueryBase>::SpatialVisitor>>,
    LatLonShapeDocValues: document::base_shape_doc_values_query::ShapeDocValuesScorerSupplier<<IRCLeafReader<IRC> as LeafReader>::BinaryDocValues, document::lat_lon_shape_doc_values_query::LatLonShapeDocValuesQuery>,
    XYShape: document::spatial_query::RelationScorerSupplier<PointValues<IRC>, std::sync::Arc<<document::xy_shape_query::XYShapeQuery as document::spatial_query::SpatialQueryBase>::SpatialVisitor>>,
    XYShapeDocValues: document::base_shape_doc_values_query::ShapeDocValuesScorerSupplier<<IRCLeafReader<IRC> as LeafReader>::BinaryDocValues, document::xy_shape_doc_values_query::XYShapeDocValuesQuery>,
    XYPoint: document::xy_point_in_geometry_query::XYPointInGeometryScorerSupplier<PointValues<IRC>>,
    #[cfg(test)] Fake: crate::test::core::search::test_boolean2_scorer_supplier::FakeScorerSupplier,
    #[cfg(test)] Asserting: crate::test_framework::core::search::asserting_weight::AssertingScorerSupplier<IRC, SIM>,
    #[cfg(test)] WeightWrapper: crate::test::core::search::test_lru_query_cache::WeightWrapperScorerSupplier<IRC, SIM>,
    #[cfg(test)] CrazyMustUseBulk: crate::test_framework::core::search::query::CrazyMustUseBulkScorerSupplier,
    #[cfg(test)] TestLRU: crate::test_framework::core::search::query::TestLRUScorerSupplier,
    #[cfg(test)] DVCache: crate::test_framework::core::search::query::DVCacheScorerSupplier,
    #[cfg(test)] MaxScoreWrapper: crate::test_framework::core::search::query::ScorerSupplierImpl<IRC, SIM>,
  }
  inline {
    DocValues: search::doc_values_rewrite_method::DocValuesScorerSupplier,
    MatchAll: search::match_all_docs_query::MatchAllDocsScorerSupplier,
    PointAll: search::point_range_query::ScorerSupplierImpl,
    RangeAll: document::range_field_query::RangeFieldAllScorerSupplier,
    SpatialAll: document::spatial_query::ScorerSupplierImpl,
  }
}

impl<IRC: IndexReaderContext + 'static, SIM> ScorerSupplier<IRC, SIM>
  for BuiltinQueryScorerSupplier<IRC, SIM>
where
  SIM: Similarity,
{
  type Scorer = QueryWeightSsScorer<IRC, SIM>;
  type BulkScorer = QueryWeightSsBulkScorer<IRC, SIM>;
  fn get(
    &mut self,
    lead_cost: i64,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<QueryWeightSsScorer<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    dispatch_supplier!(&mut self.inner, |inner| {
      ScorerSupplier::<IRC, SIM>::get(inner, lead_cost, context, searcher)
        .map(QueryWeightSsScorer::<IRC, SIM>::new)
    })
  }
  fn bulk_scorer(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<QueryWeightSsBulkScorer<IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    dispatch_supplier!(&mut self.inner, |inner| {
      ScorerSupplier::<IRC, SIM>::bulk_scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsBulkScorer::<IRC, SIM>::new))
    })
  }
  fn default_bulk_scorer(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<search::weight::DefaultBulkScorer<QueryWeightSsScorer<IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    dispatch_supplier!(&mut self.inner, |inner| {
      ScorerSupplier::<IRC, SIM>::default_bulk_scorer(inner, context, searcher).map(|scorer| {
        search::weight::DefaultBulkScorer::new(QueryWeightSsScorer::<IRC, SIM>::new(scorer.scorer))
      })
    })
  }
  fn cost(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i64>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    dispatch_supplier!(&mut self.inner, |inner| ScorerSupplier::<IRC, SIM>::cost(
      inner, context, searcher
    ))
  }
  fn set_top_level_scoring_clause(&mut self) -> Result<()> {
    dispatch_supplier!(&mut self.inner, |inner| {
      ScorerSupplier::<IRC, SIM>::set_top_level_scoring_clause(inner)
    })
  }
  #[cfg(test)]
  fn as_any(&mut self) -> &mut dyn std::any::Any {
    dispatch_supplier!(&mut self.inner, |inner| ScorerSupplier::<IRC, SIM>::as_any(
      inner
    ))
  }
}

impl<IRC, S, SIM> From<search::weight::DefaultScorerSupplier<S>>
  for BuiltinQueryScorerSupplier<IRC, SIM>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
  S: search::scorer::Scorer
    + search::query_scorer::IntoQueryScorer<
      search::scorer_types::LeafScorerTypes<IRCLeafReader<IRC>, SIM>,
    > + 'static,
{
  fn from(value: search::weight::DefaultScorerSupplier<S>) -> Self {
    Self {
      inner: SupplierNode::Default(search::weight::DefaultScorerSupplier {
        scorer: value.scorer.map(QueryWeightSsScorer::<IRC, SIM>::new),
      }),
    }
  }
}

impl<IRC, S, SIM> From<Box<search::weight::DefaultScorerSupplier<S>>>
  for BuiltinQueryScorerSupplier<IRC, SIM>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
  S: search::scorer::Scorer
    + search::query_scorer::IntoQueryScorer<
      search::scorer_types::LeafScorerTypes<IRCLeafReader<IRC>, SIM>,
    > + 'static,
{
  fn from(value: Box<search::weight::DefaultScorerSupplier<S>>) -> Self {
    (*value).into()
  }
}
