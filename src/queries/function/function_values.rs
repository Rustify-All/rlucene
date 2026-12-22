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
use crate::core::index::binary_doc_values::BinaryDocValues;
use crate::core::index::byte_vector_values::ByteVectorValue;
use crate::core::index::byte_vector_values::ByteVectorValues;
use crate::core::index::bytes_ref_builder::BytesRefBuilder;
use crate::core::index::doc_values::{
  Binary, EmptyBinary, EmptyNumeric, EmptySorted, Numeric, Sorted, SortedNumeric,
};
use crate::core::index::dummy::dummy_byte_vector_values::DummyByteVectorValues;
use crate::core::index::dummy::dummy_float_vector_values::DummyFloatVectorValues;
use crate::core::index::float_vector_values::FloatVectorValue;
use crate::core::index::float_vector_values::FloatVectorValues;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::terms::{EmptyTerms, Terms};
use crate::core::search::explanation::Explanation;
use crate::core::search::scorable::Scorable;
use crate::core::search::scorer::Scorer;
use crate::core::search::sorted_numeric_selector::{
  FilterNumericDocValuesImpl1, FilterNumericDocValuesImpl2, SelectedNumericDocValues,
};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::mutable::mutable_value::{MutableValue, MutableValueEnum, ValueObject};
use crate::core::util::mutable::mutable_value_double::MutableValueDouble;
use crate::core::util::mutable::mutable_value_float::MutableValueFloat;
use crate::core::util::mutable::mutable_value_int::MutableValueInt;
use crate::core::util::mutable::mutable_value_long::MutableValueLong;
use crate::core::util::mutable::mutable_value_str::MutableValueStr;
use crate::queries::function::value_source_scorer::{ValueSourceMatcher, ValueSourceScorer};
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
#[cfg(test)]
use crate::test::queries::function::test_value_sources::ScoreValues;

/// Represents field values as different types. Normally created by a
/// [`ValueSource`](super::value_source::ValueSource) for a particular field and reader.
// FunctionValues is separate from ValueSource so that query evaluation can
// create an object without the query itself retaining a reference to it.
// - Queries must be thread-safe.
// - Queries often serve as cache keys and should not retain large objects.
pub trait FunctionValues {
  /// Native representation returned by [`Self::object_val`].
  type Object;
  type RangeScorer: Scorer;

  /// Borrow the scorer from the ValueSource context for the current document.
  /// Values that don't use the score must leave it unevaluated.
  fn set_scorer<S: Scorable + ?Sized>(&mut self, _scorer: &mut S) -> Result<()>
  where
    Self: Sized,
  {
    Ok(())
  }

  fn byte_val(&mut self, _doc: i32) -> Result<i8> {
    Err(LuceneError::unsupported_operation("byteVal"))
  }

  fn short_val(&mut self, _doc: i32) -> Result<i16> {
    Err(LuceneError::unsupported_operation("shortVal"))
  }

  fn float_val(&mut self, _doc: i32) -> Result<f32> {
    Err(LuceneError::unsupported_operation("floatVal"))
  }

  /// Min and max check existence before reading a value. An enum can perform
  /// both operations in one dispatch.
  fn float_val_if_exists(&mut self, doc: i32) -> Result<Option<f32>> {
    if self.exists(doc)? {
      Ok(Some(self.float_val(doc)?))
    } else {
      Ok(None)
    }
  }

  fn int_val(&mut self, _doc: i32) -> Result<i32> {
    Err(LuceneError::unsupported_operation("intVal"))
  }

  fn long_val(&mut self, _doc: i32) -> Result<i64> {
    Err(LuceneError::unsupported_operation("longVal"))
  }

  fn double_val(&mut self, _doc: i32) -> Result<f64> {
    Err(LuceneError::unsupported_operation("doubleVal"))
  }

