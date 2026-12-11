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
use crate::core::index::doc_values::{DocValues, Numeric, NumericDocValuesWithEmpty};
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::search::double_values::DoubleValues;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort_field_enum::SortFieldEnum;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};

/// Base trait for producing [`DoubleValues`].
///
/// To obtain a [`DoubleValues`] object for a leaf reader, clients should call
/// [`DoubleValuesSource::rewrite`] against the top-level searcher, and then
/// call [`DoubleValuesSource::get_values`] on the resulting
/// [`DoubleValuesSource`].
///
/// Use [`from_double_field`], [`from_float_field`], [`from_long_field`], or
/// [`from_int_field`] for [`NumericDocValues`] fields with the corresponding
/// encoding.
///
/// Scores may be used as a source for value calculations by wrapping a scorer
/// as [`DoubleValues`] and passing the resulting values to
/// [`DoubleValuesSource::get_values`]. The scores can then be accessed by
/// implementations that require them.
pub trait DoubleValuesSource<IRC>: SegmentCacheable<IRC> + Display
where
  IRC: IndexReaderContext,
{
  type Values: DoubleValues;

  /// Returns a [`DoubleValues`] instance for the passed-in
  /// [`LeafReaderContext`] and scores.
  ///
  /// If scores are not needed to calculate the values (i.e.,
  /// [`DoubleValuesSource::needs_scores`] returns `false`), callers may safely
  /// pass `None` for the `scores` parameter.
  fn get_values(
    &self,
    ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    scores: Option<Box<dyn DoubleValues>>,
  ) -> Result<Self::Values>;

  /// Return `true` if document scores are needed to calculate values.
  fn needs_scores(&self) -> bool;

  /// An explanation of the value for the named document.
  ///
  /// # Parameters
  /// - `ctx`: the reader's context to create the [`Explanation`] for.
  /// - `doc_id`: the document's id relative to the given context's reader.
  ///
  /// # Returns
  /// An [`Explanation`] for the value.
  fn explain(
    &self,
    _ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    _doc_id: i32,
    _score_explanation: Explanation,
  ) -> Result<Explanation> {
    todo!()
  }

  /// Return a [`DoubleValuesSource`] specialized for the given
  /// [`IndexSearcher`].
  ///
  /// Implementations should assume that this will only be called once.
  /// IndexReader-independent implementations can just return themselves.
  ///
  /// Queries that use [`DoubleValuesSource`] objects should call `rewrite`
  /// during [`QueryBase::create_weight`](crate::core::search::query::QueryBase::create_weight) rather than during [`QueryBase::rewrite`](crate::core::search::query::QueryBase::rewrite) to
  /// avoid IndexReader reference leakage.
  ///
  /// For the same reason, implementations that cache references to the
  /// [`IndexSearcher`] should return a new object from this method.
  type Rewritten: DoubleValuesSource<IRC>;
  fn rewrite<SIM>(&self, reader: &IndexSearcher<IRC, SIM>) -> Result<Self::Rewritten>
  where
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync;

  /// Create a sort field based on the value of this producer.
  ///
  /// # Parameters
  /// - `reverse`: `true` if the sort should be decreasing.
  fn get_sort_field(&self, _reverse: bool) -> Result<SortFieldEnum> {
    todo!()
  }
}

impl<IRC, T> DoubleValuesSource<IRC> for Box<T>
where
  IRC: IndexReaderContext,
  T: DoubleValuesSource<IRC> + ?Sized,
{
  type Values = T::Values;

  fn get_values(
    &self,
    ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    scores: Option<Box<dyn DoubleValues>>,
  ) -> Result<Self::Values> {
    self.as_ref().get_values(ctx, scores)
  }

  fn needs_scores(&self) -> bool {
    self.as_ref().needs_scores()
  }

  fn explain(
    &self,
    ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc_id: i32,
    score_explanation: Explanation,
  ) -> Result<Explanation> {
    self.as_ref().explain(ctx, doc_id, score_explanation)
  }

  type Rewritten = T::Rewritten;

  fn rewrite<SIM>(&self, reader: &IndexSearcher<IRC, SIM>) -> Result<Self::Rewritten>
  where
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.as_ref().rewrite(reader)
  }

  fn get_sort_field(&self, reverse: bool) -> Result<SortFieldEnum> {
    self.as_ref().get_sort_field(reverse)
  }
}

/// Built-in sources for queries that take a [`DoubleValuesSource`].
///
/// Queries select a concrete source before they build a scorer, so document
/// iteration can use that source's [`DoubleValues`] directly.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum DoubleValuesSourceEnum {
  DoubleField(DoubleFieldDoubleValuesSource),
  FloatField(FloatFieldDoubleValuesSource),
  LongField(LongFieldDoubleValuesSource),
  Constant(ConstantValuesSource),
}

impl DoubleValuesSourceEnum {
  /// Returns the source specialized for the given searcher.
  pub(crate) fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Self>
  where
    IRC: IndexReaderContext,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::DoubleField(source) => Ok(Self::DoubleField(source.rewrite(searcher)?)),
      Self::FloatField(source) => Ok(Self::FloatField(source.rewrite(searcher)?)),
      Self::LongField(source) => Ok(Self::LongField(source.rewrite(searcher)?)),
      Self::Constant(source) => Ok(Self::Constant(source.rewrite(searcher)?)),
    }
  }
}

