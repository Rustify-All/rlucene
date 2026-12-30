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
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::comparators::long_comparator::{LongComparator, LongLeafComparator};
use crate::core::search::double_values::DoubleValues;
use crate::core::search::double_values_source::{
  ConstantDoubleValues, DoubleValuesSource, DoubleValuesSourceEnum, FieldDoubleValues,
  LeafDoubleValues, LongDoubleValues, LongDoubleValuesSource, LongToDoubleDecoder,
  RewrittenDoubleValuesSource, SortableLongDoubleValues, SortableLongDoubleValuesSource,
};
use crate::core::search::field_comparator::FieldComparatorEnum;
use crate::core::search::field_comparator_source::{
  FieldComparatorSource, FieldComparatorSourceEnum,
};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_field_comparator::LeafFieldComparatorEnum;
use crate::core::search::long_values::LongValues;
use crate::core::search::pruning::Pruning;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort_field::{
  IndexSorterEnumSorter, MissingValueEnum, SortField, SortFiledBase,
};
use crate::core::search::sort_field_enum::SortFieldEnum;
use crate::core::store::DataOutput;
use crate::core::util::core_helper::IdentityArc;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::impl_from_for_enum;
use crate::queries::function::index_reader_functions::{
  NoCacheConstantLongValuesSource, SumTotalTermFreqValuesSource,
};
use std::any::Any;
use std::fmt::{self, Display};
use std::sync::Arc;

/// Produces [`LongValues`] for a leaf reader. Rewrite the source against the
/// top-level searcher before calling [`LongValuesSource::get_values`].
///
/// Use [`from_long_field`] or [`from_int_field`] for numeric doc values fields
/// with the corresponding encoding.
/// For `f32` or `f64` fields, use [`DoubleValuesSource::to_long_values_source`] on the field source.
pub trait LongValuesSource: Clone + Display {
  type Values<LR: LeafReader>: LongValues;

  /// Returns the values for this leaf. Scores may be omitted when
  /// [`LongValuesSource::needs_scores`] returns false.
  fn get_values<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
    scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>>;

  /// Returns true if document scores are needed to calculate values.
  fn needs_scores(&self) -> bool;

  /// Type of the source specialized for an index searcher.
  type Rewritten: LongValuesSource;
  /// Returns a source specialized for `searcher`.
  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Rewritten>
  where
    IndexSearcher<IRC, SIM>: Sync;

  /// Creates a sort field for this source, in descending order if reverse is true.
  fn get_sort_field(&self, reverse: bool) -> Result<SortFieldEnum>
  where
    Self: Into<LongValuesSourceEnum>,
  {
    LongValuesSortField::new(self.clone().into(), reverse).map(Into::into)
  }

  /// Converts `i64` values to `f64` with a numeric cast. Large integers can lose precision.
  fn to_double_values_source(&self) -> DoubleLongValuesSource<Self> {
    DoubleLongValuesSource {
      inner: self.clone(),
    }
  }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DoubleLongValuesSource<S> {
  pub(crate) inner: S,
}

impl<S: LongValuesSource> DoubleValuesSource for DoubleLongValuesSource<S> {
  type Values<LR: LeafReader> = DoubleLongValues<S::Values<LR>>;

  fn get_values<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
    scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>> {
    let values = self.inner.get_values(ctx, scores)?;
    Ok(DoubleLongValues { values })
  }

  type Rewritten = DoubleLongValuesSource<S::Rewritten>;

  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Rewritten>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(self.inner.rewrite(searcher)?.to_double_values_source())
  }

  fn needs_scores(&self) -> bool {
    self.inner.needs_scores()
  }
}

pub struct DoubleLongValues<V> {
  pub(crate) values: V,
}

impl<V: LongValues> DoubleValues for DoubleLongValues<V> {
  #[inline]
  fn double_value(&mut self, scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    Ok(self.values.long_value(scores)? as f64)
  }

  #[inline]
  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    self.values.advance_exact(doc)
  }
}