  // TODO: Should we add a term_val that returns a BytesRef?
  fn str_val(&mut self, _doc: i32) -> Result<Option<String>> {
    Err(LuceneError::unsupported_operation("strVal"))
  }

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    Ok(self.int_val(doc)? != 0)
  }

  fn float_vector_val(&mut self, _doc: i32) -> Result<Option<FloatVectorValue<'_>>> {
    Err(LuceneError::unsupported_operation("floatVectorVal"))
  }

  fn byte_vector_val(&mut self, _doc: i32) -> Result<Option<ByteVectorValue<'_>>> {
    Err(LuceneError::unsupported_operation("byteVectorVal"))
  }

  /// Copies the bytes of [`Self::str_val`] into `target`. If the string is
  /// missing, clears `target` and returns `false`.
  ///
  /// TODO: Should this return the raw indexed bytes?
  fn bytes_val(&mut self, doc: i32, target: &mut BytesRefBuilder<Vec<u8>>) -> Result<bool> {
    let Some(s) = self.str_val(doc)? else {
      target.clear();
      return Ok(false);
    };
    target.copy_chars_from_string(&s)?;
    Ok(true)
  }

  /// Returns the native representation of this document's value.
  // Most FunctionValues represent functions, so Java defaults to returning
  // floatVal(doc) as a Float. Rust implementations supply the concrete object type.
  fn object_val(&mut self, doc: i32) -> Result<Option<Self::Object>>;

  /// Returns true if there is a value for this document.
  fn exists(&mut self, _doc: i32) -> Result<bool> {
    Ok(true)
  }

  /// Returns the sort ordinal for document `doc`.
  ///
  /// TODO: Could we use [`Self::int_val`] for this?
  fn ord_val(&mut self, _doc: i32) -> Result<i32> {
    Err(LuceneError::unsupported_operation("ordVal"))
  }

  /// Returns the number of unique sort ordinals in this instance.
  fn num_ord(&self) -> Result<i32> {
    Err(LuceneError::unsupported_operation("numOrd"))
  }

  /// Estimates the cost of retrieving a document's value.
  /// [`TwoPhaseIterator::match_cost`](crate::core::search::two_phase_iterator::TwoPhaseIterator::match_cost)
  /// can use this estimate when computing the cost of a match.
  ///
  /// The estimate counts simple operations such as addition, multiplication,
  /// comparing two numbers and indexing an array. It must be positive.
  fn cost(&self) -> f32 {
    100.0
  }

  fn to_string(&mut self, doc: i32) -> Result<String>;

  /// Returns a [`ValueFiller`]. The default implementation writes the result of
  /// [`Self::float_val`] into a reusable [`MutableValueFloat`] without calling
  /// [`Self::exists`].
  ///
  /// @lucene.experimental
  fn get_value_filler(&mut self) -> impl ValueFiller
  where
    Self: Sized,
  {
    FloatValueFiller {
      values: self,
      mval: MutableValueFloat::default(),
    }
  }

  // These overloads apply only to functions that can work with multiple
  // values from the same document.
  fn byte_val_into(&mut self, _doc: i32, _vals: &mut [i8]) -> Result<()> {
    Err(LuceneError::unsupported_operation("byteVal"))
  }

  fn short_val_into(&mut self, _doc: i32, _vals: &mut [i16]) -> Result<()> {
    Err(LuceneError::unsupported_operation("shortVal"))
  }

  fn float_val_into(&mut self, _doc: i32, _vals: &mut [f32]) -> Result<()> {
    Err(LuceneError::unsupported_operation("floatVal"))
  }

  fn int_val_into(&mut self, _doc: i32, _vals: &mut [i32]) -> Result<()> {
    Err(LuceneError::unsupported_operation("intVal"))
  }

  fn long_val_into(&mut self, _doc: i32, _vals: &mut [i64]) -> Result<()> {
    Err(LuceneError::unsupported_operation("longVal"))
  }

  fn double_val_into(&mut self, _doc: i32, _vals: &mut [f64]) -> Result<()> {
    Err(LuceneError::unsupported_operation("doubleVal"))
  }

  // TODO: Should we add a term_val that fills an array of BytesRef?
  fn str_val_into(&mut self, _doc: i32, _vals: &mut [Option<String>]) -> Result<()> {
    Err(LuceneError::unsupported_operation("strVal"))
  }

  fn explain(&mut self, doc: i32) -> Result<Explanation> {
    Ok(Explanation::match_no_details(
      self.float_val(doc)?,
      self.to_string(doc)?,
    ))
  }

  /// Returns a [`ValueSourceScorer`] that matches all documents and scores each
  /// document with the result of [`Self::float_val`].
  fn get_scorer<LR: LeafReader>(
    self,
    reader_context: &LeafReaderContext<LR>,
  ) -> Result<ValueSourceScorer<Self, impl FnMut(&mut Self, i32) -> Result<bool>>>
  where
    Self: Sized,
  {
    ValueSourceScorer::new(reader_context, self, |_: &mut Self, _| Ok(true), Some(0.0))
  }

  /// Returns a [`ValueSourceScorer`] that matches documents with values in the
  /// specified range and scores each match with the result of [`Self::float_val`].
  // A RangeValueSource cannot easily wrap another ValueSource because range
  // matching depends on the field type. Setup also involves parsing and
  // normalizing parameters and, for a StringIndex, performing a binary search.
  // Lucene TODO: Change "reader" to LeafReaderContext.
  fn get_range_scorer<LR: LeafReader>(
    self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self::RangeScorer>
  where
    Self: Sized;
}