impl From<DoubleFieldDoubleValuesSource> for DoubleValuesSourceEnum {
  fn from(source: DoubleFieldDoubleValuesSource) -> Self {
    Self::DoubleField(source)
  }
}

impl From<FloatFieldDoubleValuesSource> for DoubleValuesSourceEnum {
  fn from(source: FloatFieldDoubleValuesSource) -> Self {
    Self::FloatField(source)
  }
}

impl From<LongFieldDoubleValuesSource> for DoubleValuesSourceEnum {
  fn from(source: LongFieldDoubleValuesSource) -> Self {
    Self::LongField(source)
  }
}

impl From<ConstantValuesSource> for DoubleValuesSourceEnum {
  fn from(source: ConstantValuesSource) -> Self {
    Self::Constant(source)
  }
}

impl Display for DoubleValuesSourceEnum {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::DoubleField(source) => Display::fmt(source, f),
      Self::FloatField(source) => Display::fmt(source, f),
      Self::LongField(source) => Display::fmt(source, f),
      Self::Constant(source) => Display::fmt(source, f),
    }
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for DoubleValuesSourceEnum {
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    match self {
      Self::DoubleField(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::FloatField(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::LongField(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::Constant(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
    }
  }
}

/// Creates a source for a NumericDocValues field with the given decoder.
fn from_field<F: Into<String>, D: FieldValueDecoder>(field: F, decoder: D) -> FieldValuesSource<D> {
  FieldValuesSource {
    field: field.into(),
    decoder,
  }
}

/// Creates a [`DoubleValuesSource`] that wraps a double-valued field.
pub fn from_double_field<F: Into<String>>(field: F) -> DoubleFieldDoubleValuesSource {
  from_field(field, DoubleBitsDecoder)
}

/// Creates a [`DoubleValuesSource`] that wraps a float-valued field.
pub fn from_float_field<F: Into<String>>(field: F) -> FloatFieldDoubleValuesSource {
  from_field(field, FloatBitsDecoder)
}

/// Creates a [`DoubleValuesSource`] that wraps a long-valued field.
pub fn from_long_field<F: Into<String>>(field: F) -> LongFieldDoubleValuesSource {
  from_field(field, LongToDoubleDecoder)
}

/// Creates a [`DoubleValuesSource`] that wraps an int-valued field.
pub fn from_int_field<F: Into<String>>(field: F) -> LongFieldDoubleValuesSource {
  from_long_field(field)
}

/// Creates a [`DoubleValuesSource`] that always returns a constant value.
pub fn constant(value: f64) -> ConstantValuesSource {
  ConstantValuesSource { value }
}

/// Converts a stored NumericDocValues value to a double.
pub trait FieldValueDecoder: Clone {
  fn decode(&self, raw: i64) -> f64;
}

/// Decodes the raw bits stored by a [`DoubleDocValuesField`](crate::core::document::double_doc_values_field::DoubleDocValuesField).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct DoubleBitsDecoder;

impl FieldValueDecoder for DoubleBitsDecoder {
  fn decode(&self, raw: i64) -> f64 {
    f64::from_bits(raw as u64)
  }
}

/// Decodes the raw bits stored by a [`FloatDocValuesField`](crate::core::document::float_doc_values_field::FloatDocValuesField).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FloatBitsDecoder;

impl FieldValueDecoder for FloatBitsDecoder {
  fn decode(&self, raw: i64) -> f64 {
    f64::from(f32::from_bits(raw as u32))
  }
}

/// Converts a stored integer value to a double.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct LongToDoubleDecoder;

impl FieldValueDecoder for LongToDoubleDecoder {
  fn decode(&self, raw: i64) -> f64 {
    raw as f64
  }
}

/// The field source returned by [`from_double_field`].
pub type DoubleFieldDoubleValuesSource = FieldValuesSource<DoubleBitsDecoder>;

/// The field source returned by [`from_float_field`].
pub type FloatFieldDoubleValuesSource = FieldValuesSource<FloatBitsDecoder>;

/// The field source returned by [`from_long_field`] and [`from_int_field`].
pub type LongFieldDoubleValuesSource = FieldValuesSource<LongToDoubleDecoder>;

/// A value source that returns the same value for every document.
#[derive(Clone, Copy, Debug)]
pub struct ConstantValuesSource {
  value: f64,
}

impl<IRC: IndexReaderContext> DoubleValuesSource<IRC> for ConstantValuesSource {
  type Values = ConstantDoubleValues;
  type Rewritten = Self;

  fn rewrite<SIM>(&self, _searcher: &IndexSearcher<IRC, SIM>) -> Result<Self::Rewritten>
  where
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(*self)
  }

  fn get_values(
    &self,
    _ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    _scores: Option<Box<dyn DoubleValues>>,
  ) -> Result<Self::Values> {
    Ok(ConstantDoubleValues { value: self.value })
  }

  fn needs_scores(&self) -> bool {
    false
  }

  fn explain(
    &self,
    _ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    _doc_id: i32,
    _score_explanation: Explanation,
  ) -> Result<Explanation> {
    Ok(Explanation::match_no_details(self.value, self.to_string()))
  }

  fn get_sort_field(&self, _reverse: bool) -> Result<SortFieldEnum> {
    Err(LuceneError::unsupported_operation(
      "sorting by a DoubleValuesSource is not implemented",
    ))
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for ConstantValuesSource {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}

impl Hash for ConstantValuesSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    BitUtil::double_to_long_bits(self.value).hash(state);
  }
}

impl PartialEq for ConstantValuesSource {
  fn eq(&self, other: &Self) -> bool {
    BitUtil::double_to_long_bits(self.value) == BitUtil::double_to_long_bits(other.value)
  }
}

impl Eq for ConstantValuesSource {}

impl Display for ConstantValuesSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let value = self.value;
    if value.is_infinite() {
      let sign = if value.is_sign_negative() { "-" } else { "" };
      return write!(f, "constant({sign}Infinity)");
    }
    if value.is_nan() || value == 0.0 {
      return write!(f, "constant({value:?})");
    }
    // Format at the shortest precision and use an even last digit on a tie.
    if (1e-3..1e7).contains(&value.abs()) {
      let decimal = format!("{value:?}");
      let precision = decimal
        .split_once('.')
        .map_or(1, |(_, fraction)| fraction.len());
      return write!(f, "constant({value:.precision$})");
    }
    // Java uses scientific notation outside this range and keeps at least one fractional digit.
    let scientific = format!("{value:E}");
    let precision = scientific
      .split_once('E')
      .and_then(|(significand, _)| significand.split_once('.'))
      .map_or(1, |(_, fraction)| fraction.len());
    write!(f, "constant({value:.precision$E})")
  }
}

