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
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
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
use std::fmt::Display;
use std::hash::Hash;

/// Instantiates [`FunctionValues`] for a particular reader.
/// Often used when creating a `FunctionQuery`.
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

  /// Prepare this weight's private copy of the source and its children.
  /// Reader-dependent statistics belong to the weight and are excluded from query equality.
  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    Ok(())
  }
}

/// Value sources used by function queries. Resolve the concrete type once per leaf,
/// so that each scorer owns its native FunctionValues.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum ValueSourceEnum {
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

impl Display for ValueSourceEnum {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    dispatch_value_source!(self, |vs| Display::fmt(vs, f))
  }
}
