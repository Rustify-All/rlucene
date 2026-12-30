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

//! Built-in scorer owners dispatch directly to concrete implementations through a vtable.
use crate::core::document::feature_double_values_source::FeatureDoubleValues;
use crate::core::document::feature_field::{
  LinearScorer, LogScorer, SaturationScorer, SigmoidScorer,
};
use crate::core::document::{
  base_shape_doc_values_query::ShapeDocValuesTwoPhaseIterator, binary_range_field_range_query,
  lat_lon_doc_values_box_query, lat_lon_doc_values_query, lat_lon_point_distance_feature_query,
  lat_lon_shape_doc_values_query::LatLonShapeDocValuesQuery, sorted_numeric_doc_values_range_query,
  sorted_numeric_doc_values_set_query, sorted_set_doc_values_range_query,
  xy_doc_values_point_in_geometry_query, xy_shape_doc_values_query::XYShapeDocValuesQuery,
};
use crate::core::geo::geometry::Geometry;
use crate::core::geo::lat_lon_geometry::{LatLonGeometryEnumComponent2D, LatLonGeometryType};
use crate::core::geo::xy_geometry::{XYGeometryEnum, XYGeometryType};
use crate::core::index::doc_values::NumericDocValuesEnum3WithEmpty;
use crate::core::index::doc_values::NumericDocValuesWithEmpty;
use crate::core::index::doc_values::{
  BinaryDocValuesWithEmpty, SortedDocValuesWithEmpty, SortedNumericDocValuesEnum3WithEmpty,
};
use crate::core::index::impacts_enum::ImpactsEnumEnum2;
use crate::core::index::singleton_sorted_numeric_doc_values::SingletonSortedNumericDocValues;
use crate::core::index::singleton_sorted_set_doc_values::SingletonSortedSetDocValues;
use crate::core::index::slow_impacts_enum::SlowImpactsEnum;
use crate::core::index::sorted_numeric_doc_values::SortedNumericDocValues;
use crate::core::index::sorted_set_doc_values::SortedSetDocValues;
use crate::core::index::sorted_set_doc_values_writer::SortedSetDocValuesEnum2;
use crate::core::search::approximation_disi::ApproximationBitSetAccess;
use crate::core::search::approximation_disi::ApproximationDISI;
use crate::core::search::block_max_conjunction_scorer::BlockMaxConjunctionScorer;
use crate::core::search::boolean_scorer_supplier::FilterScorerImpl;
use crate::core::search::conjunction_scorer::ConjunctionScorer;
use crate::core::search::constant_score_scorer::{
  ConstantScoreScorer, ConstantScoreTwoPhaseScorer, TopTpiState, TpiState,
};
use crate::core::search::disjunction_disi_approximation::DisjunctionDISIApproximation;
use crate::core::search::disjunction_max_scorer::DisjunctionMaxScorer;
use crate::core::search::disjunction_scorer::DisjunctionScorer;
use crate::core::search::disjunction_sum_scorer::DisjunctionSumScorer;
use crate::core::search::doc_id_set_iterator::{
  AllDISI, BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, EmptyDISI,
};
use crate::core::search::doc_id_set_iterator::{
  DocIdSetIteratorEnum2, DocIdSetIteratorEnum4, DocIdSetIteratorEnum5,
};
use crate::core::search::doc_values_range_iterator::DocValuesRangeIterator;
use crate::core::search::double_values::{DoubleValues, EmptyDoubleValues};
use crate::core::search::double_values_source::{
  ConstantDoubleValues, DoubleBitsDecoder, FieldDoubleValues, FloatBitsDecoder,
  LongToDoubleDecoder, LongToDoubleFunction, QueryDoubleValues, ScoresDoubleValues,
  TwoPhaseQueryDoubleValues,
};
use crate::core::search::exact_phrase_matcher::ExactPhraseMatcher;
use crate::core::search::multi_phrase_query::MultiPhrasePostingsEnum;
use crate::core::search::phrase_scorer::PhraseScorer;
use crate::core::search::phrase_weight::SimScorerType;
use crate::core::search::req_excl_scorer::ReqExclScorer;
use crate::core::search::req_opt_sum_scorer::ReqOptSumScorer;
use crate::core::search::scorable::{ChildScorable, FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, ScorerEnum2, ScorerEnum3, ScorerEnum4, TwoPhaseState};
use crate::core::search::scorer_types::{LeafScorerTypes, ScorerTypes};
use crate::core::search::similarities_impl::similarities::SimilaritySimScorer;
use crate::core::search::sloppy_phrase_matcher::SloppyPhraseMatcher;
use crate::core::search::sorted_numeric_selector::{
  FilterNumericDocValuesImpl1, FilterNumericDocValuesImpl2, SelectedNumericDocValues,
};
use crate::core::search::term_query::TermQuerySimScorer;
use crate::core::search::term_scorer::{ImpactsTermState, PostingsTermState, TermScorer};
use crate::core::search::two_phase_iterator::TwoPhaseIteratorEnum2;
use crate::core::search::two_phase_iterator::{
  TwoPhaseIterator, TwoPhaseIteratorAsDocIdSetIterator,
};
use crate::core::search::wand_scorer::WANDScorer;
use crate::core::search::{
  abstract_knn_vector_query, abstract_vector_similarity_query, doc_values_rewrite_method,
  index_sort_sorted_numeric_doc_values_range_query, lru_query_cache,
};
use crate::core::util::bit_set_iterator::BitSetIterator;
use crate::core::util::doc_id_set_builder::OwnedDocIdSetBuilderIterator;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::join::base_global_ordinal_scorer::BaseGlobalOrdinalScorer;
use crate::join::{global_ordinals_query, global_ordinals_with_score_query};
use crate::queries::function::docvalues::double_doc_values::DoubleRange;
use crate::queries::function::docvalues::int_doc_values::IntRange;
use crate::queries::function::docvalues::long_doc_values::LongRange;
use crate::queries::function::function_match_query::FunctionMatchTwoPhaseIterator;
use crate::queries::function::function_query::AllScorer;
use crate::queries::function::function_score_query::{
  FunctionScoreScorer, MultiplicativeBoostValues, QueryBoostValues,
};
use crate::queries::function::function_values::{FloatRange, FunctionValuesEnum};
use crate::queries::function::index_reader_functions::TermFreqDoubleValues;
use crate::queries::function::value_source::WrappedDoubleValues;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use crate::queries::function::valuesource::byte_knn_vector_field_source::ByteKnnVectorFieldSource;
use crate::queries::function::valuesource::byte_vector_similarity_function::ByteVectorSimilarityFunction;
use crate::queries::function::valuesource::bytes_ref_field_source::{
  BytesRefFieldValues, BytesRefRange,
};
use crate::queries::function::valuesource::const_knn_byte_vector_value_source::ConstKnnByteVectorValueSource;
use crate::queries::function::valuesource::const_knn_float_value_source::ConstKnnFloatValueSource;
use crate::queries::function::valuesource::const_value_source::ConstValues;
use crate::queries::function::valuesource::def_function::DefValues;
use crate::queries::function::valuesource::div_float_function::DivFloatFunction;
use crate::queries::function::valuesource::doc_freq_value_source::{
  ConstDoubleDocValues, ConstIntDocValues,
};
use crate::queries::function::valuesource::double_const_value_source::DoubleConstValues;
use crate::queries::function::valuesource::double_field_source::{
  DoubleFieldSource, DoubleFieldValues,
};
use crate::queries::function::valuesource::dual_float_function::DualFloatValues;
use crate::queries::function::valuesource::enum_field_source::EnumFieldValues;
use crate::queries::function::valuesource::float_field_source::{
  FloatFieldSource, FloatFieldValues,
};
use crate::queries::function::valuesource::float_knn_vector_field_source::FloatKnnVectorFieldSource;
use crate::queries::function::valuesource::float_vector_similarity_function::FloatVectorSimilarityFunction;
use crate::queries::function::valuesource::if_function::IfValues;
use crate::queries::function::valuesource::int_field_source::{IntFieldSource, IntFieldValues};
use crate::queries::function::valuesource::join_doc_freq_value_source::JoinDocFreqValues;
use crate::queries::function::valuesource::linear_float_function::LinearFloatValues;
use crate::queries::function::valuesource::literal_value_source::LiteralValues;
use crate::queries::function::valuesource::long_field_source::{LongFieldSource, LongFieldValues};
use crate::queries::function::valuesource::max_float_function::MaxFloatFunction;
use crate::queries::function::valuesource::min_float_function::MinFloatFunction;
use crate::queries::function::valuesource::multi_float_function::MultiFloatValues;
use crate::queries::function::valuesource::multi_valued_double_field_source::MultiValuedDoubleFieldSource;
use crate::queries::function::valuesource::multi_valued_float_field_source::MultiValuedFloatFieldSource;
use crate::queries::function::valuesource::multi_valued_int_field_source::MultiValuedIntFieldSource;
use crate::queries::function::valuesource::multi_valued_long_field_source::MultiValuedLongFieldSource;
use crate::queries::function::valuesource::norm_value_source::NormValues;
use crate::queries::function::valuesource::pow_float_function::PowFloatFunction;
use crate::queries::function::valuesource::product_float_function::ProductFloatFunction;
use crate::queries::function::valuesource::range_map_float_function::RangeMapFloatValues;
use crate::queries::function::valuesource::reciprocal_float_function::ReciprocalFloatValues;
use crate::queries::function::valuesource::scale_float_function::ScaleFloatValues;
use crate::queries::function::valuesource::sum_float_function::SumFloatFunction;
use crate::queries::function::valuesource::term_freq_value_source::TermFreqValues;
use crate::queries::function::valuesource::tf_value_source::TFValues;
use crate::queries::function::valuesource::total_term_freq_value_source::TotalTermFreqValues;
use crate::queries::function::valuesource::vector_field_function::VectorFieldFunction;
use crate::queries::function::valuesource::vector_similarity_function::VectorSimilarityValues;
use crate::queries::function::valuesource::vector_value_source::VectorValues;
use crate::queries::payloads::average_payload_function::AveragePayloadFunction;
use crate::queries::payloads::max_payload_function::MaxPayloadFunction;
use crate::queries::payloads::min_payload_function::MinPayloadFunction;
use crate::queries::payloads::payload_decoder::{CustomPayloadDecoder, FloatPayloadDecoder};
use crate::queries::payloads::payload_function::CustomPayloadFunction;
use crate::queries::payloads::payload_score_query::PayloadSpanScorer;
use crate::queries::payloads::sum_payload_function::SumPayloadFunction;
use crate::sandbox::search::term_automaton_scorer::TermAutomatonScorer;
use std::sync::Arc;

