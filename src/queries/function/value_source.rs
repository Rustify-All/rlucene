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
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::double_values::DoubleValues;
use crate::core::search::double_values_source::{
  DoubleValuesSourceEnum, LongDoubleValuesSource, SortableLongDoubleValuesSource,
};
use crate::core::search::dummy::dummy_disi::DummyDISI;
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::explanation::Explanation;
use crate::core::search::field_comparator::{FieldComparator, FieldComparatorEnum};
use crate::core::search::field_comparator_source::{
  FieldComparatorSource, FieldComparatorSourceEnum,
};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_field_comparator::LeafFieldComparator;
use crate::core::search::pruning::Pruning;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort_field::{
  IndexSorterEnumSorter, MissingValueEnum, SortField, SortFieldType, SortFiledBase,
};
use crate::core::search::sort_field_enum::SortFieldEnum;
use crate::core::store::DataOutput;
use crate::core::util::core_helper::IdentityArc;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::{CoreHelper, ToInt};
use crate::impl_from_for_enum;
use crate::queries::function::function_values::{
  FunctionValues, FunctionValuesEnum, LeafFunctionValues,
};
use crate::queries::function::valuesource::byte_knn_vector_field_source::ByteKnnVectorFieldSource;
use crate::queries::function::valuesource::byte_vector_similarity_function::ByteVectorSimilarityFunction;
use crate::queries::function::valuesource::bytes_ref_field_source::BytesRefFieldSource;
use crate::queries::function::valuesource::const_knn_byte_vector_value_source::ConstKnnByteVectorValueSource;
use crate::queries::function::valuesource::const_knn_float_value_source::ConstKnnFloatValueSource;
use crate::queries::function::valuesource::const_value_source::ConstValueSource;
use crate::queries::function::valuesource::def_function::DefFunction;
use crate::queries::function::valuesource::div_float_function::DivFloatFunction;
use crate::queries::function::valuesource::doc_freq_value_source::DocFreqValueSource;
use crate::queries::function::valuesource::double_const_value_source::DoubleConstValueSource;
use crate::queries::function::valuesource::double_field_source::DoubleFieldSource;
use crate::queries::function::valuesource::enum_field_source::EnumFieldSource;
use crate::queries::function::valuesource::float_field_source::FloatFieldSource;
use crate::queries::function::valuesource::float_knn_vector_field_source::FloatKnnVectorFieldSource;
use crate::queries::function::valuesource::float_vector_similarity_function::FloatVectorSimilarityFunction;
use crate::queries::function::valuesource::idf_value_source::IDFValueSource;
use crate::queries::function::valuesource::if_function::IfFunction;
use crate::queries::function::valuesource::int_field_source::IntFieldSource;
use crate::queries::function::valuesource::join_doc_freq_value_source::JoinDocFreqValueSource;
use crate::queries::function::valuesource::linear_float_function::LinearFloatFunction;
use crate::queries::function::valuesource::literal_value_source::LiteralValueSource;
use crate::queries::function::valuesource::long_field_source::LongFieldSource;
use crate::queries::function::valuesource::max_doc_value_source::MaxDocValueSource;
use crate::queries::function::valuesource::max_float_function::MaxFloatFunction;
use crate::queries::function::valuesource::min_float_function::MinFloatFunction;
use crate::queries::function::valuesource::multi_valued_double_field_source::MultiValuedDoubleFieldSource;
use crate::queries::function::valuesource::multi_valued_float_field_source::MultiValuedFloatFieldSource;
use crate::queries::function::valuesource::multi_valued_int_field_source::MultiValuedIntFieldSource;
use crate::queries::function::valuesource::multi_valued_long_field_source::MultiValuedLongFieldSource;
use crate::queries::function::valuesource::norm_value_source::NormValueSource;
use crate::queries::function::valuesource::num_docs_value_source::NumDocsValueSource;
use crate::queries::function::valuesource::pow_float_function::PowFloatFunction;
use crate::queries::function::valuesource::product_float_function::ProductFloatFunction;
use crate::queries::function::valuesource::range_map_float_function::RangeMapFloatFunction;
use crate::queries::function::valuesource::reciprocal_float_function::ReciprocalFloatFunction;
use crate::queries::function::valuesource::scale_float_function::ScaleFloatFunction;
use crate::queries::function::valuesource::sum_float_function::SumFloatFunction;
use crate::queries::function::valuesource::sum_total_term_freq_value_source::SumTotalTermFreqValueSource;
use crate::queries::function::valuesource::term_freq_value_source::TermFreqValueSource;
use crate::queries::function::valuesource::tf_value_source::TFValueSource;
use crate::queries::function::valuesource::total_term_freq_value_source::TotalTermFreqValueSource;
use crate::queries::function::valuesource::vector_value_source::VectorValueSource;
#[cfg(test)]
use crate::test::queries::function::test_value_sources::ScoreValueSource;
use std::fmt::Display;
use std::hash::Hash;
use std::sync::Arc;