// Once a leaf is opened these are the same cursors used by
// `double_values_source::from_long_field` and `double_values_source::constant`.
impl<N> DoubleLongValues<NumericDocValuesWithEmpty<N>> {
  pub(crate) fn into_present(self) -> Option<FieldDoubleValues<N, LongToDoubleDecoder>> {
    FieldDoubleValues::new(self.values, LongToDoubleDecoder).into_present()
  }
}

impl From<DoubleLongValues<ConstantLongValues>> for ConstantDoubleValues {
  fn from(values: DoubleLongValues<ConstantLongValues>) -> Self {
    Self {
      value: values.values.value as f64,
    }
  }
}

impl<IRC: IndexReaderContext, S: SegmentCacheable<IRC>> SegmentCacheable<IRC>
  for DoubleLongValuesSource<S>
{
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    self.inner.is_cacheable(ctx)
  }
}

impl<S: Display> Display for DoubleLongValuesSource<S> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "double({})", self.inner)
  }
}

/// Creates a source that wraps a long-valued field.
pub fn from_long_field<F: Into<String>>(field: F) -> FieldValuesSource {
  FieldValuesSource {
    field: field.into(),
  }
}

/// Creates a source that wraps an int-valued field.
pub fn from_int_field<F: Into<String>>(field: F) -> FieldValuesSource {
  from_long_field(field)
}

/// Creates a source that always returns the given value.
pub fn constant(value: i64) -> ConstantLongValuesSource {
  ConstantLongValuesSource { value }
}

/// A source that always returns the same `i64` value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ConstantLongValuesSource {
  value: i64,
}

impl LongValuesSource for ConstantLongValuesSource {
  type Values<LR: LeafReader> = ConstantLongValues;

  fn get_values<LR: LeafReader>(
    &self,
    _ctx: &LeafReaderContext<LR>,
    _scores: Option<&mut dyn DoubleValues>,
  ) -> Result<ConstantLongValues> {
    Ok(ConstantLongValues { value: self.value })
  }

  fn needs_scores(&self) -> bool {
    false
  }

  type Rewritten = Self;

  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self> {
    Ok(*self)
  }
}

pub struct ConstantLongValues {
  pub(crate) value: i64,
}

impl LongValues for ConstantLongValues {
  fn long_value(&mut self, _scores: Option<&mut dyn DoubleValues>) -> Result<i64> {
    Ok(self.value)
  }

  fn advance_exact(&mut self, _doc: i32) -> Result<bool> {
    Ok(true)
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for ConstantLongValuesSource {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}

impl Display for ConstantLongValuesSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "constant({})", self.value)
  }
}

impl ConstantLongValuesSource {
  /// Gets the constant value.
  pub fn get_value(&self) -> i64 {
    self.value
  }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FieldValuesSource {
  field: String,
}

impl Display for FieldValuesSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "long({})", self.field)
  }
}

impl LongValuesSource for FieldValuesSource {
  type Values<LR: LeafReader> = Numeric<LR>;

  fn get_values<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
    _scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Numeric<LR>> {
    DocValues::get_numeric(ctx.reader(), &self.field)
  }

  fn needs_scores(&self) -> bool {
    false
  }

  type Rewritten = Self;

  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self> {
    Ok(self.clone())
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for FieldValuesSource {
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    DocValues::is_cacheable(ctx, [self.field.as_str()])
  }
}

/// The source is selected once when constructing a leaf comparator.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LongValuesSourceEnum {
  Field(FieldValuesSource),
  Constant(ConstantLongValuesSource),
  SumTotalTermFreq(SumTotalTermFreqValuesSource),
  NoCacheConstant(NoCacheConstantLongValuesSource),
  Double(LongDoubleValuesSource<DoubleValuesSourceEnum>),
  SortableDouble(SortableLongDoubleValuesSource<DoubleValuesSourceEnum>),
}

impl_from_for_enum!(
  LongValuesSourceEnum,
  FieldValuesSource => Field,
  ConstantLongValuesSource => Constant,
  SumTotalTermFreqValuesSource => SumTotalTermFreq,
  NoCacheConstantLongValuesSource => NoCacheConstant,
);