/// A scorer owner shared by heterogeneous and recursive built-in queries.
/// The dynamic boundary preserves the concrete iterator and borrowed-view interfaces.
pub struct BuiltinQueryScorer<ST: ScorerTypes> {
  inner: Box<dyn ScorerDispatch<ST>>,
}

pub trait IntoQueryScorer<ST: ScorerTypes> {
  fn into_query_scorer(self) -> BuiltinQueryScorer<ST>;

  /// Consumes a boxed scorer. The default moves the value out. Concrete dispatch
  /// implementations can pass the existing box directly to the owner.
  fn into_query_scorer_from_box(self: Box<Self>) -> BuiltinQueryScorer<ST>
  where
    Self: Sized,
  {
    (*self).into_query_scorer()
  }
}

// The concrete scorers retain their generic associated types. This private
// dispatch trait exposes operations on them without moving the state behind
// borrowed scorer views.
trait ScorerDispatch<ST: ScorerTypes>: DocIdSetIterator {
  // Widen document IDs at the dispatch boundary to allow register returns
  // on ARM64. The document iterator itself still uses i32 IDs.
  fn next_doc_i64(&mut self) -> Result<i64> {
    self.next_doc().map(i64::from)
  }
  fn advance_i64(&mut self, target: i32) -> Result<i64> {
    self.advance(target).map(i64::from)
  }
  fn score(&mut self) -> Result<f32>;
  fn smoothing_score(&mut self, doc: i32) -> Result<f32>;
  fn set_min_competitive_score(&mut self, min: f32) -> Result<()>;
  fn set_score(&mut self, score: f32) -> Result<()>;
  fn scorable_cost(&self) -> Result<i64>;
  fn get_children(&mut self) -> Result<Vec<ChildScorable<QueryChildScorable<'_, ST>>>>;
  fn scoring_doc_id(&mut self) -> Result<i32>;
  fn advance_shallow(&mut self, target: i32) -> Result<i32>;
  fn default_advance_shallow(&mut self, target: i32) -> Result<i32>;
  fn get_max_score(&mut self, upto: i32) -> Result<f32>;
  fn default_cost(&mut self) -> Result<i64>;
  fn has_two_phase_iterator(&self) -> TwoPhaseState;

  fn matches(&mut self) -> Result<bool>;
  fn match_cost(&self) -> f32;
  fn approximation_doc_id(&self) -> i32;
  fn approximation_cost(&self) -> Result<i64>;
  fn approximation_next_doc(&mut self) -> Result<i32>;
  fn approximation_advance(&mut self, target: i32) -> Result<i32>;
  fn approximation_slow_advance(&mut self, target: i32) -> Result<i32>;
  fn approximation_is_bit_iter(&self) -> bool;
  fn approximation_get(&self, index: usize) -> Result<bool>;
  fn approximation_set_doc_id(&mut self, doc: i32) -> Result<()>;
  fn approximation_bit_set_length(&self) -> Result<usize>;
  fn into_default_bulk(self: Box<Self>) -> DefaultQueryBulkScorer<ST>;
  #[cfg(test)]
  fn kind(&self) -> crate::core::search::scorer::ScorerKind;
}

macro_rules! scorer_dispatch {
  ($ty:ty, $owner:ident, $bulk:expr) => {
    impl<ST: ScorerTypes> ScorerDispatch<ST> for $ty {
      fn score(&mut self) -> Result<f32> {
        Scorable::score(self)
      }
      fn smoothing_score(&mut self, doc: i32) -> Result<f32> {
        Scorable::smoothing_score(self, doc)
      }
      fn set_min_competitive_score(&mut self, min: f32) -> Result<()> {
        Scorable::set_min_competitive_score(self, min)
      }
      fn set_score(&mut self, score: f32) -> Result<()> {
        FixedScore::set_score(self, score)
      }
      fn scorable_cost(&self) -> Result<i64> {
        Scorable::cost(self)
      }
      fn get_children(&mut self) -> Result<Vec<ChildScorable<QueryChildScorable<'_, ST>>>> {
        Ok(ChildScorable::map_children(
          Scorable::get_children(self)?,
          IntoQueryChild::into_query_child,
        ))
      }
      fn scoring_doc_id(&mut self) -> Result<i32> {
        Scorer::scoring_doc_id(self)
      }
      fn advance_shallow(&mut self, target: i32) -> Result<i32> {
        Scorer::advance_shallow(self, target)
      }
      fn default_advance_shallow(&mut self, target: i32) -> Result<i32> {
        Scorer::default_advance_shallow(self, target)
      }
      fn get_max_score(&mut self, upto: i32) -> Result<f32> {
        Scorer::get_max_score(self, upto)
      }
      fn default_cost(&mut self) -> Result<i64> {
        Scorer::default_cost(self)
      }
      fn has_two_phase_iterator(&self) -> TwoPhaseState {
        Scorer::has_two_phase_iterator(self)
      }

      fn matches(&mut self) -> Result<bool> {
        TwoPhaseIterator::matches(self)
      }
      fn match_cost(&self) -> f32 {
        TwoPhaseIterator::match_cost(self)
      }
      fn approximation_doc_id(&self) -> i32 {
        ApproximationDISI::approx_doc_id(self)
      }
      fn approximation_cost(&self) -> Result<i64> {
        ApproximationDISI::approx_cost(self)
      }
      fn approximation_next_doc(&mut self) -> Result<i32> {
        ApproximationDISI::approx_next_doc(self)
      }
      fn approximation_advance(&mut self, target: i32) -> Result<i32> {
        ApproximationDISI::approx_advance(self, target)
      }
      fn approximation_slow_advance(&mut self, target: i32) -> Result<i32> {
        ApproximationDISI::approx_slow_advance(self, target)
      }
      fn approximation_is_bit_iter(&self) -> bool {
        ApproximationBitSetAccess::approx_is_bit_iter(self)
      }
      fn approximation_get(&self, index: usize) -> Result<bool> {
        ApproximationBitSetAccess::approx_get(self, index)
      }
      fn approximation_set_doc_id(&mut self, doc: i32) -> Result<()> {
        ApproximationBitSetAccess::approx_set_doc_id(self, doc)
      }
      fn approximation_bit_set_length(&self) -> Result<usize> {
        ApproximationBitSetAccess::approx_bit_set_length(self)
      }
      fn into_default_bulk(self: Box<Self>) -> DefaultQueryBulkScorer<ST> {
        let $owner = self;
        $bulk
      }
      #[cfg(test)]
      fn kind(&self) -> crate::core::search::scorer::ScorerKind {
        Scorer::kind(self)
      }
    }
  };
}

macro_rules! boxed_query_bulk {
  ($variant:ident, $owner:ident) => {{
    #[cfg(test)]
    {
      DefaultQueryBulkScorer::$variant(crate::core::search::weight::DefaultBulkScorer::new($owner))
    }
    #[cfg(not(test))]
    {
      // The scorer already owns its box. Keep its type out of every collector's
      // default scoring loop while forwarding all operations to its original state.
      DefaultQueryBulkScorer::Shared(crate::core::search::weight::DefaultBulkScorer::new(
        BuiltinQueryScorer { inner: $owner },
      ))
    }
  }};
}

// A test-erased scorer already implements TestScorer. Share its forwarding
// methods and give DefaultBulkScorer the original scorer when it takes ownership.
macro_rules! convert_boxed_scorer {
  ($owner:expr) => {
    BuiltinQueryScorer { inner: $owner }
  };
  ($owner:expr, test) => {{
    #[cfg(not(test))]
    {
      convert_boxed_scorer!($owner)
    }
    #[cfg(test)]
    {
      let scorer: Box<dyn crate::test_framework::core::search::test_scorer::TestScorer> = $owner;
      scorer.into_query_scorer()
    }
  }};
}