/// Instantiates [`FunctionValues`] for a particular reader.
/// Often used when creating a [`FunctionQuery`](super::function_query::FunctionQuery).
///
/// Each weight owns its source and borrows the searcher when opening a leaf.
pub trait ValueSource: Display + Eq + Hash {
  type Values<LR: LeafReader>: FunctionValues;

  /// Gets values for a leaf of this searcher. The searcher supplies the top-level
  /// context shared by all child sources. Consume values in nondecreasing
  /// document ID order. Call this method again to restart iteration.
  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>>;

  /// Describes the field for use in [`FunctionValues::explain`].
  /// [`Display`] should use the same description.
  fn description(&self) -> String;

  /// Prepares this weight's private copy of the source. Implementations should
  /// propagate the call to child sources so they can store information for
  /// later calls to [`Self::get_values`].
  /// Reader-dependent statistics belong to the weight and are excluded from query equality.
  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    Ok(())
  }

  /// Expose this ValueSource as a DoubleValuesSource.
  fn as_double_values_source(&self) -> WrappedDoubleValuesSource<Self>
  where
    Self: Clone,
  {
    WrappedDoubleValuesSource {
      inner: self.clone(),
    }
  }

  /// Gets a sort field populated using [`Self::get_values`].
  /// Set `reverse` to sort in descending order.
  ///
  /// This API is experimental and subject to change.
  fn get_sort_field(&self, reverse: bool) -> Result<ValueSourceSortField>
  where
    Self: Clone + Into<ValueSourceEnum>,
  {
    ValueSourceSortField::new(self.clone().into(), reverse)
  }
}

/// Value sources used by function queries. Resolve the concrete type once per leaf,
/// so that each scorer owns its native FunctionValues.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum ValueSourceEnum {
  #[cfg(test)]
  Score(ScoreValueSource),
  Const(ConstValueSource),
  SumFloat(SumFloatFunction),
  ProductFloat(ProductFloatFunction),
  MaxFloat(MaxFloatFunction),
  MinFloat(MinFloatFunction),
  DivFloat(DivFloatFunction),
  PowFloat(PowFloatFunction),
  LinearFloat(LinearFloatFunction),
  ReciprocalFloat(ReciprocalFloatFunction),
  ScaleFloat(ScaleFloatFunction),
  RangeMapFloat(RangeMapFloatFunction),
  If(IfFunction),
  Def(DefFunction),
  Vector(VectorValueSource),
  JoinDocFreq(JoinDocFreqValueSource),
  BytesRef(BytesRefFieldSource),
  Literal(LiteralValueSource),
  IDF(IDFValueSource),
  TermFreq(TermFreqValueSource),
  TF(TFValueSource),
  Norm(NormValueSource),
  ByteKnnVectorField(ByteKnnVectorFieldSource),
  FloatKnnVectorField(FloatKnnVectorFieldSource),
  ConstKnnByteVector(ConstKnnByteVectorValueSource),
  ConstKnnFloat(ConstKnnFloatValueSource),
  ByteVectorSimilarity(ByteVectorSimilarityFunction),
  FloatVectorSimilarity(FloatVectorSimilarityFunction),
  DocFreq(DocFreqValueSource),
  MaxDoc(MaxDocValueSource),
  NumDocs(NumDocsValueSource),
  TotalTermFreq(TotalTermFreqValueSource),
  SumTotalTermFreq(SumTotalTermFreqValueSource),
  DoubleConst(DoubleConstValueSource),
  EnumField(EnumFieldSource),
  Int(IntFieldSource),
  Float(FloatFieldSource),
  Double(DoubleFieldSource),
  Long(LongFieldSource),
  MultiValuedInt(MultiValuedIntFieldSource),
  MultiValuedFloat(MultiValuedFloatFieldSource),
  MultiValuedDouble(MultiValuedDoubleFieldSource),
  MultiValuedLong(MultiValuedLongFieldSource),
}