/// Values for the arguments of a compound function, in source order.
/// Field iterators and fixed-arity functions are boxed. Multi-argument functions own a Vec.
pub enum FunctionValuesEnum<
  N,
  M,
  B = EmptyBinary,
  S = EmptySorted,
  T: Terms = EmptyTerms,
  Norm = EmptyNumeric,
  BV: ByteVectorValues = DummyByteVectorValues,
  FV: FloatVectorValues = DummyFloatVectorValues,
> {
  #[cfg(test)]
  Score(ScoreValues),
  Const(ConstValues),
  SumFloat(MultiFloatValues<SumFloatFunction, Self>),
  ProductFloat(MultiFloatValues<ProductFloatFunction, Self>),
  MaxFloat(MultiFloatValues<MaxFloatFunction, Self>),
  MinFloat(MultiFloatValues<MinFloatFunction, Self>),
  DivFloat(Box<DualFloatValues<DivFloatFunction, Self>>),
  PowFloat(Box<DualFloatValues<PowFloatFunction, Self>>),
  LinearFloat(Box<LinearFloatValues<Self>>),
  ReciprocalFloat(Box<ReciprocalFloatValues<Self>>),
  ScaleFloat(Box<ScaleFloatValues<Self>>),
  RangeMapFloat(Box<RangeMapFloatValues<Self>>),
  If(Box<IfValues<Self>>),
  Def(DefValues<Self>),
  Vector(VectorValues<Self>),
  JoinDocFreq(Box<JoinDocFreqValues<S, T>>),
  BytesRef(Box<BytesRefFieldValues<B, S>>),
  Literal(LiteralValues),
  TermFreq(Box<TermFreqValues<T>>),
  TF(Box<TFValues<T>>),
  Norm(Box<NormValues<Norm>>),
  ByteKnnVectorField(Box<VectorFieldFunction<ByteKnnVectorFieldSource, BV>>),
  FloatKnnVectorField(Box<VectorFieldFunction<FloatKnnVectorFieldSource, FV>>),
  ConstKnnByteVector(ConstKnnByteVectorValueSource),
  ConstKnnFloat(ConstKnnFloatValueSource),
  ByteVectorSimilarity(Box<VectorSimilarityValues<ByteVectorSimilarityFunction, Self>>),
  FloatVectorSimilarity(Box<VectorSimilarityValues<FloatVectorSimilarityFunction, Self>>),
  ConstInt(Box<ConstIntDocValues>),
  IDF(Box<ConstDoubleDocValues>),
  TotalTermFreq(TotalTermFreqValues),
  DoubleConst(DoubleConstValues),
  EnumField(Box<EnumFieldValues<N>>),
  Int(Box<IntFieldValues<IntFieldSource, N>>),
  Float(Box<FloatFieldValues<FloatFieldSource, N>>),
  Double(Box<DoubleFieldValues<DoubleFieldSource, N>>),
  Long(Box<LongFieldValues<LongFieldSource, N>>),
  MultiValuedInt(Box<IntFieldValues<MultiValuedIntFieldSource, M>>),
  MultiValuedFloat(
    Box<FloatFieldValues<MultiValuedFloatFieldSource, FilterNumericDocValuesImpl1<M>>>,
  ),
  MultiValuedDouble(
    Box<DoubleFieldValues<MultiValuedDoubleFieldSource, FilterNumericDocValuesImpl2<M>>>,
  ),
  MultiValuedLong(Box<LongFieldValues<MultiValuedLongFieldSource, M>>),
}

pub type LeafFunctionValues<LR> = FunctionValuesEnum<
  Numeric<LR>,
  SelectedNumericDocValues<SortedNumeric<LR>>,
  Binary<LR>,
  Sorted<LR>,
  <LR as LeafReader>::Terms,
  <LR as LeafReader>::NormNumericDocValues,
  <LR as LeafReader>::ByteVectorValues,
  <LR as LeafReader>::FloatVectorValues,
>;