impl<S: Into<DoubleValuesSourceEnum>> From<LongDoubleValuesSource<S>> for LongValuesSourceEnum {
  fn from(source: LongDoubleValuesSource<S>) -> Self {
    Self::Double(LongDoubleValuesSource {
      inner: source.inner.into(),
    })
  }
}

impl<S: Into<DoubleValuesSourceEnum>> From<SortableLongDoubleValuesSource<S>>
  for LongValuesSourceEnum
{
  fn from(source: SortableLongDoubleValuesSource<S>) -> Self {
    Self::SortableDouble(SortableLongDoubleValuesSource {
      inner: source.inner.into(),
    })
  }
}

impl LongValuesSourceEnum {
  pub fn needs_scores(&self) -> bool {
    match self {
      Self::Field(source) => source.needs_scores(),
      Self::Constant(source) => source.needs_scores(),
      Self::SumTotalTermFreq(source) => source.needs_scores(),
      Self::NoCacheConstant(source) => source.needs_scores(),
      Self::Double(source) => source.needs_scores(),
      Self::SortableDouble(source) => source.needs_scores(),
    }
  }
}

impl Display for LongValuesSourceEnum {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::Field(source) => Display::fmt(source, f),
      Self::Constant(source) => Display::fmt(source, f),
      Self::SumTotalTermFreq(source) => Display::fmt(source, f),
      Self::NoCacheConstant(source) => Display::fmt(source, f),
      Self::Double(source) => Display::fmt(source, f),
      Self::SortableDouble(source) => Display::fmt(source, f),
    }
  }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct LongValuesSortField {
  pub(crate) base: SortField,
  producer: Arc<LongValuesSourceEnum>,
}

impl LongValuesSortField {
  pub(crate) fn new(producer: LongValuesSourceEnum, reverse: bool) -> Result<Self> {
    let producer = Arc::new(producer);
    let comparator = LongValuesComparatorSource::new(Arc::clone(&producer));
    let source = FieldComparatorSourceEnum::LongValues(IdentityArc::new(Arc::new(comparator)));
    let base =
      SortField::with_comparator_reverse(Some(producer.to_string()), Some(source), reverse)?;
    Ok(Self { base, producer })
  }

  fn comparator_source_mut(&mut self) -> Result<&mut LongValuesComparatorSource> {
    let Some(FieldComparatorSourceEnum::LongValues(source)) = &mut self.base.comparator_source
    else {
      return Err(LuceneError::illegal_state(
        "LongValuesSortField requires a LongValuesComparatorSource",
      ));
    };
    Ok(Arc::make_mut(&mut source.object))
  }
}

impl SortFiledBase for LongValuesSortField {
  fn set_missing_value<T: Into<MissingValueEnum>>(&mut self, missing_value: T) -> Result<()> {
    let missing_value = missing_value.into();
    let value = match missing_value {
      MissingValueEnum::Long(value) => value,
      MissingValueEnum::Int(value) => i64::from(value),
      MissingValueEnum::Float(value) => value as i64,
      MissingValueEnum::Double(value) => value as i64,
      _ => return self.base.set_missing_value(missing_value),
    };
    self.base.missing_value = Some(missing_value);
    self.comparator_source_mut()?.set_missing_value(value);
    Ok(())
  }