#[cfg(test)]
impl_from_for_enum!(ValueSourceEnum, ScoreValueSource => Score,);

impl_from_for_enum!(ValueSourceEnum,
  ConstValueSource => Const,
  SumFloatFunction => SumFloat,
  ProductFloatFunction => ProductFloat,
  MaxFloatFunction => MaxFloat,
  MinFloatFunction => MinFloat,
  DivFloatFunction => DivFloat,
  PowFloatFunction => PowFloat,
  LinearFloatFunction => LinearFloat,
  ReciprocalFloatFunction => ReciprocalFloat,
  ScaleFloatFunction => ScaleFloat,
  RangeMapFloatFunction => RangeMapFloat,
  IfFunction => If,
  DefFunction => Def,
  VectorValueSource => Vector,
  JoinDocFreqValueSource => JoinDocFreq,
  BytesRefFieldSource => BytesRef,
  LiteralValueSource => Literal,
  IDFValueSource => IDF,
  TermFreqValueSource => TermFreq,
  TFValueSource => TF,
  NormValueSource => Norm,
  ByteKnnVectorFieldSource => ByteKnnVectorField,
  FloatKnnVectorFieldSource => FloatKnnVectorField,
  ConstKnnByteVectorValueSource => ConstKnnByteVector,
  ConstKnnFloatValueSource => ConstKnnFloat,
  ByteVectorSimilarityFunction => ByteVectorSimilarity,
  FloatVectorSimilarityFunction => FloatVectorSimilarity,
  DocFreqValueSource => DocFreq,
  MaxDocValueSource => MaxDoc,
  NumDocsValueSource => NumDocs,
  TotalTermFreqValueSource => TotalTermFreq,
  SumTotalTermFreqValueSource => SumTotalTermFreq,
  DoubleConstValueSource => DoubleConst,
  EnumFieldSource => EnumField,
  IntFieldSource => Int,
  FloatFieldSource => Float,
  DoubleFieldSource => Double,
  LongFieldSource => Long,
  MultiValuedIntFieldSource => MultiValuedInt,
  MultiValuedFloatFieldSource => MultiValuedFloat,
  MultiValuedDoubleFieldSource => MultiValuedDouble,
  MultiValuedLongFieldSource => MultiValuedLong,
);