/// Select the concrete function values once, before visiting documents.
///
/// Pass owned values to build a range scorer, or borrow them mutably to get a
/// value filler. Keep the loop in the body so the scorer or filler retains
/// its concrete type. The body must return the same type for every variant.
///
/// ```ignore
/// dispatch_function_values!(&mut values, |v| {
///   let mut filler = v.get_value_filler();
///   for doc in docs {
///     filler.fill_value(doc)?;
///     collect(filler.get_value())?;
///   }
/// });
/// ```
#[macro_export]
macro_rules! dispatch_function_values {
  ($(@fixture $fixture:ident,)? $values:expr, $method:ident($($arg:expr),*)) => {
    $crate::dispatch_function_values!($(@fixture $fixture,)? $values, |v| v.$method($($arg),*))
  };
  ($(@fixture $fixture:ident,)? $values:expr, |$v:ident| $body:expr) => {
    $crate::dispatch_function_values!($(@fixture $fixture,)? @typed $values, |$v| {
      Float => $body, Double => $body, Int => $body, Long => $body,
      ValueObject => $body, BytesRef => $body, Literal => $body,
    })
  };
  ($(@fixture $fixture:ident,)? @typed $values:expr, |$v:ident| {
    Float => $float:expr, Double => $double:expr, Int => $int:expr, Long => $long:expr,
    ValueObject => $object:expr, BytesRef => $bytes:expr, Literal => $literal:expr,
  }) => {{
    use $crate::queries::function::function_values::FunctionValuesEnum;
    match $values {
      $(FunctionValuesEnum::$fixture($v) => $float,)?
      FunctionValuesEnum::Const($v) => $float,
      FunctionValuesEnum::SumFloat($v) => $float,
      FunctionValuesEnum::ProductFloat($v) => $float,
      FunctionValuesEnum::MaxFloat($v) => $float,
      FunctionValuesEnum::MinFloat($v) => $float,
      FunctionValuesEnum::DivFloat($v) => $float,
      FunctionValuesEnum::PowFloat($v) => $float,
      FunctionValuesEnum::LinearFloat($v) => $float,
      FunctionValuesEnum::ReciprocalFloat($v) => $float,
      FunctionValuesEnum::ScaleFloat($v) => $float,
      FunctionValuesEnum::RangeMapFloat($v) => $float,
      FunctionValuesEnum::If($v) => $object,
      FunctionValuesEnum::Def($v) => $object,
      FunctionValuesEnum::Vector($v) => $float,
      FunctionValuesEnum::JoinDocFreq($v) => $int,
      FunctionValuesEnum::BytesRef($v) => $bytes,
      FunctionValuesEnum::Literal($v) => $literal,
      FunctionValuesEnum::TermFreq($v) => $int,
      FunctionValuesEnum::TF($v) => $float,
      FunctionValuesEnum::Norm($v) => $float,
      FunctionValuesEnum::ByteKnnVectorField($v) => $float,
      FunctionValuesEnum::FloatKnnVectorField($v) => $float,
      FunctionValuesEnum::ConstKnnByteVector($v) => $float,
      FunctionValuesEnum::ConstKnnFloat($v) => $float,
      FunctionValuesEnum::ByteVectorSimilarity($v) => $float,
      FunctionValuesEnum::FloatVectorSimilarity($v) => $float,
      FunctionValuesEnum::ConstInt($v) => $int,
      FunctionValuesEnum::IDF($v) => $double,
      FunctionValuesEnum::TotalTermFreq($v) => $long,
      FunctionValuesEnum::DoubleConst($v) => $double,
      FunctionValuesEnum::EnumField($v) => $int,
      FunctionValuesEnum::Int($v) => $int,
      FunctionValuesEnum::Float($v) => $float,
      FunctionValuesEnum::Double($v) => $double,
      FunctionValuesEnum::Long($v) => $long,
      FunctionValuesEnum::MultiValuedInt($v) => $int,
      FunctionValuesEnum::MultiValuedFloat($v) => $float,
      FunctionValuesEnum::MultiValuedDouble($v) => $double,
      FunctionValuesEnum::MultiValuedLong($v) => $long,
    }
  }};
}

// Select test-only variants here. A cfg(test) inside the exported macro
// would refer to the calling crate, which can be a downstream test.
#[cfg(test)]
macro_rules! dispatch_function_values {
  ($($args:tt)*) => {
    $crate::dispatch_function_values!(@fixture Score, $($args)*)
  };
}

impl<
  N: NumericDocValues,
  M: NumericDocValues,
  B: BinaryDocValues,
  S: SortedDocValues,
  T: Terms,
  Norm: NumericDocValues,
  BV: ByteVectorValues,
  FV: FloatVectorValues,