/// Per-document values that always return the configured constant.
pub struct ConstantDoubleValues {
  value: f64,
}

impl DoubleValues for ConstantDoubleValues {
  fn double_value(&mut self) -> Result<f64> {
    Ok(self.value)
  }

  fn advance_exact(&mut self, _doc: i32) -> Result<bool> {
    Ok(true)
  }
}

/// A NumericDocValues field and the decoder for its stored values.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct FieldValuesSource<D> {
  field: String,
  decoder: D,
}

impl<D> Display for FieldValuesSource<D> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "double({})", self.field)
  }
}

impl<IRC: IndexReaderContext, D: FieldValueDecoder> DoubleValuesSource<IRC>
  for FieldValuesSource<D>
{
  type Values = FieldDoubleValues<Numeric<IRCLeafReader<IRC>>, D>;

  fn get_values(
    &self,
    ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    _scores: Option<Box<dyn DoubleValues>>,
  ) -> Result<Self::Values> {
    let values = DocValues::get_numeric(ctx.reader(), &self.field)?;
    Ok(FieldDoubleValues {
      values,
      decoder: self.decoder.clone(),
    })
  }

  fn needs_scores(&self) -> bool {
    false
  }

  fn explain(
    &self,
    ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc_id: i32,
    _score_explanation: Explanation,
  ) -> Result<Explanation> {
    let mut values = <Self as DoubleValuesSource<IRC>>::get_values(self, ctx, None)?;
    if values.advance_exact(doc_id)? {
      Ok(Explanation::match_no_details(
        values.double_value()?,
        self.to_string(),
      ))
    } else {
      Ok(Explanation::no_match_no_details(self.to_string()))
    }
  }

  type Rewritten = Self;

  fn rewrite<SIM>(&self, _searcher: &IndexSearcher<IRC, SIM>) -> Result<Self::Rewritten>
  where
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(self.clone())
  }

  fn get_sort_field(&self, _reverse: bool) -> Result<SortFieldEnum> {
    Err(LuceneError::unsupported_operation(
      "sorting by a DoubleValuesSource is not implemented",
    ))
  }
}

impl<IRC: IndexReaderContext, D> SegmentCacheable<IRC> for FieldValuesSource<D> {
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    DocValues::is_cacheable(ctx, [self.field.as_str()])
  }
}

/// Per-document numeric doc values with a concrete decoder.
pub struct FieldDoubleValues<N, D> {
  values: N,
  decoder: D,
}

impl<N, D> FieldDoubleValues<NumericDocValuesWithEmpty<N>, D> {
  /// Selects the field-backed cursor before a scorer starts iterating documents.
  pub(crate) fn into_present(self) -> Option<FieldDoubleValues<N, D>> {
    match self.values {
      NumericDocValuesWithEmpty::A(values) => Some(FieldDoubleValues {
        values,
        decoder: self.decoder,
      }),
      NumericDocValuesWithEmpty::B(_) => None,
    }
  }
}

impl<N: NumericDocValues, D: FieldValueDecoder> DoubleValues for FieldDoubleValues<N, D> {
  fn double_value(&mut self) -> Result<f64> {
    let raw = self.values.long_value()?;
    Ok(self.decoder.decode(raw))
  }

  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    self.values.advance_exact(doc)
  }
}