macro_rules! dispatch_value_source {
  // Test builds can reuse the same FunctionValuesEnum used for nested functions.
  (scorer, $source:expr, |$vs:ident| $body:expr) => {{
    #[cfg(test)]
    {
      let $vs = $source;
      $body
    }
    #[cfg(not(test))]
    {
      dispatch_value_source!($source, |$vs| $body)
    }
  }};
  ($source:expr, |$vs:ident| $body:expr) => {{
    use $crate::queries::function::value_source::ValueSourceEnum;
    match $source {
      #[cfg(test)]
      ValueSourceEnum::Score($vs) => $body,
      ValueSourceEnum::Const($vs) => $body,
      ValueSourceEnum::SumFloat($vs) => $body,
      ValueSourceEnum::ProductFloat($vs) => $body,
      ValueSourceEnum::MaxFloat($vs) => $body,
      ValueSourceEnum::MinFloat($vs) => $body,
      ValueSourceEnum::DivFloat($vs) => $body,
      ValueSourceEnum::PowFloat($vs) => $body,
      ValueSourceEnum::LinearFloat($vs) => $body,
      ValueSourceEnum::ReciprocalFloat($vs) => $body,
      ValueSourceEnum::ScaleFloat($vs) => $body,
      ValueSourceEnum::RangeMapFloat($vs) => $body,
      ValueSourceEnum::If($vs) => $body,
      ValueSourceEnum::Def($vs) => $body,
      ValueSourceEnum::Vector($vs) => $body,
      ValueSourceEnum::JoinDocFreq($vs) => $body,
      ValueSourceEnum::BytesRef($vs) => $body,
      ValueSourceEnum::Literal($vs) => $body,
      ValueSourceEnum::IDF($vs) => $body,
      ValueSourceEnum::TermFreq($vs) => $body,
      ValueSourceEnum::TF($vs) => $body,
      ValueSourceEnum::Norm($vs) => $body,
      ValueSourceEnum::ByteKnnVectorField($vs) => $body,
      ValueSourceEnum::FloatKnnVectorField($vs) => $body,
      ValueSourceEnum::ConstKnnByteVector($vs) => $body,
      ValueSourceEnum::ConstKnnFloat($vs) => $body,
      ValueSourceEnum::ByteVectorSimilarity($vs) => $body,
      ValueSourceEnum::FloatVectorSimilarity($vs) => $body,
      ValueSourceEnum::DocFreq($vs) => $body,
      ValueSourceEnum::MaxDoc($vs) => $body,
      ValueSourceEnum::NumDocs($vs) => $body,
      ValueSourceEnum::TotalTermFreq($vs) => $body,
      ValueSourceEnum::SumTotalTermFreq($vs) => $body,
      ValueSourceEnum::DoubleConst($vs) => $body,
      ValueSourceEnum::EnumField($vs) => $body,
      ValueSourceEnum::Int($vs) => $body,
      ValueSourceEnum::Float($vs) => $body,
      ValueSourceEnum::Double($vs) => $body,
      ValueSourceEnum::Long($vs) => $body,
      ValueSourceEnum::MultiValuedInt($vs) => $body,
      ValueSourceEnum::MultiValuedFloat($vs) => $body,
      ValueSourceEnum::MultiValuedDouble($vs) => $body,
      ValueSourceEnum::MultiValuedLong($vs) => $body,
    }
  }};
}
pub(crate) use dispatch_value_source;

impl ValueSource for ValueSourceEnum {
  type Values<LR: LeafReader> = LeafFunctionValues<LR>;