> FunctionValues for FunctionValuesEnum<N, M, B, S, T, Norm, BV, FV>
{
  type Object = ValueObject;
  type RangeScorer = NumericRangeScorer<N, M, B, S, T, Norm, BV, FV>;

  // Only the test's ScoreValueSource reads the scorer from the context.
  #[cfg(test)]
  fn set_scorer<SC: Scorable + ?Sized>(&mut self, scorer: &mut SC) -> Result<()> {
    if let Self::Score(values) = self {
      values.set_scorer(scorer)?;
    }
    Ok(())
  }

  fn byte_val(&mut self, doc: i32) -> Result<i8> {
    dispatch_function_values!(self, byte_val(doc))
  }

  fn short_val(&mut self, doc: i32) -> Result<i16> {
    dispatch_function_values!(self, short_val(doc))
  }

  fn float_val(&mut self, doc: i32) -> Result<f32> {
    dispatch_function_values!(self, float_val(doc))
  }

  fn float_val_if_exists(&mut self, doc: i32) -> Result<Option<f32>> {
    dispatch_function_values!(self, float_val_if_exists(doc))
  }

  fn int_val(&mut self, doc: i32) -> Result<i32> {
    dispatch_function_values!(self, int_val(doc))
  }

  fn long_val(&mut self, doc: i32) -> Result<i64> {
    dispatch_function_values!(self, long_val(doc))
  }

  fn double_val(&mut self, doc: i32) -> Result<f64> {
    dispatch_function_values!(self, double_val(doc))
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    dispatch_function_values!(self, str_val(doc))
  }

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    dispatch_function_values!(self, bool_val(doc))
  }

  fn float_vector_val(&mut self, doc: i32) -> Result<Option<FloatVectorValue<'_>>> {
    dispatch_function_values!(self, float_vector_val(doc))
  }

  fn byte_vector_val(&mut self, doc: i32) -> Result<Option<ByteVectorValue<'_>>> {
    dispatch_function_values!(self, byte_vector_val(doc))
  }

  fn bytes_val(&mut self, doc: i32, target: &mut BytesRefBuilder<Vec<u8>>) -> Result<bool> {
    dispatch_function_values!(self, bytes_val(doc, target))
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<ValueObject>> {
    dispatch_function_values!(@typed self, |v| {
      Float => Ok(v.object_val(doc)?.map(ValueObject::Float)),
      Double => Ok(v.object_val(doc)?.map(ValueObject::Double)),
      Int => Ok(v.object_val(doc)?.map(ValueObject::Int)),
      Long => Ok(v.object_val(doc)?.map(ValueObject::Long)),
      ValueObject => v.object_val(doc),
      BytesRef => Ok(v.object_val(doc)?.map(ValueObject::Str)),
      Literal => Ok(v.object_val(doc)?.map(ValueObject::Str)),
    })
  }

  fn exists(&mut self, doc: i32) -> Result<bool> {
    dispatch_function_values!(self, exists(doc))
  }

  fn ord_val(&mut self, doc: i32) -> Result<i32> {
    dispatch_function_values!(self, ord_val(doc))
  }

  fn num_ord(&self) -> Result<i32> {
    dispatch_function_values!(self, num_ord())
  }

  fn cost(&self) -> f32 {
    dispatch_function_values!(self, cost())
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    dispatch_function_values!(self, to_string(doc))
  }

  // A caller retaining the enum across calls needs a common mutable value.
  // Loops under dispatch_function_values! use the native DocValues filler instead.
  fn get_value_filler(&mut self) -> impl ValueFiller {
    let mval = dispatch_function_values!(@typed self, |_v| {
      Float => MutableValueEnum::Float(MutableValueFloat::default()),
      Double => MutableValueEnum::Double(MutableValueDouble::default()),
      Int => MutableValueEnum::Int(MutableValueInt::default()),
      Long => MutableValueEnum::Long(MutableValueLong::default()),
      ValueObject => MutableValueEnum::Float(MutableValueFloat::default()),
      BytesRef => MutableValueEnum::Str(MutableValueStr::default()),
      Literal => MutableValueEnum::Str(MutableValueStr::default()),
    });
    FunctionValueFiller { values: self, mval }
  }

  fn byte_val_into(&mut self, doc: i32, vals: &mut [i8]) -> Result<()> {
    dispatch_function_values!(self, byte_val_into(doc, vals))
  }

  fn short_val_into(&mut self, doc: i32, vals: &mut [i16]) -> Result<()> {
    dispatch_function_values!(self, short_val_into(doc, vals))
  }

  fn float_val_into(&mut self, doc: i32, vals: &mut [f32]) -> Result<()> {
    dispatch_function_values!(self, float_val_into(doc, vals))
  }

  fn int_val_into(&mut self, doc: i32, vals: &mut [i32]) -> Result<()> {
    dispatch_function_values!(self, int_val_into(doc, vals))
  }

  fn long_val_into(&mut self, doc: i32, vals: &mut [i64]) -> Result<()> {
    dispatch_function_values!(self, long_val_into(doc, vals))
  }

  fn double_val_into(&mut self, doc: i32, vals: &mut [f64]) -> Result<()> {
    dispatch_function_values!(self, double_val_into(doc, vals))
  }

  fn str_val_into(&mut self, doc: i32, vals: &mut [Option<String>]) -> Result<()> {
    dispatch_function_values!(self, str_val_into(doc, vals))
  }

  fn explain(&mut self, doc: i32) -> Result<Explanation> {
    dispatch_function_values!(self, explain(doc))
  }

  fn get_range_scorer<LR: LeafReader>(
    self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self::RangeScorer> {
    NumericRangeScorer::new(
      self,
      reader_context,
      lower_val,
      upper_val,
      include_lower,
      include_upper,
    )
  }
}

// The native values and range types are shared by the range and bulk scorers.
// Keep inline and boxed values separate for bulk scoring.
macro_rules! function_value_types {
  ($apply:ident, $values:ty) => {
    $apply! {
      inline {
        Const: ConstValues => FloatRange,
        ConstKnnByteVector: ConstKnnByteVectorValueSource => FloatRange,
        ConstKnnFloat: ConstKnnFloatValueSource => FloatRange,
        SumFloat: MultiFloatValues<SumFloatFunction, $values> => FloatRange,
        ProductFloat: MultiFloatValues<ProductFloatFunction, $values> => FloatRange,
        MaxFloat: MultiFloatValues<MaxFloatFunction, $values> => FloatRange,
        MinFloat: MultiFloatValues<MinFloatFunction, $values> => FloatRange,
        Def: DefValues<$values> => FloatRange,
        Vector: VectorValues<$values> => FloatRange,
        Literal: LiteralValues => FloatRange,
        TotalTermFreq: TotalTermFreqValues => LongRange,
        DoubleConst: DoubleConstValues => DoubleRange,
      }
      boxed {
        DivFloat: DualFloatValues<DivFloatFunction, $values> => FloatRange,
        PowFloat: DualFloatValues<PowFloatFunction, $values> => FloatRange,
        LinearFloat: LinearFloatValues<$values> => FloatRange,
        ReciprocalFloat: ReciprocalFloatValues<$values> => FloatRange,
        ScaleFloat: ScaleFloatValues<$values> => FloatRange,
        RangeMapFloat: RangeMapFloatValues<$values> => FloatRange,
        If: IfValues<$values> => FloatRange,
        JoinDocFreq: JoinDocFreqValues<S, T> => IntRange,
        BytesRef: BytesRefFieldValues<B, S> => BytesRefRange,
        TermFreq: TermFreqValues<T> => IntRange,
        TF: TFValues<T> => FloatRange,
        Norm: NormValues<Norm> => FloatRange,
        ByteKnnVectorField: VectorFieldFunction<ByteKnnVectorFieldSource, BV> => FloatRange,
        FloatKnnVectorField: VectorFieldFunction<FloatKnnVectorFieldSource, FV> => FloatRange,
        ByteVectorSimilarity: VectorSimilarityValues<ByteVectorSimilarityFunction, $values> => FloatRange,
        FloatVectorSimilarity: VectorSimilarityValues<FloatVectorSimilarityFunction, $values> => FloatRange,
        ConstInt: ConstIntDocValues => IntRange,
        IDF: ConstDoubleDocValues => DoubleRange,
        EnumField: EnumFieldValues<N> => IntRange,
        Int: IntFieldValues<IntFieldSource, N> => IntRange,
        Float: FloatFieldValues<FloatFieldSource, N> => FloatRange,
        Double: DoubleFieldValues<DoubleFieldSource, N> => DoubleRange,
        Long: LongFieldValues<LongFieldSource, N> => LongRange,
        MultiValuedInt: IntFieldValues<MultiValuedIntFieldSource, M> => IntRange,
        MultiValuedFloat: FloatFieldValues<MultiValuedFloatFieldSource, FilterNumericDocValuesImpl1<M>> => FloatRange,
        MultiValuedDouble: DoubleFieldValues<MultiValuedDoubleFieldSource, FilterNumericDocValuesImpl2<M>> => DoubleRange,
        MultiValuedLong: LongFieldValues<MultiValuedLongFieldSource, M> => LongRange,
      }
    }
  };
}
#[cfg(not(test))]
pub(crate) use function_value_types;

pub use range_scorer::NumericRangeScorer;

#[expect(
  clippy::upper_case_acronyms,
  reason = "Generated scorer variants mirror the public FunctionValuesEnum::IDF variant."
)]
mod range_scorer {
  use super::*;
  use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
  use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
  use crate::core::search::scorable::{ChildScorable, FixedScore, Scorable, either_scorable};
  #[cfg(test)]
  use crate::core::search::scorer::ScorerKind;
  use crate::core::search::scorer::{TwoPhaseState, either_scorer};
  use crate::core::search::two_phase_iterator::TwoPhaseIterator;
  use crate::queries::function::docvalues::double_doc_values::DoubleRange;
  use crate::queries::function::docvalues::int_doc_values::IntRange;
  use crate::queries::function::docvalues::long_doc_values::LongRange;