macro_rules! scorer_nodes {
  (boxed { $( $(#[$attrs:meta])* $variant:ident: $ty:ty $(=> $erase_in:ident)?, )+ }
   inline_constant_score { $( $inline:ident: $inline_ty:ty, )+ }) => {
    pub(crate) enum DefaultQueryBulkScorer<ST: ScorerTypes> {
      #[cfg(test)] Fixture(crate::core::search::weight::DefaultBulkScorer<Box<dyn crate::test_framework::core::search::test_scorer::TestScorer>>),
      #[cfg(not(test))] Shared(crate::core::search::weight::DefaultBulkScorer<BuiltinQueryScorer<ST>>),
      $( #[cfg(test)] $(#[$attrs])* $(#[cfg(not($erase_in))])? $variant(crate::core::search::weight::DefaultBulkScorer<Box<$ty>>), )+
      $( #[cfg(not(test))] $inline(crate::core::search::weight::DefaultBulkScorer<$inline_ty>), )+
    }
    #[cfg(test)]
    impl<ST: ScorerTypes> DefaultQueryBulkScorer<ST> {
      fn from_test_scorer(scorer: Box<dyn crate::test_framework::core::search::test_scorer::TestScorer>) -> Self {
        Self::Fixture(crate::core::search::weight::DefaultBulkScorer::new(scorer))
      }
    }
    impl<ST: ScorerTypes> DefaultQueryBulkScorer<ST> {
      pub(super) fn set_min_competitive_score(&mut self, min_score: f32) -> Result<()> {
        match self {
          #[cfg(not(test))] Self::Shared(scorer) => Scorable::set_min_competitive_score(&mut scorer.scorer, min_score),
          $( #[cfg(test)] $(#[$attrs])* $(#[cfg(not($erase_in))])? Self::$variant(scorer) => Scorable::set_min_competitive_score(&mut scorer.scorer, min_score), )+
          $( #[cfg(not(test))] Self::$inline(scorer) => Scorable::set_min_competitive_score(&mut scorer.scorer, min_score), )+
          #[cfg(test)] Self::Fixture(scorer) => Scorable::set_min_competitive_score(&mut scorer.scorer, min_score),
        }
      }
    }
    impl<ST: ScorerTypes> crate::core::search::bulk_scorer::BulkScorer for DefaultQueryBulkScorer<ST> {
      fn score<CLC: crate::core::search::leaf_collector::LeafCollector, AB: crate::core::util::bits::Bits + ?Sized>(&mut self, collector: &mut CLC, accept_docs: Option<&AB>, min: i32, max: i32) -> Result<i32> {
        match self {
          #[cfg(not(test))] Self::Shared(scorer) => scorer.score(collector, accept_docs, min, max),
          $( #[cfg(test)] $(#[$attrs])* $(#[cfg(not($erase_in))])? Self::$variant(scorer) => scorer.score(collector, accept_docs, min, max), )+
          $( #[cfg(not(test))] Self::$inline(scorer) => scorer.score(collector, accept_docs, min, max), )+
          #[cfg(test)] Self::Fixture(scorer) => scorer.score(collector, accept_docs, min, max),
        }
      }
      fn cost(&mut self) -> Result<i64> {
        match self {
          #[cfg(not(test))] Self::Shared(scorer) => scorer.cost(),
          $( #[cfg(test)] $(#[$attrs])* $(#[cfg(not($erase_in))])? Self::$variant(scorer) => scorer.cost(), )+
          $( #[cfg(not(test))] Self::$inline(scorer) => scorer.cost(), )+
          #[cfg(test)] Self::Fixture(scorer) => scorer.cost(),
        }
      }
      #[cfg(test)]
      fn kind(&self) -> crate::core::search::bulk_scorer::BulkScorerKind { crate::core::search::bulk_scorer::BulkScorerKind::Default }
    }
    impl<ST: ScorerTypes> BuiltinQueryScorer<ST> {
      pub(crate) fn into_default_bulk(self) -> DefaultQueryBulkScorer<ST> {
        self.inner.into_default_bulk()
      }
    }
    $( $(#[$attrs])* $(#[cfg(not($erase_in))])? scorer_dispatch!($ty, owner, boxed_query_bulk!($variant, owner)); )+
    $( scorer_dispatch!($inline_ty, owner, {
      #[cfg(not(test))]
      {
        DefaultQueryBulkScorer::$inline(crate::core::search::weight::DefaultBulkScorer::new(*owner))
      }
      #[cfg(test)]
      {
        DefaultQueryBulkScorer::from_test_scorer(owner)
      }
    }); )+
    #[cfg(test)]
    scorer_dispatch!(Box<dyn crate::test_framework::core::search::test_scorer::TestScorer>, owner, DefaultQueryBulkScorer::from_test_scorer(*owner));

    $( $(#[$attrs])* impl<ST: ScorerTypes> IntoQueryScorer<ST> for $ty {
      fn into_query_scorer(self) -> BuiltinQueryScorer<ST> {
        convert_boxed_scorer!(Box::new(self) $(, $erase_in)?)
      }
      fn into_query_scorer_from_box(self: Box<Self>) -> BuiltinQueryScorer<ST> {
        convert_boxed_scorer!(self $(, $erase_in)?)
      }
    } )+

    $( impl<ST: ScorerTypes> IntoQueryScorer<ST> for $inline_ty {
      fn into_query_scorer(self) -> BuiltinQueryScorer<ST> {
        BuiltinQueryScorer { inner: Box::new(self) }
      }
      fn into_query_scorer_from_box(self: Box<Self>) -> BuiltinQueryScorer<ST> {
        BuiltinQueryScorer { inner: self }
      }
    } )+

  };
}

type PayloadSpanScorerFor<ST, D, F> = PayloadSpanScorer<
  <ST as ScorerTypes>::Posting,
  Arc<SimilaritySimScorer<<ST as ScorerTypes>::Similarity>>,
  <ST as ScorerTypes>::Norm,
  D,
  F,
>;

type OwnedSortedNumeric<ST> = SortedNumericDocValuesEnum3WithEmpty<
  <ST as ScorerTypes>::SortedNumeric,
  SingletonSortedNumericDocValues<<ST as ScorerTypes>::Numeric>,
>;
type QueryNumeric<ST> = NumericDocValuesWithEmpty<<ST as ScorerTypes>::Numeric>;
type QuerySelectedNumeric<ST> = SelectedNumericDocValues<OwnedSortedNumeric<ST>>;
type QueryBinary<ST> = BinaryDocValuesWithEmpty<<ST as ScorerTypes>::Binary>;
type QuerySorted<ST> = SortedDocValuesWithEmpty<<ST as ScorerTypes>::Sorted>;
type QueryFunctionValues<ST> = FunctionValuesEnum<
  QueryNumeric<ST>,
  QuerySelectedNumeric<ST>,
  QueryBinary<ST>,
  QuerySorted<ST>,
  <ST as ScorerTypes>::Terms,
  <ST as ScorerTypes>::Norm,
  <ST as ScorerTypes>::ByteVectors,
  <ST as ScorerTypes>::FloatVectors,
>;
type QueryBytesRefValues<ST> = BytesRefFieldValues<QueryBinary<ST>, QuerySorted<ST>>;
type QueryIfValues<ST> = IfValues<QueryFunctionValues<ST>>;
type QueryDefValues<ST> = DefValues<QueryFunctionValues<ST>>;
type QueryMultiFloatValues<ST, F> = MultiFloatValues<F, QueryFunctionValues<ST>>;
type QueryDualFloatValues<ST, F> = DualFloatValues<F, QueryFunctionValues<ST>>;
type QueryVectorValues<ST, F> = VectorSimilarityValues<F, QueryFunctionValues<ST>>;
type QueryLinearFloatValues<ST> = LinearFloatValues<QueryFunctionValues<ST>>;
type QueryReciprocalFloatValues<ST> = ReciprocalFloatValues<QueryFunctionValues<ST>>;
type QueryScaleFloatValues<ST> = ScaleFloatValues<QueryFunctionValues<ST>>;
type QueryRangeMapFloatValues<ST> = RangeMapFloatValues<QueryFunctionValues<ST>>;

type FieldFunctionMatchTwoPhase<ST, D> =
  FunctionMatchTwoPhaseIterator<FieldDoubleValues<<ST as ScorerTypes>::Numeric, D>>;
type QueryFunctionMatch<ST> =
  FunctionMatchTwoPhaseIterator<QueryDoubleValues<BuiltinQueryScorer<ST>>>;
type TwoPhaseQueryFunctionMatch<ST> =
  FunctionMatchTwoPhaseIterator<TwoPhaseQueryDoubleValues<BuiltinQueryScorer<ST>>>;
type QueryBoostFunctionMatch<V> = FunctionMatchTwoPhaseIterator<QueryBoostValues<V>>;
type QueryFunctionScore<ST, V> = FunctionScoreScorer<BuiltinQueryScorer<ST>, V>;
type BoostFunctionScore<ST, V> = QueryFunctionScore<ST, MultiplicativeBoostValues<V>>;
type ScoreField<ST, D> = FieldDoubleValues<<ST as ScorerTypes>::Numeric, D>;
type ScoreQuery<ST> = QueryDoubleValues<BuiltinQueryScorer<ST>>;
type ScoreTwoPhaseQuery<ST> = TwoPhaseQueryDoubleValues<BuiltinQueryScorer<ST>>;
type OwnedSortedSet<ST> = SortedSetDocValuesEnum2<
  <ST as ScorerTypes>::SortedSet,
  SingletonSortedSetDocValues<SortedDocValuesWithEmpty<<ST as ScorerTypes>::Sorted>>,
>;
type SingletonNumeric<ST> = <OwnedSortedNumeric<ST> as SortedNumericDocValues>::NumericDocValues;
type SingletonSorted<ST> = <OwnedSortedSet<ST> as SortedSetDocValues>::SortedDocValues;
type NumericRangeSingleton<ST> =
  sorted_numeric_doc_values_range_query::TwoPhaseIterator3<SingletonNumeric<ST>>;
type NumericRangeMulti<ST> =
  sorted_numeric_doc_values_range_query::TwoPhaseIterator4<OwnedSortedNumeric<ST>>;
type NumericSetTwoPhase<ST> = TwoPhaseIteratorEnum2<
  sorted_numeric_doc_values_set_query::TwoPhaseIterator1<SingletonNumeric<ST>>,
  sorted_numeric_doc_values_set_query::TwoPhaseIterator2<OwnedSortedNumeric<ST>>,
>;
type SortedRangeTwoPhase<ST> = TwoPhaseIteratorEnum2<
  sorted_set_doc_values_range_query::TwoPhaseIterator5<SingletonSorted<ST>>,
  sorted_set_doc_values_range_query::TwoPhaseIterator6<OwnedSortedSet<ST>>,
>;
type SortedTermSetTwoPhase<ST> = TwoPhaseIteratorEnum2<
  doc_values_rewrite_method::SingletonTermSetTwoPhaseIterator<SingletonSorted<ST>>,
  doc_values_rewrite_method::SortedSetTermSetTwoPhaseIterator<OwnedSortedSet<ST>>,
>;
type DistanceValues<ST> = NumericDocValuesEnum3WithEmpty<
  lat_lon_point_distance_feature_query::NumericDocValuesImpl<<ST as ScorerTypes>::SortedNumeric>,
  <ST as ScorerTypes>::Numeric,
>;
type FieldExistsIterator<ST> = DocIdSetIteratorEnum4<
  <ST as ScorerTypes>::ByteIterator,
  <ST as ScorerTypes>::FloatIterator,
  <ST as ScorerTypes>::Norm,
  DocIdSetIteratorEnum5<
    <ST as ScorerTypes>::Numeric,
    <ST as ScorerTypes>::Binary,
    <ST as ScorerTypes>::Sorted,
    <ST as ScorerTypes>::SortedNumeric,
    <ST as ScorerTypes>::SortedSet,
  >,
>;
crate::either_docidsetiterator_named!(pub(crate) FieldExistsSortedSetIterator { Cursor: D });
crate::either_docidsetiterator_named!(pub(crate) FieldExistsSortedNumericIterator { Cursor: D });

type BlendedIterator<ST> = DisjunctionDISIApproximation<
  ConstantScoreScorer<
    crate::core::search::constant_score_scorer::DisiState<
      DocIdSetIteratorEnum2<OwnedDocIdSetBuilderIterator, <ST as ScorerTypes>::Posting>,
    >,
  >,
>;

type GlobalOrdinalScorer<ST, D, M> = BaseGlobalOrdinalScorer<BuiltinQueryScorer<ST>, D, M>;

scorer_nodes! {
  boxed {
    #[cfg(test)] SharedBitSet: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<BitSetIterator<Arc<FixedBitSet>>>> => test,
    #[cfg(test)] SharedBitSetTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopDisiState<BitSetIterator<Arc<FixedBitSet>>>> => test,
    #[cfg(test)] BlockScore: crate::test_framework::core::search::block_score_query_wrapper::BlockScoreScorer,
    #[cfg(test)] RandomApproximation: crate::test_framework::core::search::random_approximation_query::RandomApproximationScorer<BuiltinQueryScorer<ST>>,
    #[cfg(test)] MaxScoreWrapper: crate::test_framework::core::search::query::MaxScoreWrapperScorer<BuiltinQueryScorer<ST>>,
    #[cfg(test)] NumericDocValuesScore: crate::test::join::test_join_util::NumericDocValuesScoreScorer<BuiltinQueryScorer<ST>, ST::Numeric>,
    GlobalOrdinalsMap: GlobalOrdinalScorer<ST, ST::Sorted, global_ordinals_query::OrdinalMapScorer<false>>,
    GlobalOrdinalsMapEmpty: GlobalOrdinalScorer<ST, crate::core::index::doc_values::EmptySorted, global_ordinals_query::OrdinalMapScorer<true>>,
    GlobalOrdinalsMapScore: GlobalOrdinalScorer<ST, ST::Sorted, global_ordinals_with_score_query::OrdinalMapScorer<false, false>>,
    GlobalOrdinalsMapAvg: GlobalOrdinalScorer<ST, ST::Sorted, global_ordinals_with_score_query::OrdinalMapScorer<true, false>>,
    GlobalOrdinalsMapNoScore: GlobalOrdinalScorer<ST, ST::Sorted, global_ordinals_with_score_query::OrdinalMapScorer<false, true>>,
    GlobalOrdinalsSegment: GlobalOrdinalScorer<ST, ST::Sorted, global_ordinals_query::SegmentOrdinalScorer<false>>,
    GlobalOrdinalsSegmentEmpty: GlobalOrdinalScorer<ST, crate::core::index::doc_values::EmptySorted, global_ordinals_query::SegmentOrdinalScorer<true>>,
    GlobalOrdinalsSegmentScore: GlobalOrdinalScorer<ST, ST::Sorted, global_ordinals_with_score_query::SegmentOrdinalScorer<false, false>>,
    GlobalOrdinalsSegmentAvg: GlobalOrdinalScorer<ST, ST::Sorted, global_ordinals_with_score_query::SegmentOrdinalScorer<true, false>>,
    GlobalOrdinalsSegmentNoScore: GlobalOrdinalScorer<ST, ST::Sorted, global_ordinals_with_score_query::SegmentOrdinalScorer<false, true>>,
    ParentChildrenBlockJoin: crate::join::parent_children_block_join_query::ParentChildrenBlockJoinScorer<BuiltinQueryScorer<ST>>,
    PointInSetIncludingScore: crate::join::point_in_set_including_score_query::PointInSetIncludingScoreScorer,
    TermsIncludingScore: crate::join::terms_including_score_query::SVInOrderScorer,
    ToChildBlockJoin: crate::join::to_child_block_join_query::ToChildBlockJoinScorer<BuiltinQueryScorer<ST>>,
    ToParentBlockJoin: crate::join::to_parent_block_join_query::BlockJoinScorer<BuiltinQueryScorer<ST>, false>,
    ToParentBlockJoinTwoPhase: crate::join::to_parent_block_join_query::BlockJoinScorer<BuiltinQueryScorer<ST>, true>,
    Synonym: crate::core::search::synonym_query::SynonymScorer<ST, ST::Similarity>,
    SynonymTerm: crate::core::search::synonym_query::SynonymTermScorer<ST, ST::Similarity>,
    Interval: crate::queries::intervals::IntervalScorer<ST::Posting> => test,
    BoostedSynonymTerm: crate::core::search::synonym_query::FreqBoostTermScorer<ST, ST::Similarity>,

    PhraseExact: PhraseScorer<ExactPhraseMatcher<ImpactsEnumEnum2<ST::Impacts, SlowImpactsEnum<ST::Posting>>, Arc<SimScorerType<ST::Similarity>>>, ST::Norm, false> => test,
    PhraseSloppy: PhraseScorer<SloppyPhraseMatcher<ImpactsEnumEnum2<ST::Impacts, SlowImpactsEnum<ST::Posting>>, Arc<SimScorerType<ST::Similarity>>>, ST::Norm, false> => test,
    PhraseTopExact: PhraseScorer<ExactPhraseMatcher<ImpactsEnumEnum2<ST::Impacts, SlowImpactsEnum<ST::Posting>>, Arc<SimScorerType<ST::Similarity>>, true>, ST::Norm, true> => test,
    PhraseTopSloppy: PhraseScorer<SloppyPhraseMatcher<ImpactsEnumEnum2<ST::Impacts, SlowImpactsEnum<ST::Posting>>, Arc<SimScorerType<ST::Similarity>>>, ST::Norm, true> => test,
    MultiPhraseExact: PhraseScorer<ExactPhraseMatcher<SlowImpactsEnum<MultiPhrasePostingsEnum<ST::Posting>>, Arc<SimScorerType<ST::Similarity>>>, ST::Norm, false> => test,
    MultiPhraseSloppy: PhraseScorer<SloppyPhraseMatcher<SlowImpactsEnum<MultiPhrasePostingsEnum<ST::Posting>>, Arc<SimScorerType<ST::Similarity>>>, ST::Norm, false> => test,
    MultiPhraseTopExact: PhraseScorer<ExactPhraseMatcher<SlowImpactsEnum<MultiPhrasePostingsEnum<ST::Posting>>, Arc<SimScorerType<ST::Similarity>>, true>, ST::Norm, true> => test,
    MultiPhraseTopSloppy: PhraseScorer<SloppyPhraseMatcher<SlowImpactsEnum<MultiPhrasePostingsEnum<ST::Posting>>, Arc<SimScorerType<ST::Similarity>>>, ST::Norm, true> => test,
    Span: crate::queries::span::span_scorer::SpanScorer<crate::queries::span::span_query::SpanQuerySpans<ST::Posting>, Arc<SimilaritySimScorer<ST::Similarity>>, ST::Norm> => test,
    SpanTerm: crate::queries::span::span_scorer::SpanScorer<crate::queries::span::term_spans::TermSpans<ST::Posting>, Arc<SimilaritySimScorer<ST::Similarity>>, ST::Norm> => test,
    PayloadFloatAverage: PayloadSpanScorerFor<ST, FloatPayloadDecoder, AveragePayloadFunction> => test,
    PayloadFloatMin: PayloadSpanScorerFor<ST, FloatPayloadDecoder, MinPayloadFunction> => test,
    PayloadFloatMax: PayloadSpanScorerFor<ST, FloatPayloadDecoder, MaxPayloadFunction> => test,
    PayloadFloatSum: PayloadSpanScorerFor<ST, FloatPayloadDecoder, SumPayloadFunction> => test,
    PayloadFloatCustom: PayloadSpanScorerFor<ST, FloatPayloadDecoder, CustomPayloadFunction> => test,
    PayloadCustomAverage: PayloadSpanScorerFor<ST, CustomPayloadDecoder, AveragePayloadFunction> => test,
    PayloadCustomMin: PayloadSpanScorerFor<ST, CustomPayloadDecoder, MinPayloadFunction> => test,
    PayloadCustomMax: PayloadSpanScorerFor<ST, CustomPayloadDecoder, MaxPayloadFunction> => test,
    PayloadCustomSum: PayloadSpanScorerFor<ST, CustomPayloadDecoder, SumPayloadFunction> => test,
    PayloadCustomDecoderAndFunction: PayloadSpanScorerFor<ST, CustomPayloadDecoder, CustomPayloadFunction> => test,
    SpatialSet: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<DocIdSetIteratorEnum2<EmptyDISI, BitSetIterator<FixedBitSet>>>> => test,
    SpatialSetTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopDisiState<DocIdSetIteratorEnum2<EmptyDISI, BitSetIterator<FixedBitSet>>>> => test,
    CachedSet: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<lru_query_cache::CacheAndCountDISI>> => test,
    CachedSetTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopDisiState<lru_query_cache::CacheAndCountDISI>> => test,
    CachedSetOrEmpty: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<lru_query_cache::DISI>> => test,
    CachedSetOrEmptyTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopDisiState<lru_query_cache::DISI>> => test,
    SortedRangeIterator: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<sorted_numeric_doc_values_range_query::DISI>> => test,
    SortedRangeIteratorTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopDisiState<sorted_numeric_doc_values_range_query::DISI>> => test,
    IndexSortedIterator: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<index_sort_sorted_numeric_doc_values_range_query::IteratorAndCountDisi<SingletonNumeric<ST>>>> => test,
    IndexSortedIteratorTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopDisiState<index_sort_sorted_numeric_doc_values_range_query::IteratorAndCountDisi<SingletonNumeric<ST>>>> => test,
    FieldExists: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<FieldExistsIterator<ST>>> => test,
    FieldExistsTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopDisiState<FieldExistsIterator<ST>>> => test,
    FieldExistsSortedSet: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<FieldExistsSortedSetIterator<ST::SortedSet>>> => test,
    FieldExistsSortedNumeric: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<FieldExistsSortedNumericIterator<ST::SortedNumeric>>> => test,
    BlendedTerms: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<BlendedIterator<ST>>> => test,
    BlendedTermsTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopDisiState<BlendedIterator<ST>>> => test,
    BinaryRange: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<binary_range_field_range_query::BinaryRangeFieldRangeTPI<BinaryDocValuesWithEmpty<ST::Binary>>>> => test,
    BinaryRangeTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<binary_range_field_range_query::BinaryRangeFieldRangeTPI<BinaryDocValuesWithEmpty<ST::Binary>>>> => test,
    FunctionConst: AllScorer<ConstValues> => test,
    FunctionSumFloat: AllScorer<QueryMultiFloatValues<ST,SumFloatFunction>> => test,
    FunctionProductFloat: AllScorer<QueryMultiFloatValues<ST,ProductFloatFunction>> => test,
    FunctionMaxFloat: AllScorer<QueryMultiFloatValues<ST,MaxFloatFunction>> => test,
    FunctionMinFloat: AllScorer<QueryMultiFloatValues<ST,MinFloatFunction>> => test,
    FunctionDivFloat: AllScorer<QueryDualFloatValues<ST,DivFloatFunction>> => test,
    FunctionPowFloat: AllScorer<QueryDualFloatValues<ST,PowFloatFunction>> => test,
    FunctionLinearFloat: AllScorer<QueryLinearFloatValues<ST>> => test,
    FunctionReciprocalFloat: AllScorer<QueryReciprocalFloatValues<ST>> => test,
    FunctionScaleFloat: AllScorer<QueryScaleFloatValues<ST>> => test,
    FunctionRangeMapFloat: AllScorer<QueryRangeMapFloatValues<ST>> => test,
    FunctionIf: AllScorer<QueryIfValues<ST>> => test,
    FunctionDef: AllScorer<QueryDefValues<ST>> => test,
    FunctionVector: AllScorer<VectorValues<QueryFunctionValues<ST>>> => test,
    FunctionJoinDocFreq: AllScorer<JoinDocFreqValues<QuerySorted<ST>,ST::Terms>> => test,
    FunctionBytesRef: AllScorer<QueryBytesRefValues<ST>> => test,
    FunctionLiteral: AllScorer<LiteralValues> => test,
    FunctionIDF: AllScorer<ConstDoubleDocValues> => test,
    FunctionTermFreq: AllScorer<TermFreqValues<ST::Terms>> => test,
    FunctionTF: AllScorer<TFValues<ST::Terms>> => test,
    FunctionNorm: AllScorer<NormValues<ST::Norm>> => test,
    FunctionByteKnnVectorField: AllScorer<VectorFieldFunction<ByteKnnVectorFieldSource,ST::ByteVectors>> => test,
    FunctionFloatKnnVectorField: AllScorer<VectorFieldFunction<FloatKnnVectorFieldSource,ST::FloatVectors>> => test,
    FunctionConstKnnByteVector: AllScorer<ConstKnnByteVectorValueSource> => test,
    FunctionConstKnnFloat: AllScorer<ConstKnnFloatValueSource> => test,
    FunctionByteVectorSimilarity: AllScorer<QueryVectorValues<ST,ByteVectorSimilarityFunction>> => test,
    FunctionFloatVectorSimilarity: AllScorer<QueryVectorValues<ST,FloatVectorSimilarityFunction>> => test,
    FunctionConstInt: AllScorer<ConstIntDocValues> => test,
    FunctionTotalTermFreq: AllScorer<TotalTermFreqValues> => test,
    FunctionDoubleConst: AllScorer<DoubleConstValues> => test,
    FunctionEnumField: AllScorer<EnumFieldValues<NumericDocValuesWithEmpty<ST::Numeric>>> => test,
    FunctionInt: AllScorer<IntFieldValues<IntFieldSource,NumericDocValuesWithEmpty<ST::Numeric>>> => test,
    FunctionFloat: AllScorer<FloatFieldValues<FloatFieldSource,NumericDocValuesWithEmpty<ST::Numeric>>> => test,
    FunctionDouble: AllScorer<DoubleFieldValues<DoubleFieldSource,NumericDocValuesWithEmpty<ST::Numeric>>> => test,
    FunctionLong: AllScorer<LongFieldValues<LongFieldSource,NumericDocValuesWithEmpty<ST::Numeric>>> => test,
    FunctionMultiValuedInt: AllScorer<IntFieldValues<MultiValuedIntFieldSource,SelectedNumericDocValues<OwnedSortedNumeric<ST>>>> => test,
    FunctionMultiValuedFloat: AllScorer<FloatFieldValues<MultiValuedFloatFieldSource,FilterNumericDocValuesImpl1<SelectedNumericDocValues<OwnedSortedNumeric<ST>>>>> => test,
    FunctionMultiValuedDouble: AllScorer<DoubleFieldValues<MultiValuedDoubleFieldSource,FilterNumericDocValuesImpl2<SelectedNumericDocValues<OwnedSortedNumeric<ST>>>>> => test,
    FunctionMultiValuedLong: AllScorer<LongFieldValues<MultiValuedLongFieldSource,SelectedNumericDocValues<OwnedSortedNumeric<ST>>>> => test,
    FunctionRangeConst: ValueSourceScorer<ConstValues,FloatRange> => test,
    FunctionRangeSumFloat: ValueSourceScorer<QueryMultiFloatValues<ST,SumFloatFunction>,FloatRange> => test,
    FunctionRangeProductFloat: ValueSourceScorer<QueryMultiFloatValues<ST,ProductFloatFunction>,FloatRange> => test,
    FunctionRangeMaxFloat: ValueSourceScorer<QueryMultiFloatValues<ST,MaxFloatFunction>,FloatRange> => test,
    FunctionRangeMinFloat: ValueSourceScorer<QueryMultiFloatValues<ST,MinFloatFunction>,FloatRange> => test,
    FunctionRangeDivFloat: ValueSourceScorer<QueryDualFloatValues<ST,DivFloatFunction>,FloatRange> => test,
    FunctionRangePowFloat: ValueSourceScorer<QueryDualFloatValues<ST,PowFloatFunction>,FloatRange> => test,
    FunctionRangeLinearFloat: ValueSourceScorer<QueryLinearFloatValues<ST>,FloatRange> => test,
    FunctionRangeReciprocalFloat: ValueSourceScorer<QueryReciprocalFloatValues<ST>,FloatRange> => test,
    FunctionRangeScaleFloat: ValueSourceScorer<QueryScaleFloatValues<ST>,FloatRange> => test,
    FunctionRangeRangeMapFloat: ValueSourceScorer<QueryRangeMapFloatValues<ST>,FloatRange> => test,
    FunctionRangeIf: ValueSourceScorer<QueryIfValues<ST>,FloatRange> => test,
    FunctionRangeDef: ValueSourceScorer<QueryDefValues<ST>,FloatRange> => test,
    FunctionRangeVector: ValueSourceScorer<VectorValues<QueryFunctionValues<ST>>,FloatRange> => test,
    FunctionRangeJoinDocFreq: ValueSourceScorer<JoinDocFreqValues<QuerySorted<ST>,ST::Terms>,IntRange> => test,
    FunctionRangeBytesRef: ValueSourceScorer<QueryBytesRefValues<ST>,BytesRefRange> => test,
    FunctionRangeLiteral: ValueSourceScorer<LiteralValues,FloatRange> => test,
    FunctionRangeIDF: ValueSourceScorer<ConstDoubleDocValues,DoubleRange> => test,
    FunctionRangeTermFreq: ValueSourceScorer<TermFreqValues<ST::Terms>,IntRange> => test,
    FunctionRangeTF: ValueSourceScorer<TFValues<ST::Terms>,FloatRange> => test,
    FunctionRangeNorm: ValueSourceScorer<NormValues<ST::Norm>,FloatRange> => test,
    FunctionRangeByteKnnVectorField: ValueSourceScorer<VectorFieldFunction<ByteKnnVectorFieldSource,ST::ByteVectors>,FloatRange> => test,
    FunctionRangeFloatKnnVectorField: ValueSourceScorer<VectorFieldFunction<FloatKnnVectorFieldSource,ST::FloatVectors>,FloatRange> => test,
    FunctionRangeConstKnnByteVector: ValueSourceScorer<ConstKnnByteVectorValueSource,FloatRange> => test,
    FunctionRangeConstKnnFloat: ValueSourceScorer<ConstKnnFloatValueSource,FloatRange> => test,
    FunctionRangeByteVectorSimilarity: ValueSourceScorer<QueryVectorValues<ST,ByteVectorSimilarityFunction>,FloatRange> => test,
    FunctionRangeFloatVectorSimilarity: ValueSourceScorer<QueryVectorValues<ST,FloatVectorSimilarityFunction>,FloatRange> => test,
    FunctionRangeConstInt: ValueSourceScorer<ConstIntDocValues,IntRange> => test,
    FunctionRangeTotalTermFreq: ValueSourceScorer<TotalTermFreqValues,LongRange> => test,
    FunctionRangeDoubleConst: ValueSourceScorer<DoubleConstValues,DoubleRange> => test,
    FunctionRangeEnumField: ValueSourceScorer<EnumFieldValues<NumericDocValuesWithEmpty<ST::Numeric>>,IntRange> => test,
    FunctionRangeInt: ValueSourceScorer<IntFieldValues<IntFieldSource,NumericDocValuesWithEmpty<ST::Numeric>>,IntRange> => test,
    FunctionRangeFloat: ValueSourceScorer<FloatFieldValues<FloatFieldSource,NumericDocValuesWithEmpty<ST::Numeric>>,FloatRange> => test,
    FunctionRangeDouble: ValueSourceScorer<DoubleFieldValues<DoubleFieldSource,NumericDocValuesWithEmpty<ST::Numeric>>,DoubleRange> => test,
    FunctionRangeLong: ValueSourceScorer<LongFieldValues<LongFieldSource,NumericDocValuesWithEmpty<ST::Numeric>>,LongRange> => test,
    FunctionRangeMultiValuedInt: ValueSourceScorer<IntFieldValues<MultiValuedIntFieldSource,SelectedNumericDocValues<OwnedSortedNumeric<ST>>>,IntRange> => test,
    FunctionRangeMultiValuedFloat: ValueSourceScorer<FloatFieldValues<MultiValuedFloatFieldSource,FilterNumericDocValuesImpl1<SelectedNumericDocValues<OwnedSortedNumeric<ST>>>>,FloatRange> => test,
    FunctionRangeMultiValuedDouble: ValueSourceScorer<DoubleFieldValues<MultiValuedDoubleFieldSource,FilterNumericDocValuesImpl2<SelectedNumericDocValues<OwnedSortedNumeric<ST>>>>,DoubleRange> => test,
    FunctionRangeMultiValuedLong: ValueSourceScorer<LongFieldValues<MultiValuedLongFieldSource,SelectedNumericDocValues<OwnedSortedNumeric<ST>>>,LongRange> => test,
    FunctionMatchDoubleField: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<FieldFunctionMatchTwoPhase<ST, DoubleBitsDecoder>>> => test,
    FunctionMatchDoubleFieldTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<FieldFunctionMatchTwoPhase<ST, DoubleBitsDecoder>>> => test,
    FunctionMatchFloatField: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<FieldFunctionMatchTwoPhase<ST, FloatBitsDecoder>>> => test,
    FunctionMatchFloatFieldTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<FieldFunctionMatchTwoPhase<ST, FloatBitsDecoder>>> => test,
    FunctionMatchLongField: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<FieldFunctionMatchTwoPhase<ST, LongToDoubleDecoder>>> => test,
    FunctionMatchLongFieldTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<FieldFunctionMatchTwoPhase<ST, LongToDoubleDecoder>>> => test,
    FunctionMatchCustomField: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<FieldFunctionMatchTwoPhase<ST, LongToDoubleFunction>>> => test,
    FunctionMatchCustomFieldTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<FieldFunctionMatchTwoPhase<ST, LongToDoubleFunction>>> => test,
    FunctionMatchTermFreq: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<FunctionMatchTwoPhaseIterator<TermFreqDoubleValues<ST::Posting>>>> => test,
    FunctionMatchTermFreqTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<FunctionMatchTwoPhaseIterator<TermFreqDoubleValues<ST::Posting>>>> => test,
    FunctionMatchFeature: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<FunctionMatchTwoPhaseIterator<FeatureDoubleValues<ST::Posting>>>> => test,
    FunctionMatchFeatureTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<FunctionMatchTwoPhaseIterator<FeatureDoubleValues<ST::Posting>>>> => test,
    FunctionMatchConstant: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<FunctionMatchTwoPhaseIterator<ConstantDoubleValues>>> => test,
    FunctionMatchConstantTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<FunctionMatchTwoPhaseIterator<ConstantDoubleValues>>> => test,
    FunctionMatchEmpty: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<FunctionMatchTwoPhaseIterator<EmptyDoubleValues>>> => test,
    FunctionMatchEmptyTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<FunctionMatchTwoPhaseIterator<EmptyDoubleValues>>> => test,
    FunctionMatchQuery: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<QueryFunctionMatch<ST>>> => test,
    FunctionMatchQueryTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<QueryFunctionMatch<ST>>> => test,
    FunctionMatchTwoPhaseQuery: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<TwoPhaseQueryFunctionMatch<ST>>> => test,
    FunctionMatchTwoPhaseQueryTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<TwoPhaseQueryFunctionMatch<ST>>> => test,
    FunctionMatchQueryBoost: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<QueryBoostFunctionMatch<ScoreQuery<ST>>>> => test,
    FunctionMatchQueryBoostTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<QueryBoostFunctionMatch<ScoreQuery<ST>>>> => test,
    FunctionMatchTwoPhaseQueryBoost: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<QueryBoostFunctionMatch<ScoreTwoPhaseQuery<ST>>>> => test,
    FunctionMatchTwoPhaseQueryBoostTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<QueryBoostFunctionMatch<ScoreTwoPhaseQuery<ST>>>> => test,
    FunctionMatchEmptyQueryBoost: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<QueryBoostFunctionMatch<EmptyDoubleValues>>> => test,
    FunctionMatchEmptyQueryBoostTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<QueryBoostFunctionMatch<EmptyDoubleValues>>> => test,
    FunctionScoreDoubleField: QueryFunctionScore<ST, ScoreField<ST, DoubleBitsDecoder>> => test,
    BoostDoubleField: BoostFunctionScore<ST, ScoreField<ST, DoubleBitsDecoder>> => test,
    FunctionScoreFloatField: QueryFunctionScore<ST, ScoreField<ST, FloatBitsDecoder>> => test,
    BoostFloatField: BoostFunctionScore<ST, ScoreField<ST, FloatBitsDecoder>> => test,
    FunctionScoreLongField: QueryFunctionScore<ST, ScoreField<ST, LongToDoubleDecoder>> => test,
    BoostLongField: BoostFunctionScore<ST, ScoreField<ST, LongToDoubleDecoder>> => test,
    FunctionScoreCustomField: QueryFunctionScore<ST, ScoreField<ST, LongToDoubleFunction>> => test,
    BoostCustomField: BoostFunctionScore<ST, ScoreField<ST, LongToDoubleFunction>> => test,
    FunctionScoreTermFreq: QueryFunctionScore<ST, TermFreqDoubleValues<ST::Posting>> => test,
    BoostTermFreq: BoostFunctionScore<ST, TermFreqDoubleValues<ST::Posting>> => test,
    FunctionScoreFeature: QueryFunctionScore<ST, FeatureDoubleValues<ST::Posting>> => test,
    BoostFeature: BoostFunctionScore<ST, FeatureDoubleValues<ST::Posting>> => test,
    FunctionScoreConstant: QueryFunctionScore<ST, ConstantDoubleValues> => test,
    BoostConstant: BoostFunctionScore<ST, ConstantDoubleValues> => test,
    FunctionScoreScores: QueryFunctionScore<ST, ScoresDoubleValues> => test,
    BoostScores: BoostFunctionScore<ST, ScoresDoubleValues> => test,
    FunctionScoreWrapped: QueryFunctionScore<ST, WrappedDoubleValues<QueryFunctionValues<ST>>> => test,
    BoostWrapped: BoostFunctionScore<ST, WrappedDoubleValues<QueryFunctionValues<ST>>> => test,
    FunctionScoreQuery: QueryFunctionScore<ST, ScoreQuery<ST>> => test,
    BoostQuery: BoostFunctionScore<ST, ScoreQuery<ST>> => test,
    FunctionScoreTwoPhaseQuery: QueryFunctionScore<ST, ScoreTwoPhaseQuery<ST>> => test,
    BoostTwoPhaseQuery: BoostFunctionScore<ST, ScoreTwoPhaseQuery<ST>> => test,
    FunctionScoreEmpty: QueryFunctionScore<ST, EmptyDoubleValues> => test,
    BoostEmpty: BoostFunctionScore<ST, EmptyDoubleValues> => test,
    FunctionScoreQueryBoost: QueryFunctionScore<ST, QueryBoostValues<ScoreQuery<ST>>> => test,
    BoostQueryBoost: BoostFunctionScore<ST, QueryBoostValues<ScoreQuery<ST>>> => test,
    FunctionScoreTwoPhaseQueryBoost: QueryFunctionScore<ST, QueryBoostValues<ScoreTwoPhaseQuery<ST>>> => test,
    BoostTwoPhaseQueryBoost: BoostFunctionScore<ST, QueryBoostValues<ScoreTwoPhaseQuery<ST>>> => test,
    FunctionScoreEmptyQueryBoost: QueryFunctionScore<ST, QueryBoostValues<EmptyDoubleValues>> => test,
    BoostEmptyQueryBoost: BoostFunctionScore<ST, QueryBoostValues<EmptyDoubleValues>> => test,
    NestedBoost: BoostFunctionScore<ST, MultiplicativeBoostValues<Box<dyn DoubleValues>>> => test,

    LatLonBox: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<lat_lon_doc_values_box_query::LatLonDocValuesBoxTwoPhaseIterator<ST::SortedNumeric>>> => test,
    LatLonBoxTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<lat_lon_doc_values_box_query::LatLonDocValuesBoxTwoPhaseIterator<ST::SortedNumeric>>> => test,
    LatLonShape: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<lat_lon_doc_values_query::LatLonDocValuesTwoPhaseIterator<ST::SortedNumeric, LatLonGeometryType<LatLonGeometryEnumComponent2D>>>> => test,
    LatLonShapeDocValues: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<ShapeDocValuesTwoPhaseIterator<ST::Binary, LatLonShapeDocValuesQuery>>> => test,
    LatLonShapeTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<lat_lon_doc_values_query::LatLonDocValuesTwoPhaseIterator<ST::SortedNumeric, LatLonGeometryType<LatLonGeometryEnumComponent2D>>>> => test,
    LatLonShapeDocValuesTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<ShapeDocValuesTwoPhaseIterator<ST::Binary, LatLonShapeDocValuesQuery>>> => test,
    XYShape: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<xy_doc_values_point_in_geometry_query::XYDocValuesPointInGeometryTPI<ST::SortedNumeric, Arc<XYGeometryType<<XYGeometryEnum as Geometry>::Component2D>>>>> => test,
    XYShapeDocValues: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<ShapeDocValuesTwoPhaseIterator<ST::Binary, XYShapeDocValuesQuery>>> => test,
    XYShapeTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<xy_doc_values_point_in_geometry_query::XYDocValuesPointInGeometryTPI<ST::SortedNumeric, Arc<XYGeometryType<<XYGeometryEnum as Geometry>::Component2D>>>>> => test,
    XYShapeDocValuesTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<ShapeDocValuesTwoPhaseIterator<ST::Binary, XYShapeDocValuesQuery>>> => test,
    NumericRangeSingleton: ConstantScoreScorer<TpiState<NumericRangeSingleton<ST>>> => test,
    NumericRangeSingletonTop: ConstantScoreScorer<TopTpiState<NumericRangeSingleton<ST>>> => test,
    NumericRangeSingletonWithSkip: ConstantScoreScorer<TpiState<DocValuesRangeIterator<NumericRangeSingleton<ST>, ST::Skipper>>> => test,
    NumericRangeSingletonWithSkipTop: ConstantScoreScorer<TopTpiState<DocValuesRangeIterator<NumericRangeSingleton<ST>, ST::Skipper>>> => test,
    NumericRangeMulti: ConstantScoreScorer<TpiState<NumericRangeMulti<ST>>> => test,
    NumericRangeMultiTop: ConstantScoreScorer<TopTpiState<NumericRangeMulti<ST>>> => test,
    NumericRangeMultiWithSkip: ConstantScoreScorer<TpiState<DocValuesRangeIterator<NumericRangeMulti<ST>, ST::Skipper>>> => test,
    NumericRangeMultiWithSkipTop: ConstantScoreScorer<TopTpiState<DocValuesRangeIterator<NumericRangeMulti<ST>, ST::Skipper>>> => test,
    NumericSet: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<NumericSetTwoPhase<ST>>> => test,
    NumericSetTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<NumericSetTwoPhase<ST>>> => test,
    SortedRange: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<SortedRangeTwoPhase<ST>>> => test,
    SortedRangeTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<SortedRangeTwoPhase<ST>>> => test,
    SortedRangeWithSkip: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<DocValuesRangeIterator<SortedRangeTwoPhase<ST>, ST::Skipper>>> => test,
    SortedRangeWithSkipTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<DocValuesRangeIterator<SortedRangeTwoPhase<ST>, ST::Skipper>>> => test,
    SortedTerms: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<SortedTermSetTwoPhase<ST>>> => test,
    SortedTermsTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<SortedTermSetTwoPhase<ST>>> => test,
    SortedTermsWithSkip: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<DocValuesRangeIterator<SortedTermSetTwoPhase<ST>, ST::Skipper>>> => test,
    SortedTermsWithSkipTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<DocValuesRangeIterator<SortedTermSetTwoPhase<ST>, ST::Skipper>>> => test,
    DistanceFeature: lat_lon_point_distance_feature_query::DistanceScorer<ST::PointValues, DistanceValues<ST>>,
    VectorMatches: abstract_knn_vector_query::ScorerImpl,
    FilteredByteVectors: abstract_vector_similarity_query::FilteredVectorScorer<crate::core::search::byte_vector_similarity_query::ByteVectorSimilarityQuery, ST::ByteScorer>,
    FilteredFloatVectors: abstract_vector_similarity_query::FilteredVectorScorer<crate::core::search::float_vector_similarity_query::FloatVectorSimilarityQuery, ST::FloatScorer>,
    VectorScores: abstract_vector_similarity_query::ScorerImpl<abstract_vector_similarity_query::DocsIteratorImpl>,
    TermAutomaton: TermAutomatonScorer<ST::Posting, SimilaritySimScorer<ST::Similarity>, ST::Norm>,
    FeatureLinear: TermScorer<ImpactsTermState<ST::Impacts, LinearScorer>, ST::Norm> => test,
    FeatureLinearCompetitive: TermScorer<crate::core::search::impacts_disi::SourceImpactsDISI<ST::Impacts, LinearScorer>, ST::Norm> => test,
    FeatureLog: TermScorer<ImpactsTermState<ST::Impacts, LogScorer>, ST::Norm> => test,
    FeatureLogCompetitive: TermScorer<crate::core::search::impacts_disi::SourceImpactsDISI<ST::Impacts, LogScorer>, ST::Norm> => test,
    FeatureSaturation: TermScorer<ImpactsTermState<ST::Impacts, SaturationScorer>, ST::Norm> => test,
    FeatureSaturationCompetitive: TermScorer<crate::core::search::impacts_disi::SourceImpactsDISI<ST::Impacts, SaturationScorer>, ST::Norm> => test,
    FeatureSigmoid: TermScorer<ImpactsTermState<ST::Impacts, SigmoidScorer>, ST::Norm> => test,
    FeatureSigmoidCompetitive: TermScorer<crate::core::search::impacts_disi::SourceImpactsDISI<ST::Impacts, SigmoidScorer>, ST::Norm> => test,
    TermPostings: TermScorer<PostingsTermState<ST::Posting, Arc<TermQuerySimScorer<ST::Similarity>>>, ST::Norm>,
    TermImpacts: TermScorer<ImpactsTermState<ST::Impacts, Arc<TermQuerySimScorer<ST::Similarity>>>, ST::Norm>,
    TermCompetitive: TermScorer<crate::core::search::impacts_disi::SourceImpactsDISI<ST::Impacts, Arc<TermQuerySimScorer<ST::Similarity>>>, ST::Norm>,
    BuiltSet: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<OwnedDocIdSetBuilderIterator>> => test,
    BuiltSetTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopDisiState<OwnedDocIdSetBuilderIterator>> => test,
    BitSet: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<BitSetIterator<FixedBitSet>>> => test,
    BitSetTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopDisiState<BitSetIterator<FixedBitSet>>> => test,
    ConstantIterator: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<BuiltinQueryScorer<ST>>> => test,
    ConstantIteratorTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopDisiState<BuiltinQueryScorer<ST>>> => test,
    ConstantTwoPhase: ConstantScoreScorer<crate::core::search::constant_score_scorer::TpiState<BuiltinQueryScorer<ST>>> => test,
    ConstantTwoPhaseTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopTpiState<BuiltinQueryScorer<ST>>> => test,
    Conjunction: ConjunctionScorer<crate::core::search::conjunction_disi::ConjunctionDISI<crate::core::search::conjunction_disi::ScorerDisi<BuiltinQueryScorer<ST>>>>,
    BitSetConjunction: ConjunctionScorer<crate::core::search::conjunction_disi::BitSetConjunctionDISI<crate::core::search::conjunction_disi::ScorerDisi<BuiltinQueryScorer<ST>>>>,
    ConjunctionTwoPhase: ConjunctionScorer<TwoPhaseIteratorAsDocIdSetIterator<crate::core::search::conjunction_disi::ConjunctionTwoPhaseIterator<crate::core::search::conjunction_disi::ConjunctionDISI<crate::core::search::conjunction_disi::ScorerDisi<BuiltinQueryScorer<ST>>>>>>,
    BitSetConjunctionTwoPhase: ConjunctionScorer<TwoPhaseIteratorAsDocIdSetIterator<crate::core::search::conjunction_disi::ConjunctionTwoPhaseIterator<crate::core::search::conjunction_disi::BitSetConjunctionDISI<crate::core::search::conjunction_disi::ScorerDisi<BuiltinQueryScorer<ST>>>>>>,
    BlockMaxConjunction: BlockMaxConjunctionScorer<crate::core::search::block_max_conjunction_scorer::DocIdSetIteratorImpl<BuiltinQueryScorer<ST>>>,
    BlockMaxConjunctionTwoPhase: BlockMaxConjunctionScorer<TwoPhaseIteratorAsDocIdSetIterator<crate::core::search::block_max_conjunction_scorer::TwoPhaseIteratorImpl<BuiltinQueryScorer<ST>>>>,
    DisjunctionSum: DisjunctionScorer<DisjunctionDISIApproximation<BuiltinQueryScorer<ST>>, DisjunctionSumScorer>,
    DisjunctionSumTwoPhase: DisjunctionScorer<crate::core::search::two_phase_iterator::TwoPhaseIteratorAsDocIdSetIterator<crate::core::search::disjunction_scorer::TwoPhase<BuiltinQueryScorer<ST>>>, DisjunctionSumScorer>,
    DisjunctionMax: DisjunctionScorer<DisjunctionDISIApproximation<BuiltinQueryScorer<ST>>, DisjunctionMaxScorer>,
    DisjunctionMaxTwoPhase: DisjunctionScorer<crate::core::search::two_phase_iterator::TwoPhaseIteratorAsDocIdSetIterator<crate::core::search::disjunction_scorer::TwoPhase<BuiltinQueryScorer<ST>>>, DisjunctionMaxScorer>,
    WandTopScores: WANDScorer<BuiltinQueryScorer<ST>, true>,
    WandExhaustive: WANDScorer<BuiltinQueryScorer<ST>, false>,
    RequiredOptional: ReqOptSumScorer<crate::core::search::req_opt_sum_scorer::DocIdSetIteratorImpl<BuiltinQueryScorer<ST>, BuiltinQueryScorer<ST>>>,
    RequiredOptionalTwoPhase: ReqOptSumScorer<TwoPhaseIteratorAsDocIdSetIterator<crate::core::search::req_opt_sum_scorer::TwoPhaseIteratorImpl<BuiltinQueryScorer<ST>, BuiltinQueryScorer<ST>>>>,
    RequiredExcludedFirst: ReqExclScorer<crate::core::search::req_excl_scorer::TwoPhaseIteratorImpl1<BuiltinQueryScorer<ST>, BuiltinQueryScorer<ST>>>,
    RequiredExcludedLast: ReqExclScorer<crate::core::search::req_excl_scorer::TwoPhaseIteratorImpl2<BuiltinQueryScorer<ST>, BuiltinQueryScorer<ST>>>,
    Filter: FilterScorerImpl<BuiltinQueryScorer<ST>>,
  }
  inline_constant_score {
    MatchAll: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<AllDISI>>,
    MatchAllTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopDisiState<AllDISI>>,
    Empty: ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<EmptyDISI>>,
    EmptyTop: ConstantScoreScorer<crate::core::search::constant_score_scorer::TopDisiState<EmptyDISI>>,
  }
}
impl<ST: ScorerTypes> BuiltinQueryScorer<ST> {
  pub fn new<S: IntoQueryScorer<ST>>(scorer: S) -> Self {
    scorer.into_query_scorer()
  }

  // Keep the singleton or multi-valued iterator concrete, including inside the skipper.
  pub(crate) fn from_doc_values_range<T: TwoPhaseIterator>(
    score: f32,
    score_mode: ScoreMode,
    iterator: T,
    skipper: Option<ST::Skipper>,
    lower_value: i64,
    upper_value: i64,
  ) -> Self
  where
    ConstantScoreTwoPhaseScorer<T>: IntoQueryScorer<ST>,
    ConstantScoreTwoPhaseScorer<DocValuesRangeIterator<T, ST::Skipper>>: IntoQueryScorer<ST>,
  {
    if let Some(skipper) = skipper {
      let iterator =
        DocValuesRangeIterator::new(iterator, skipper, lower_value, upper_value, false);
      Self::new(ConstantScoreScorer::from_tpi(score, score_mode, iterator))
    } else {
      Self::new(ConstantScoreScorer::from_tpi(score, score_mode, iterator))
    }
  }
}

#[cfg(test)]
impl<ST: ScorerTypes> IntoQueryScorer<ST>
  for Box<dyn crate::test_framework::core::search::test_scorer::TestScorer>
{
  fn into_query_scorer(self) -> BuiltinQueryScorer<ST> {
    BuiltinQueryScorer {
      inner: Box::new(self),
    }
  }
}

impl<ST: ScorerTypes> IntoQueryScorer<ST> for BuiltinQueryScorer<ST> {
  fn into_query_scorer(self) -> BuiltinQueryScorer<ST> {
    self
  }
}

impl<ST: ScorerTypes, S: IntoQueryScorer<ST>> IntoQueryScorer<ST> for Box<S> {
  fn into_query_scorer(self) -> BuiltinQueryScorer<ST> {
    S::into_query_scorer_from_box(self)
  }
  fn into_query_scorer_from_box(self: Box<Self>) -> BuiltinQueryScorer<ST> {
    (*self).into_query_scorer()
  }
}

macro_rules! convert_scorer_enum {
  ($name:ident, $( $variant:ident: $ty:ident ),+) => {
    impl<ST: ScorerTypes, $( $ty: Scorer + IntoQueryScorer<ST> ),+> IntoQueryScorer<ST> for $name<$( $ty ),+> {
      fn into_query_scorer(self) -> BuiltinQueryScorer<ST> {
        match self { $( Self::$variant(scorer) => scorer.into_query_scorer(), )+ }
      }
    }
  };
}
convert_scorer_enum!(ScorerEnum2, A: S1, B: S2);
convert_scorer_enum!(ScorerEnum3, A: S1, B: S2, C: S3);
convert_scorer_enum!(ScorerEnum4, A: S1, B: S2, C: S3, D: S4);

impl<ST: ScorerTypes> DocIdSetIteratorExtensions for BuiltinQueryScorer<ST> {
  fn get_fixed_bit_set(&self) -> Option<&FixedBitSet> {
    self.inner.get_fixed_bit_set()
  }
  fn get_sparse_fixed_bit_set(
    &self,
  ) -> Option<&crate::core::util::sparse_fixed_bit_set::SparseFixedBitSet> {
    self.inner.get_sparse_fixed_bit_set()
  }
  fn get_doc_base_fixed_bit_set(&self) -> Option<(usize, &FixedBitSet)> {
    self.inner.get_doc_base_fixed_bit_set()
  }
}
impl<ST: ScorerTypes> BitSetIteratorAccess for BuiltinQueryScorer<ST> {
  fn is_bit_iter(&self) -> bool {
    self.inner.is_bit_iter()
  }
  fn get(&self, index: usize) -> Result<bool> {
    self.inner.get(index)
  }
  fn set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.inner.set_doc_id(doc)
  }
  fn bit_set_length(&self) -> Result<usize> {
    self.inner.bit_set_length()
  }
}
impl<ST: ScorerTypes> DocIdSetIterator for BuiltinQueryScorer<ST> {
  fn doc_id(&self) -> i32 {
    self.inner.doc_id()
  }
  #[inline(always)]
  fn next_doc(&mut self) -> Result<i32> {
    self.inner.next_doc_i64().map(|doc| doc as i32)
  }
  fn advance(&mut self, target: i32) -> Result<i32> {
    self.inner.advance_i64(target).map(|doc| doc as i32)
  }
  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.slow_advance(target)
  }
  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&self.inner)
  }
}
impl<ST: ScorerTypes> Scorable for BuiltinQueryScorer<ST> {
  type Child<'a>
    = QueryChildScorable<'a, ST>
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    self.inner.score()
  }
  fn smoothing_score(&mut self, doc: i32) -> Result<f32> {
    self.inner.smoothing_score(doc)
  }
  fn set_min_competitive_score(&mut self, min: f32) -> Result<()> {
    self.inner.set_min_competitive_score(min)
  }
  fn cost(&self) -> Result<i64> {
    self.inner.scorable_cost()
  }
  fn get_children(&mut self) -> Result<Vec<ChildScorable<Self::Child<'_>>>> {
    self.inner.get_children()
  }
  #[cfg(test)]
  fn as_any(&mut self) -> &mut dyn std::any::Any {
    self
  }
}
impl<ST: ScorerTypes> FixedScore for BuiltinQueryScorer<ST> {
  fn set_score(&mut self, score: f32) -> Result<()> {
    self.inner.set_score(score)
  }
}
impl<ST: ScorerTypes> ApproximationDISI for BuiltinQueryScorer<ST> {
  fn approx_doc_id(&self) -> i32 {
    self.inner.approximation_doc_id()
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    self.inner.approximation_next_doc()
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.approximation_advance(target)
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.approximation_slow_advance(target)
  }
  fn approx_cost(&self) -> Result<i64> {
    self.inner.approximation_cost()
  }
}
impl<ST: ScorerTypes> ApproximationBitSetAccess for BuiltinQueryScorer<ST> {
  fn approx_is_bit_iter(&self) -> bool {
    self.inner.approximation_is_bit_iter()
  }
  fn approx_get(&self, index: usize) -> Result<bool> {
    self.inner.approximation_get(index)
  }
  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.inner.approximation_set_doc_id(doc)
  }
  fn approx_bit_set_length(&self) -> Result<usize> {
    self.inner.approximation_bit_set_length()
  }
}

impl<ST: ScorerTypes> TwoPhaseIterator for BuiltinQueryScorer<ST> {
  fn matches(&mut self) -> Result<bool> {
    self.inner.matches()
  }
  fn match_cost(&self) -> f32 {
    self.inner.match_cost()
  }
}

impl<ST: ScorerTypes> Scorer for BuiltinQueryScorer<ST> {
  fn scoring_doc_id(&mut self) -> Result<i32> {
    self.inner.scoring_doc_id()
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    self.inner.has_two_phase_iterator()
  }
  fn advance_shallow(&mut self, target: i32) -> Result<i32> {
    self.inner.advance_shallow(target)
  }
  fn default_advance_shallow(&mut self, target: i32) -> Result<i32> {
    self.inner.default_advance_shallow(target)
  }
  fn get_max_score(&mut self, upto: i32) -> Result<f32> {
    self.inner.get_max_score(upto)
  }
  fn default_cost(&mut self) -> Result<i64> {
    self.inner.default_cost()
  }
  #[cfg(test)]
  fn kind(&self) -> crate::core::search::scorer::ScorerKind {
    self.inner.kind()
  }
}

pub type QueryScorer<
  LR,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> = BuiltinQueryScorer<LeafScorerTypes<LR, SIM>>;

#[cfg(test)]
impl<ST: ScorerTypes> BuiltinQueryScorer<ST> {
  pub(crate) fn for_test<S: Scorer + 'static>(scorer: S) -> Self {
    let scorer: Box<dyn crate::test_framework::core::search::test_scorer::TestScorer> =
      Box::new(scorer);
    scorer.into_query_scorer()
  }
}

/// Borrowed children of built-in scorers retain their original mutable owners.
pub enum QueryChildScorable<'a, ST: ScorerTypes> {
  Scorer(&'a mut BuiltinQueryScorer<ST>),
  Empty(crate::core::search::dummy::dummy_scorable::DummyScorable),
  #[cfg(test)]
  Fixture(Box<dyn crate::test_framework::core::search::test_scorer::TestScorable + 'a>),
}
impl<'a, ST: ScorerTypes> Scorable for QueryChildScorable<'a, ST> {
  type Child<'b>
    = QueryChildScorable<'b, ST>
  where
    Self: 'b;
  fn score(&mut self) -> Result<f32> {
    match self {
      Self::Scorer(s) => s.score(),
      Self::Empty(s) => s.score(),
      #[cfg(test)]
      Self::Fixture(s) => s.score(),
    }
  }
  fn smoothing_score(&mut self, doc: i32) -> Result<f32> {
    match self {
      Self::Scorer(s) => s.smoothing_score(doc),
      Self::Empty(s) => s.smoothing_score(doc),
      #[cfg(test)]
      Self::Fixture(s) => s.smoothing_score(doc),
    }
  }
  fn set_min_competitive_score(&mut self, score: f32) -> Result<()> {
    match self {
      Self::Scorer(s) => s.set_min_competitive_score(score),
      Self::Empty(s) => s.set_min_competitive_score(score),
      #[cfg(test)]
      Self::Fixture(s) => s.set_min_competitive_score(score),
    }
  }
  fn cost(&self) -> Result<i64> {
    match self {
      Self::Scorer(s) => Scorable::cost(s),
      Self::Empty(s) => Scorable::cost(s),
      #[cfg(test)]
      Self::Fixture(s) => Scorable::cost(s),
    }
  }
  fn get_children(&mut self) -> Result<Vec<ChildScorable<Self::Child<'_>>>> {
    match self {
      Self::Scorer(s) => s.get_children(),
      Self::Empty(_) => Ok(vec![]),
      #[cfg(test)]
      Self::Fixture(s) => Ok(ChildScorable::map_children(
        s.get_children()?,
        QueryChildScorable::Fixture,
      )),
    }
  }
  #[cfg(test)]
  fn as_any(&mut self) -> &mut dyn std::any::Any {
    match self {
      Self::Scorer(s) => s.as_any(),
      Self::Empty(s) => s.as_any(),
      Self::Fixture(s) => s.as_any(),
    }
  }
}
impl<ST: ScorerTypes> crate::core::search::scorable::FixedScore for QueryChildScorable<'_, ST> {
  fn set_score(&mut self, score: f32) -> Result<()> {
    match self {
      Self::Scorer(s) => s.set_score(score),
      Self::Empty(s) => s.set_score(score),
      #[cfg(test)]
      Self::Fixture(s) => s.set_score(score),
    }
  }
}
trait IntoQueryChild<'a, ST: ScorerTypes> {
  fn into_query_child(self) -> QueryChildScorable<'a, ST>;
}
impl<'a, ST: ScorerTypes> IntoQueryChild<'a, ST> for &'a mut BuiltinQueryScorer<ST> {
  fn into_query_child(self) -> QueryChildScorable<'a, ST> {
    QueryChildScorable::Scorer(self)
  }
}
impl<'a, ST: ScorerTypes> IntoQueryChild<'a, ST>
  for crate::core::search::dummy::dummy_scorable::DummyScorable
{
  fn into_query_child(self) -> QueryChildScorable<'a, ST> {
    QueryChildScorable::Empty(self)
  }
}
impl<'a, ST: ScorerTypes> IntoQueryChild<'a, ST> for QueryChildScorable<'a, ST> {
  fn into_query_child(self) -> QueryChildScorable<'a, ST> {
    self
  }
}
#[cfg(test)]
impl<'a, ST: ScorerTypes> IntoQueryChild<'a, ST>
  for Box<dyn crate::test_framework::core::search::test_scorer::TestScorable + 'a>
{
  fn into_query_child(self) -> QueryChildScorable<'a, ST> {
    QueryChildScorable::Fixture(self)
  }
}
macro_rules! either_child {
 ($name:ident { $( $v:ident:$t:ident ),+ }) => {
  impl<'a, ST: ScorerTypes, $( $t: IntoQueryChild<'a, ST> ),+> IntoQueryChild<'a, ST> for crate::core::search::scorable::$name<$( $t ),+> {
   fn into_query_child(self) -> QueryChildScorable<'a, ST> { match self { $( Self::$v(child) => child.into_query_child(), )+ } }
  }
 };
}
either_child!(ScorableEnum2 { A: A, B: B });
either_child!(ScorableEnum3 { A: A, B: B, C: C });
either_child!(ScorableEnum4 {
  A: A,
  B: B,
  C: C,
  D: D
});