  // A compound function may own children of unrelated types and arbitrary depth.
  // Resolve the source once for each leaf. Top-level scorers keep concrete values.
  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    Ok(match self {
      #[cfg(test)]
      Self::Score(source) => FunctionValuesEnum::Score(source.get_values(searcher, context)?),
      Self::Const(source) => FunctionValuesEnum::Const(source.get_values(searcher, context)?),
      Self::SumFloat(source) => FunctionValuesEnum::SumFloat(source.get_values(searcher, context)?),
      Self::ProductFloat(source) => {
        FunctionValuesEnum::ProductFloat(source.get_values(searcher, context)?)
      },
      Self::MaxFloat(source) => FunctionValuesEnum::MaxFloat(source.get_values(searcher, context)?),
      Self::MinFloat(source) => FunctionValuesEnum::MinFloat(source.get_values(searcher, context)?),
      Self::DivFloat(source) => {
        FunctionValuesEnum::DivFloat(Box::new(source.get_values(searcher, context)?))
      },
      Self::PowFloat(source) => {
        FunctionValuesEnum::PowFloat(Box::new(source.get_values(searcher, context)?))
      },
      Self::LinearFloat(source) => {
        FunctionValuesEnum::LinearFloat(Box::new(source.get_values(searcher, context)?))
      },
      Self::ReciprocalFloat(source) => {
        FunctionValuesEnum::ReciprocalFloat(Box::new(source.get_values(searcher, context)?))
      },
      Self::ScaleFloat(source) => {
        FunctionValuesEnum::ScaleFloat(Box::new(source.get_values(searcher, context)?))
      },
      Self::RangeMapFloat(source) => {
        FunctionValuesEnum::RangeMapFloat(Box::new(source.get_values(searcher, context)?))
      },
      Self::If(source) => FunctionValuesEnum::If(Box::new(source.get_values(searcher, context)?)),
      Self::Def(source) => FunctionValuesEnum::Def(source.get_values(searcher, context)?),
      Self::Vector(source) => FunctionValuesEnum::Vector(source.get_values(searcher, context)?),
      Self::JoinDocFreq(source) => {
        FunctionValuesEnum::JoinDocFreq(Box::new(source.get_values(searcher, context)?))
      },
      Self::BytesRef(source) => {
        FunctionValuesEnum::BytesRef(Box::new(source.get_values(searcher, context)?))
      },
      Self::Literal(source) => FunctionValuesEnum::Literal(source.get_values(searcher, context)?),
      Self::IDF(source) => FunctionValuesEnum::IDF(Box::new(source.get_values(searcher, context)?)),
      Self::TermFreq(source) => {
        FunctionValuesEnum::TermFreq(Box::new(source.get_values(searcher, context)?))
      },
      Self::TF(source) => FunctionValuesEnum::TF(Box::new(source.get_values(searcher, context)?)),
      Self::Norm(source) => {
        FunctionValuesEnum::Norm(Box::new(source.get_values(searcher, context)?))
      },
      Self::ByteKnnVectorField(source) => {
        FunctionValuesEnum::ByteKnnVectorField(Box::new(source.get_values(searcher, context)?))
      },
      Self::FloatKnnVectorField(source) => {
        FunctionValuesEnum::FloatKnnVectorField(Box::new(source.get_values(searcher, context)?))
      },
      Self::ConstKnnByteVector(source) => {
        FunctionValuesEnum::ConstKnnByteVector(source.get_values(searcher, context)?)
      },
      Self::ConstKnnFloat(source) => {
        FunctionValuesEnum::ConstKnnFloat(source.get_values(searcher, context)?)
      },
      Self::ByteVectorSimilarity(source) => {
        FunctionValuesEnum::ByteVectorSimilarity(Box::new(source.get_values(searcher, context)?))
      },
      Self::FloatVectorSimilarity(source) => {
        FunctionValuesEnum::FloatVectorSimilarity(Box::new(source.get_values(searcher, context)?))
      },
      Self::DocFreq(source) => {
        FunctionValuesEnum::ConstInt(Box::new(source.get_values(searcher, context)?))
      },
      Self::MaxDoc(source) => {
        FunctionValuesEnum::ConstInt(Box::new(source.get_values(searcher, context)?))
      },
      Self::NumDocs(source) => {
        FunctionValuesEnum::ConstInt(Box::new(source.get_values(searcher, context)?))
      },
      Self::TotalTermFreq(source) => {
        FunctionValuesEnum::TotalTermFreq(source.get_values(searcher, context)?)
      },
      Self::SumTotalTermFreq(source) => {
        FunctionValuesEnum::TotalTermFreq(source.get_values(searcher, context)?)
      },
      Self::DoubleConst(source) => {
        FunctionValuesEnum::DoubleConst(source.get_values(searcher, context)?)
      },
      Self::EnumField(source) => {
        FunctionValuesEnum::EnumField(Box::new(source.get_values(searcher, context)?))
      },
      Self::Int(source) => FunctionValuesEnum::Int(Box::new(source.get_values(searcher, context)?)),
      Self::Float(source) => {
        FunctionValuesEnum::Float(Box::new(source.get_values(searcher, context)?))
      },
      Self::Double(source) => {
        FunctionValuesEnum::Double(Box::new(source.get_values(searcher, context)?))
      },
      Self::Long(source) => {
        FunctionValuesEnum::Long(Box::new(source.get_values(searcher, context)?))
      },
      Self::MultiValuedInt(source) => {
        FunctionValuesEnum::MultiValuedInt(Box::new(source.get_values(searcher, context)?))
      },
      Self::MultiValuedFloat(source) => {
        FunctionValuesEnum::MultiValuedFloat(Box::new(source.get_values(searcher, context)?))
      },
      Self::MultiValuedDouble(source) => {
        FunctionValuesEnum::MultiValuedDouble(Box::new(source.get_values(searcher, context)?))
      },
      Self::MultiValuedLong(source) => {
        FunctionValuesEnum::MultiValuedLong(Box::new(source.get_values(searcher, context)?))
      },
    })
  }

  fn description(&self) -> String {
    dispatch_value_source!(self, |source| source.description())
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    dispatch_value_source!(self, |source| source.create_weight(searcher))
  }
}