  // Each variant owns its native scorer. The two-phase iterator can now scan
  // all candidates in next_doc or advance without rechecking the value type.
  macro_rules! range_scorers {
    (inline { $($inline:tt)* } boxed { $($fields:tt)* }) => {
      #[cfg(test)]
      range_scorers!(Score: ScoreValues => FloatRange, $($inline)* $($fields)*);
      #[cfg(not(test))]
      range_scorers!($($inline)* $($fields)*);
    };
    ($($variant:ident: $values:ty => $range:ident,)+) => {
      either_scorable!(pub RangeScorable { $($variant: $variant,)* });
      either_scorer!(pub RangeScorer {
        iter = DocIdSetIterator, two_phase = TwoPhaseIterator, scorable = RangeScorable;
        $($variant: $variant,)*
      });

      pub type NumericRangeScorer<N, M, B = EmptyBinary, S = EmptySorted, T = EmptyTerms, Norm = EmptyNumeric, BV = DummyByteVectorValues, FV = DummyFloatVectorValues> = RangeScorer<
        $(ValueSourceScorer<$values, $range>,)*
      >;

      impl<N: NumericDocValues, M: NumericDocValues, B: BinaryDocValues, S: SortedDocValues, T: Terms, Norm: NumericDocValues, BV: ByteVectorValues, FV: FloatVectorValues> NumericRangeScorer<N, M, B, S, T, Norm, BV, FV> {
        pub(super) fn new<LR: LeafReader>(
          values: FunctionValuesEnum<N, M, B, S, T, Norm, BV, FV>,
          reader_context: &LeafReaderContext<LR>,
          lower_val: Option<&str>,
          upper_val: Option<&str>,
          include_lower: bool,
          include_upper: bool,
        ) -> Result<Self> {
          match values {
            $(FunctionValuesEnum::$variant(v) => v.get_range_scorer(
              reader_context, lower_val, upper_val, include_lower, include_upper,
            ).map(Self::$variant),)*
          }
        }

        /// Check a single document without advancing the approximation.
        pub fn matches(&mut self, doc: i32) -> Result<bool> {
          match self {
            $(Self::$variant(scorer) => scorer.matches(doc),)*
          }
        }
      }
    };
  }