  fn needs_scores(&self) -> bool {
    self.producer.needs_scores()
  }

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<SortFieldEnum>>
  where
    IRC: IndexReaderContext,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    if let Some(FieldComparatorSourceEnum::LongValues(source)) = &self.base.comparator_source
      && source.object.rewritten.is_some()
    {
      return Ok(None);
    }
    let reverse = self.base.get_reverse();
    let mut rewritten = match self.producer.as_ref() {
      LongValuesSourceEnum::Field(_)
      | LongValuesSourceEnum::Constant(_)
      | LongValuesSourceEnum::NoCacheConstant(_) => return Ok(None),
      LongValuesSourceEnum::SumTotalTermFreq(source) => {
        Self::new(source.rewrite(searcher)?.into(), reverse)?
      },
      LongValuesSourceEnum::Double(LongDoubleValuesSource { inner })
      | LongValuesSourceEnum::SortableDouble(SortableLongDoubleValuesSource { inner }) => {
        // After rewriting, both the ordinary and sortable adapters use the
        // numeric cast. Retain rewritten query state for opening leaf comparators.
        match inner.rewrite(searcher)? {
          RewrittenDoubleValuesSource::NoCacheConstant(source) => {
            Self::new(source.to_long_values_source().into(), reverse)?
          },
          RewrittenDoubleValuesSource::DoubleLongNoCacheConstant(source) => {
            Self::new(source.to_long_values_source().into(), reverse)?
          },
          source => {
            let mut field = Self::new(inner.clone().to_long_values_source().into(), reverse)?;
            if matches!(
              source,
              RewrittenDoubleValuesSource::Query(_)
                | RewrittenDoubleValuesSource::Wrapped(_)
                | RewrittenDoubleValuesSource::MultiplicativeBoost(_)
                | RewrittenDoubleValuesSource::QueryBoost(_)
            ) {
              field.comparator_source_mut()?.rewritten = Some(Arc::new(source));
            }
            field
          },
        }
      },
    };
    if let Some(missing) = self.base.get_missing_value() {
      rewritten.set_missing_value(missing.clone())?;
    }
    Ok(Some(rewritten.into()))
  }

  type IndexSort = IndexSorterEnumSorter;
  fn get_index_sorter(&self) -> Result<Option<Self::IndexSort>> {
    self.base.get_index_sorter()
  }

  fn serialize<DO: DataOutput>(&self, out: &mut DO) -> Result<()> {
    self.base.serialize(out)
  }

  type FieldComparator = FieldComparatorEnum;
  fn get_comparator(&self, num_hits: usize, pruning: Pruning) -> Result<Self::FieldComparator> {
    self.base.get_comparator(num_hits, pruning)
  }
}

impl Display for LongValuesSortField {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "<{}>", self.base.get_field().ok_or(fmt::Error)?)?;
    if self.base.get_reverse() {
      f.write_str("!")?;
    }
    Ok(())
  }
}

#[derive(Clone)]
pub struct LongValuesComparatorSource {
  producer: Arc<LongValuesSourceEnum>,
  pub(crate) rewritten: Option<Arc<dyn Any + Send + Sync>>,
  missing_value: i64,
}

impl LongValuesComparatorSource {
  fn new(producer: Arc<LongValuesSourceEnum>) -> Self {
    Self {
      producer,
      rewritten: None,
      missing_value: 0,
    }
  }

  fn set_missing_value(&mut self, missing_value: i64) {
    self.missing_value = missing_value;
  }