impl ValueSourceEnum {
  /// Preserve the native sort fields of single-valued and multi-valued field sources.
  pub fn get_sort_field(&self, reverse: bool) -> Result<SortFieldEnum> {
    dispatch_value_source!(self, |source| source
      .get_sort_field(reverse)
      .map(Into::into))
  }
}

impl Display for ValueSourceEnum {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    dispatch_value_source!(self, |vs| Display::fmt(vs, f))
  }
}

// Borrow the scorer only for the current evaluation, keeping the cached
// score on the leaf across calls.
struct ScorableView<'a, 's> {
  scores: Option<&'s mut dyn DoubleValues>,
  doc_id: i32,
  cached_score: &'a mut (i32, f32),
}

impl FixedScore for ScorableView<'_, '_> {}

impl Scorable for ScorableView<'_, '_> {
  type Child<'a>
    = DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    // Ensure we calculate the score at most once per document.
    let (scores_doc_id, score) = self.cached_score;
    if *scores_doc_id != self.doc_id {
      *scores_doc_id = self.doc_id;
      *score = if let Some(scores) = self.scores.as_mut()
        && scores.advance_exact(self.doc_id)?
      {
        scores.double_value(None)? as f32
      } else {
        0.0
      };
    }
    Ok(*score)
  }
}

/// The rewritten source borrows the searcher when opening a leaf.
/// The query never retains a reference to the searcher.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct WrappedDoubleValuesSource<S = ValueSourceEnum> {
  pub(crate) inner: S,
}

impl<S: ValueSource> WrappedDoubleValuesSource<S> {
  pub fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<WrappedDoubleValues<S::Values<IRCLeafReader<IRC>>>> {
    let fv = self.inner.get_values(searcher, ctx)?;
    Ok(WrappedDoubleValues {
      fv,
      doc_id: -1,
      cached_score: (-1, 0.0),
    })
  }

  pub fn needs_scores(&self) -> bool {
    true // The wrapped value source may depend on the score.
  }

  pub fn explain<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc_id: i32,
    searcher: &IndexSearcher<IRC, SIM>,
    score_explanation: Explanation,
  ) -> Result<Explanation> {
    let score = score_explanation
      .get_value()
      .to_f32()
      .ok_or_else(|| LuceneError::illegal_state("Expected a numeric score"))?;
    let mut scorer = ScorableView {
      scores: None,
      doc_id,
      cached_score: &mut (doc_id, score),
    };
    let mut fv = self.inner.get_values(searcher, ctx)?;
    fv.set_scorer(&mut scorer)?;
    fv.explain(doc_id)
  }

  pub fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self>
  where
    S: Clone,
  {
    Ok(self.clone())
  }
}

impl<S: Into<ValueSourceEnum>> WrappedDoubleValuesSource<S> {
  pub fn get_sort_field(&self, reverse: bool) -> Result<SortFieldEnum>
  where
    S: Clone,
  {
    DoubleValuesSourceEnum::from(self.clone()).get_sort_field(reverse)
  }