  function_value_types!(range_scorers, FunctionValuesEnum<N, M, B, S, T, Norm, BV, FV>);
}

struct FunctionValueFiller<
  'a,
  N,
  M,
  B,
  S,
  T: Terms,
  Norm,
  BV: ByteVectorValues,
  FV: FloatVectorValues,
> {
  values: &'a mut FunctionValuesEnum<N, M, B, S, T, Norm, BV, FV>,
  mval: MutableValueEnum,
}

impl<
  N: NumericDocValues,
  M: NumericDocValues,
  B: BinaryDocValues,
  S: SortedDocValues,
  T: Terms,
  Norm: NumericDocValues,
  BV: ByteVectorValues,
  FV: FloatVectorValues,
> ValueFiller for FunctionValueFiller<'_, N, M, B, S, T, Norm, BV, FV>
{
  type Value = MutableValueEnum;

  fn get_value(&self) -> &Self::Value {
    &self.mval
  }

  fn fill_value(&mut self, doc: i32) -> Result<()> {
    self.mval = dispatch_function_values!(@typed self.values, |v| {
      Float => MutableValueEnum::Float(MutableValueFloat {
        value: v.float_val(doc)?,
        exists: v.exists(doc)?,
      }),
      Double => MutableValueEnum::Double(MutableValueDouble {
        value: v.double_val(doc)?,
        exists: v.exists(doc)?,
      }),
      Int => MutableValueEnum::Int(MutableValueInt {
        value: v.int_val(doc)?,
        exists: v.exists(doc)?,
      }),
      Long => MutableValueEnum::Long(MutableValueLong {
        value: v.long_val(doc)?,
        exists: v.exists(doc)?,
      }),
      // IfFunction and DefFunction inherit the default float filler, which does not check exists.
      ValueObject => MutableValueEnum::Float(MutableValueFloat {
        value: v.float_val(doc)?,
        exists: true,
      }),
      BytesRef => {
        let MutableValueEnum::Str(mval) = &mut self.mval else {
          return Err(LuceneError::illegal_state("BytesRef requires a string value filler"));
        };
        mval.exists = v.exists(doc)?;
        mval.value.clear();
        v.bytes_val(doc, &mut mval.value)?;
        return Ok(());
      },
      Literal => {
        let MutableValueEnum::Str(mval) = &mut self.mval else {
          return Err(LuceneError::illegal_state("Literal requires a string value filler"));
        };
        mval.exists = v.bytes_val(doc, &mut mval.value)?;
        return Ok(());
      },
    });
    Ok(())
  }
}

