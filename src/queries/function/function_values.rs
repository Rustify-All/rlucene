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
use crate::core::index::byte_vector_values::ByteVectorValue;
use crate::core::index::bytes_ref_builder::BytesRefBuilder;
use crate::core::index::float_vector_values::FloatVectorValue;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::explanation::Explanation;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::mutable::mutable_value::MutableValue;
use crate::core::util::mutable::mutable_value_float::MutableValueFloat;
use crate::queries::function::value_source_scorer::{ValueSourceMatcher, ValueSourceScorer};

/// Represents field values as different types. Normally created by a
/// [`ValueSource`](super::value_source::ValueSource) for a particular field and reader.
// FunctionValues is separate from ValueSource so that query evaluation can
// create an object without the query itself retaining a reference to it.
// - Queries must be thread-safe.
// - Queries often serve as cache keys and should not retain large objects.
pub trait FunctionValues {
  /// The mutable representation of the native value returned by [`Self::object_val`].
  type Value: MutableValue
  where
    Self: Sized;
  type RangeMatcher: ValueSourceMatcher<Self>
  where
    Self: Sized;

  fn byte_val(&mut self, _doc: i32) -> Result<i8> {
    Err(LuceneError::unsupported_operation("byteVal"))
  }

  fn short_val(&mut self, _doc: i32) -> Result<i16> {
    Err(LuceneError::unsupported_operation("shortVal"))
  }

  fn float_val(&mut self, _doc: i32) -> Result<f32> {
    Err(LuceneError::unsupported_operation("floatVal"))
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
  fn object_val(&mut self, doc: i32) -> Result<Option<<Self::Value as MutableValue>::Object>>
  where
    Self: Sized;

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
  ) -> Result<ValueSourceScorer<Self, Self::RangeMatcher>>
  where
    Self: Sized;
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