  /// Exposes the wrapped value source as a `LongValuesSource` by converting
  /// the double values produced by this adapter.
  pub fn to_long_values_source(self) -> LongDoubleValuesSource<DoubleValuesSourceEnum> {
    DoubleValuesSourceEnum::from(self).to_long_values_source()
  }

  pub fn to_sortable_long_double_values_source(
    self,
  ) -> SortableLongDoubleValuesSource<DoubleValuesSourceEnum> {
    DoubleValuesSourceEnum::from(self).to_sortable_long_double_values_source()
  }
}

pub struct WrappedDoubleValues<V> {
  fv: V,
  doc_id: i32,
  cached_score: (i32, f32),
}

impl<V: FunctionValues> DoubleValues for WrappedDoubleValues<V> {
  fn double_value(&mut self, scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    self.fv.set_scorer(&mut ScorableView {
      scores,
      doc_id: self.doc_id,
      cached_score: &mut self.cached_score,
    })?;
    self.fv.double_val(self.doc_id)
  }

  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    self.doc_id = doc;
    // ValueSource returns values even when exists() is false, usually a default.
    // Always return true to preserve this behavior with the iterator.
    Ok(true)
  }
}

impl<IRC: IndexReaderContext, S> SegmentCacheable<IRC> for WrappedDoubleValuesSource<S> {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}

impl<S: Display> Display for WrappedDoubleValuesSource<S> {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    Display::fmt(&self.inner, f)
  }
}

//
// Sorting by function
//

/// Rewrites a function sort against the searcher before creating comparators.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ValueSourceSortField {
  pub(crate) base: SortField,
  source: Arc<ValueSourceEnum>,
}

impl ValueSourceSortField {
  fn new(source: ValueSourceEnum, reverse: bool) -> Result<Self> {
    let base = SortField::with_reverse(
      Some(source.description()),
      SortFieldType::Rewritable,
      reverse,
    )?;
    Ok(Self {
      base,
      source: Arc::new(source),
    })
  }
}

impl SortFiledBase for ValueSourceSortField {
  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<SortFieldEnum>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let mut source = self.source.as_ref().clone();
    source.create_weight(searcher)?;
    let comparator = ValueSourceComparatorSource {
      source: Arc::new(source),
    };
    let field = SortField::with_comparator_reverse(
      self.base.get_field(),
      Some(FieldComparatorSourceEnum::ValueSource(IdentityArc::new(
        Arc::new(comparator),
      ))),
      self.base.get_reverse(),
    )?;
    Ok(Some(field.into()))
  }

  fn set_missing_value<T: Into<MissingValueEnum>>(&mut self, value: T) -> Result<()> {
    self.base.set_missing_value(value)
  }

  fn needs_scores(&self) -> bool {
    self.base.needs_scores()
  }

  type IndexSort = IndexSorterEnumSorter;

  fn get_index_sorter(&self) -> Result<Option<Self::IndexSort>> {
    self.base.get_index_sorter()
  }

  fn serialize<DO: DataOutput>(&self, out: &mut DO) -> Result<()> {
    self.base.serialize(out)
  }

  type FieldComparator = FieldComparatorEnum;

  fn get_comparator(&self, num_hits: usize, pruning: Pruning) -> Result<FieldComparatorEnum> {
    self.base.get_comparator(num_hits, pruning)
  }
}

impl Display for ValueSourceSortField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    Display::fmt(&self.base, f)
  }
}

#[derive(Clone)]
pub struct ValueSourceComparatorSource {
  source: Arc<ValueSourceEnum>,
}

impl FieldComparatorSource for ValueSourceComparatorSource {
  type Comparator = ValueSourceComparator;

  fn new_comparator(
    &self,
    _field_name: &str,
    num_hits: usize,
    _pruning: Pruning,
    _reversed: bool,
  ) -> Result<ValueSourceComparator> {
    Ok(ValueSourceComparator::new(
      Arc::clone(&self.source),
      num_hits,
    ))
  }
}

impl Display for ValueSourceComparatorSource {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    Display::fmt(&self.source, f)
  }
}