pub(super) fn float_range_bounds(
  lower_val: Option<&str>,
  upper_val: Option<&str>,
) -> Result<(f32, f32)> {
  let lower = match lower_val {
    None => f32::NEG_INFINITY,
    Some(s) => s
      .trim()
      .parse::<f32>()
      .map_err(|_| LuceneError::illegal_argument(format!("Invalid float: {s}")))?,
  };
  let upper = match upper_val {
    None => f32::INFINITY,
    Some(s) => s
      .trim()
      .parse::<f32>()
      .map_err(|_| LuceneError::illegal_argument(format!("Invalid float: {s}")))?,
  };

  Ok((lower, upper))
}

/// Fills a reusable [`MutableValue`] with the value of a specified document.
/// Implementations of [`FunctionValues`] that produce values other than floats
/// should provide their own [`ValueFiller`].
///
/// @lucene.experimental
pub trait ValueFiller {
  type Value: MutableValue;

  /// Returns the [`MutableValue`] reused across calls.
  fn get_value(&self) -> &Self::Value;

  /// Fills the same [`MutableValue`] on each call. To check whether the value
  /// exists, call [`MutableValue::exists`] on the result of [`Self::get_value`].
  fn fill_value(&mut self, doc: i32) -> Result<()>;
}

struct FloatValueFiller<'a, V> {
  values: &'a mut V,
  mval: MutableValueFloat,
}

impl<V: FunctionValues> ValueFiller for FloatValueFiller<'_, V> {
  type Value = MutableValueFloat;

  fn get_value(&self) -> &Self::Value {
    &self.mval
  }

  fn fill_value(&mut self, doc: i32) -> Result<()> {
    self.mval.value = self.values.float_val(doc)?;
    Ok(())
  }
}

// The default range scorer in FunctionValues uses floatVal. Other numeric types
// override both the matcher and the range parser in their DocValues implementation.
impl FloatRange {
  pub fn get_range_scorer<V: FunctionValues, LR: LeafReader>(
    values: V,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<ValueSourceScorer<V, FloatRange>> {
    let (lower, upper) = float_range_bounds(lower_val, upper_val)?;
    ValueSourceScorer::new(
      reader_context,
      values,
      FloatRange {
        lower,
        upper,
        include_lower,
        include_upper,
      },
      None,
    )
  }
}
pub struct FloatRange {
  lower: f32,
  upper: f32,
  include_lower: bool,
  include_upper: bool,
}
impl<V: FunctionValues> ValueSourceMatcher<V> for FloatRange {
  fn matches(&mut self, values: &mut V, doc: i32) -> Result<bool> {
    if !values.exists(doc)? {
      return Ok(false);
    }
    let val = FunctionValues::float_val(values, doc)?;
    let lower = if self.include_lower {
      val >= self.lower
    } else {
      val > self.lower
    };
    let upper = if self.include_upper {
      val <= self.upper
    } else {
      val < self.upper
    };
    Ok(lower && upper)
  }
}