  pub(crate) fn get_leaf_comparator<LR: LeafReader>(
    &self,
    comparator: &mut LongComparator,
    context: &LeafReaderContext<LR>,
  ) -> Result<LeafFieldComparatorEnum<LR>> {
    use LeafDoubleValues as Values;
    use LeafFieldComparatorEnum as Leaf;
    match self.producer.as_ref() {
      LongValuesSourceEnum::Field(source) => match source.get_values(context, None)? {
        NumericDocValuesWithEmpty::A(values) => {
          LongLeafComparator::from_source(comparator, context, values)
            .map(Leaf::LongSelectedNumeric)
        },
        NumericDocValuesWithEmpty::B(empty) => {
          LongLeafComparator::from_source(comparator, context, empty).map(Leaf::LongSelectedEmpty)
        },
      },
      LongValuesSourceEnum::Constant(source) => {
        let values = source.get_values(context, None)?;
        LongLeafComparator::from_source(comparator, context, values).map(Leaf::LongConstant)
      },
      LongValuesSourceEnum::SumTotalTermFreq(source) => {
        let values = source.get_values(context, None)?;
        LongLeafComparator::from_source(comparator, context, values).map(Leaf::LongConstant)
      },
      LongValuesSourceEnum::NoCacheConstant(source) => {
        let values = source.get_values(context, None)?;
        LongLeafComparator::from_source(comparator, context, values).map(Leaf::LongConstant)
      },
      LongValuesSourceEnum::Double(source) => {
        match source.inner.get_field_values::<_, ()>(context, None)? {
          Values::DoubleField(values) => {
            LongLeafComparator::from_source(comparator, context, LongDoubleValues { values })
              .map(Leaf::CastDoubleField)
          },
          Values::FloatField(values) => {
            LongLeafComparator::from_source(comparator, context, LongDoubleValues { values })
              .map(Leaf::CastFloatField)
          },
          Values::LongField(values) => {
            LongLeafComparator::from_source(comparator, context, LongDoubleValues { values })
              .map(Leaf::CastLongField)
          },
          Values::CustomField(values) => {
            LongLeafComparator::from_source(comparator, context, LongDoubleValues { values })
              .map(Leaf::CastCustomField)
          },
          Values::TermFreq(values) => {
            LongLeafComparator::from_source(comparator, context, LongDoubleValues { values })
              .map(Leaf::CastTermFreq)
          },
          Values::Feature(values) => {
            LongLeafComparator::from_source(comparator, context, LongDoubleValues { values })
              .map(Leaf::CastFeature)
          },
          Values::Constant(values) => {
            LongLeafComparator::from_source(comparator, context, LongDoubleValues { values })
              .map(Leaf::CastConstant)
          },
          Values::Scores(values) => {
            LongLeafComparator::from_source(comparator, context, LongDoubleValues { values })
              .map(Leaf::CastScores)
          },
          Values::Empty(values) => {
            LongLeafComparator::from_source(comparator, context, LongDoubleValues { values })
              .map(Leaf::CastEmpty)
          },
          _ => Err(LuceneError::illegal_state(
            "Expected a field, constant or scores",
          )),
        }
      },
      LongValuesSourceEnum::SortableDouble(source) => {
        match source.inner.get_field_values::<_, ()>(context, None)? {
          Values::DoubleField(values) => LongLeafComparator::from_source(
            comparator,
            context,
            SortableLongDoubleValues { values },
          )
          .map(Leaf::SortableCastDoubleField),
          Values::FloatField(values) => LongLeafComparator::from_source(
            comparator,
            context,
            SortableLongDoubleValues { values },
          )
          .map(Leaf::SortableCastFloatField),
          Values::LongField(values) => LongLeafComparator::from_source(
            comparator,
            context,
            SortableLongDoubleValues { values },
          )
          .map(Leaf::SortableCastLongField),
          Values::CustomField(values) => LongLeafComparator::from_source(
            comparator,
            context,
            SortableLongDoubleValues { values },
          )
          .map(Leaf::SortableCastCustomField),
          Values::TermFreq(values) => LongLeafComparator::from_source(
            comparator,
            context,
            SortableLongDoubleValues { values },
          )
          .map(Leaf::SortableCastTermFreq),
          Values::Feature(values) => LongLeafComparator::from_source(
            comparator,
            context,
            SortableLongDoubleValues { values },
          )
          .map(Leaf::SortableCastFeature),
          Values::Constant(values) => LongLeafComparator::from_source(
            comparator,
            context,
            SortableLongDoubleValues { values },
          )
          .map(Leaf::SortableCastConstant),
          Values::Scores(values) => LongLeafComparator::from_source(
            comparator,
            context,
            SortableLongDoubleValues { values },
          )
          .map(Leaf::SortableCastScores),
          Values::Empty(values) => LongLeafComparator::from_source(
            comparator,
            context,
            SortableLongDoubleValues { values },
          )
          .map(Leaf::SortableCastEmpty),
          _ => Err(LuceneError::illegal_state(
            "Expected a field, constant or scores",
          )),
        }
      },
    }
  }
}

impl FieldComparatorSource for Arc<LongValuesComparatorSource> {
  type Comparator = LongComparator;

  fn new_comparator(
    &self,
    field_name: &str,
    num_hits: usize,
    _pruning: Pruning,
    reversed: bool,
  ) -> Result<Self::Comparator> {
    let mut comparator = LongComparator::new(
      field_name,
      num_hits,
      Some(self.missing_value),
      reversed,
      Pruning::None,
    );
    comparator.source = Some(Arc::clone(self));
    Ok(comparator)
  }
}

impl Display for LongValuesComparatorSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    Display::fmt(&self.producer, f)
  }
}