/// Compares sort slots using the `f64` values from a source's [`FunctionValues`].
/// This comparator reads the function directly, avoiding a field cache lookup.
pub struct ValueSourceComparator {
  values: Vec<f64>,
  bottom: f64,
  source: Arc<ValueSourceEnum>,
  top_value: f64,
}

impl ValueSourceComparator {
  fn new(source: Arc<ValueSourceEnum>, num_hits: usize) -> Self {
    Self {
      values: vec![0.0; num_hits],
      bottom: 0.0,
      source,
      top_value: 0.0,
    }
  }

  pub(crate) fn do_set_next_reader<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    context: &LeafReaderContext<IRC::LeafReader>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<ValueSourceLeafComparator<LeafFunctionValues<IRC::LeafReader>>> {
    let doc_vals = self.source.get_values(searcher, context)?;
    Ok(ValueSourceLeafComparator { doc_vals })
  }
}

impl FieldComparator for ValueSourceComparator {
  type V = f64;
  type LeafFieldComparator<LR: LeafReader> = ValueSourceLeafComparator<LeafFunctionValues<LR>>;

  fn get_leaf_comparator<LR: LeafReader>(
    &mut self,
    _context: &LeafReaderContext<LR>,
  ) -> Result<Self::LeafFieldComparator<LR>> {
    Err(LuceneError::illegal_state(
      "ValueSource requires the searcher to open leaf values",
    ))
  }

  fn compare(&self, slot1: usize, slot2: usize) -> i32 {
    CoreHelper::compare_f64(self.values[slot1], self.values[slot2]).to_int()
  }

  fn set_top_value(&mut self, value: f64) -> Result<()> {
    self.top_value = value;
    Ok(())
  }

  fn value(&self, slot: usize) -> Option<f64> {
    Some(self.values[slot])
  }

  fn compare_values(&self, first: Option<&f64>, second: Option<&f64>) -> Result<i32> {
    Ok(match (first, second) {
      (None, None) => 0,
      (None, Some(_)) => -1,
      (Some(_), None) => 1,
      (Some(first), Some(second)) => CoreHelper::compare_f64(*first, *second).to_int(),
    })
  }
}

// The type of the function values depends on the leaf reader, while the
// sort slots span all leaves.
pub struct ValueSourceLeafComparator<V> {
  doc_vals: V,
}

impl<V: FunctionValues> LeafFieldComparator for ValueSourceLeafComparator<V> {
  type FieldComparator = ValueSourceComparator;

  fn compare_bottom<S: Scorable + ?Sized>(
    &mut self,
    doc: i32,
    _scorer: &mut S,
    comparator: &mut ValueSourceComparator,
  ) -> Result<i32> {
    Ok(CoreHelper::compare_f64(comparator.bottom, self.doc_vals.double_val(doc)?).to_int())
  }

  fn copy<S: Scorable + ?Sized>(
    &mut self,
    slot: usize,
    doc: i32,
    _scorer: &mut S,
    comparator: &mut ValueSourceComparator,
  ) -> Result<()> {
    comparator.values[slot] = self.doc_vals.double_val(doc)?;
    Ok(())
  }

  fn set_bottom(&mut self, slot: usize, comparator: &mut ValueSourceComparator) -> Result<()> {
    comparator.bottom = comparator.values[slot];
    Ok(())
  }

  fn compare_top<S: Scorable + ?Sized>(
    &mut self,
    doc: i32,
    _scorer: &mut S,
    comparator: &mut ValueSourceComparator,
  ) -> Result<i32> {
    let doc_value = self.doc_vals.double_val(doc)?;
    Ok(CoreHelper::compare_f64(comparator.top_value, doc_value).to_int())
  }

  fn set_scorer<S: Scorable + ?Sized>(
    &mut self,
    _scorer: &mut S,
    _comparator: &mut ValueSourceComparator,
  ) -> Result<()> {
    Ok(())
  }

  type DocIdSetIteratorRef<'a>
    = DummyDISI
  where
    Self: 'a;
}
