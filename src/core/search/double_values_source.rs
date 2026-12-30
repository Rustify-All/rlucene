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
use crate::core::document::feature_double_values_source::{
  FeatureDoubleValues, FeatureDoubleValuesSource,
};
use crate::core::index::doc_values::{DocValues, Numeric, NumericDocValuesWithEmpty};
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::terms::TermsPosting;
use crate::core::index::vector_encoding::VectorEncoding;
use crate::core::search::byte_vector_similarity_values_source::ByteVectorSimilarityValuesSource;
use crate::core::search::comparators::double_comparator::{DoubleComparator, DoubleLeafComparator};
use crate::core::search::double_values::{DoubleValues, EmptyDoubleValues};
use crate::core::search::explanation::Explanation;
use crate::core::search::field_comparator::FieldComparatorEnum;
use crate::core::search::field_comparator_source::{
  FieldComparatorSource, FieldComparatorSourceEnum,
};
use crate::core::search::float_vector_similarity_values_source::FloatVectorSimilarityValuesSource;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_field_comparator::LeafFieldComparatorEnum;
use crate::core::search::long_values::LongValues;
use crate::core::search::long_values_source::{
  ConstantLongValuesSource, DoubleLongValuesSource, FieldValuesSource as LongFieldValuesSource,
  LongValuesSortField, LongValuesSource,
};
use crate::core::search::pruning::Pruning;
use crate::core::search::query::{Query, QueryBase, QueryWeight, QueryWeightSsScorer};
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort_field::{
  IndexSorterEnumSorter, MissingValueEnum, SortField, SortFiledBase,
};
use crate::core::search::sort_field_enum::SortFieldEnum;
use crate::core::search::weight::Weight;
use crate::core::store::DataOutput;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::IdentityArc;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::numeric_utils::NumericUtils;
use crate::impl_from_for_enum;
use crate::queries::function::function_score_query::{
  MultiplicativeBoostValuesSource, QueryBoostValues, QueryBoostValuesSource,
};
use crate::queries::function::function_values::LeafFunctionValues;
use crate::queries::function::index_reader_functions::{
  IndexReaderDoubleValuesSource, NoCacheConstantDoubleValuesSource,
  NoCacheConstantLongValuesSource, SumTotalTermFreqValuesSource, TermFreqDoubleValues,
  TermFreqDoubleValuesSource,
};
use crate::queries::function::value_source::{
  ValueSourceEnum, WrappedDoubleValues, WrappedDoubleValuesSource,
};
use std::any::Any;
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Base trait for producing [`DoubleValues`].
///
/// To obtain [`DoubleValues`] for a leaf reader, call
/// [`DoubleValuesSource::rewrite`] against the top-level searcher, and then
/// call [`DoubleValuesSource::get_values`] on the resulting
/// [`DoubleValuesSource`].
///
/// Use [`from_double_field`], [`from_float_field`], [`from_long_field`], or
/// [`from_int_field`] for [`NumericDocValues`] fields with the corresponding
/// encoding. Use [`from_field`] for a custom long-to-double decoder.
///
/// Use [`SCORES`] to select the wrapped query's current score. Pass the
/// values from [`from_scorer`] to [`DoubleValues::double_value`] when reading it.
pub trait DoubleValuesSource: Clone + Display {
  type Values<LR: LeafReader>: DoubleValues;

  /// Returns a [`DoubleValues`] instance for the passed-in
  /// [`LeafReaderContext`] and scores.
  ///
  /// If scores are not needed to calculate the values (i.e.,
  /// [`DoubleValuesSource::needs_scores`] returns `false`), callers may safely
  /// pass `None` for the `scores` parameter. The source may borrow scores during
  /// construction. Values that need the current score borrow it again when read.
  fn get_values<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
    scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>>;

  /// Return `true` if document scores are needed to calculate values.
  fn needs_scores(&self) -> bool;

  /// Explains the value at leaf-relative `doc_id` in `ctx`. The default implementation
  /// uses the numeric value in `score_explanation` as a constant input score. It
  /// returns a non-match if this source has no value for the document.
  fn explain<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
    doc_id: i32,
    score_explanation: Explanation,
  ) -> Result<Explanation> {
    let score = score_explanation
      .get_value()
      .to_f64()
      .ok_or_else(|| LuceneError::illegal_state("Expected a numeric score"))?;
    let mut scores = constant(score).get_values(ctx, None)?;
    let mut values = self.get_values(ctx, Some(&mut scores))?;
    if values.advance_exact(doc_id)? {
      Ok(Explanation::match_no_details(
        values.double_value(Some(&mut scores))?,
        self.to_string(),
      ))
    } else {
      Ok(Explanation::no_match_no_details(self.to_string()))
    }
  }

  /// The source specialized for a particular [`IndexSearcher`].
  type Rewritten: DoubleValuesSource;

  /// Rewrites this source for the given [`IndexSearcher`].
  ///
  /// Implementations can expect one call per weight. Sources independent
  /// of the index reader can return a copy of themselves.
  ///
  /// Queries should call this during [`QueryBase::create_weight`]. Calling it
  /// during [`QueryBase::rewrite`] can keep an index reader alive with the query.
  ///
  /// For the same reason, sources that retain the searcher should put that
  /// state in a new value returned by this method.
  fn rewrite<IRC: IndexReaderContext, SIM>(
    &self,
    reader: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Rewritten>
  where
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync;

  /// Create a sort field based on the value of this producer.
  ///
  /// # Parameters
  /// - `reverse`: `true` if the sort should be decreasing.
  fn get_sort_field(&self, reverse: bool) -> Result<SortFieldEnum>
  where
    Self: Into<DoubleValuesSourceEnum>,
  {
    DoubleValuesSortField::new(self.clone().into(), reverse).map(Into::into)
  }

  /// Converts this source to a long values source by casting its `f64` values to `i64`.
  fn to_long_values_source(self) -> LongDoubleValuesSource<Self> {
    LongDoubleValuesSource { inner: self }
  }

  /// Encodes values with [`NumericUtils::double_to_sortable_long`]. Rewriting this
  /// adapter yields the ordinary `f64` to `i64` cast, as in Lucene 10.1.
  fn to_sortable_long_double_values_source(self) -> SortableLongDoubleValuesSource<Self> {
    SortableLongDoubleValuesSource { inner: self }
  }
}

impl<T: DoubleValuesSource> DoubleValuesSource for Box<T> {
  type Values<LR: LeafReader> = T::Values<LR>;

  fn get_values<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
    scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>> {
    self.as_ref().get_values(ctx, scores)
  }

  fn needs_scores(&self) -> bool {
    self.as_ref().needs_scores()
  }

  fn explain<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
    doc_id: i32,
    score_explanation: Explanation,
  ) -> Result<Explanation> {
    self.as_ref().explain(ctx, doc_id, score_explanation)
  }

  type Rewritten = T::Rewritten;

  fn rewrite<IRC: IndexReaderContext, SIM>(
    &self,
    reader: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Rewritten>
  where
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.as_ref().rewrite(reader)
  }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SortableLongDoubleValuesSource<S> {
  pub(crate) inner: S,
}

impl<S: DoubleValuesSource> LongValuesSource for SortableLongDoubleValuesSource<S> {
  type Values<LR: LeafReader> = SortableLongDoubleValues<S::Values<LR>>;

  fn get_values<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
    scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>> {
    let values = self.inner.get_values(ctx, scores)?;
    Ok(SortableLongDoubleValues { values })
  }

  fn needs_scores(&self) -> bool {
    self.inner.needs_scores()
  }

  type Rewritten = LongDoubleValuesSource<S::Rewritten>;

  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Rewritten>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    // Lucene 10.1.0 rewrites sortableLong to the ordinary long cast.
    Ok(self.inner.rewrite(searcher)?.to_long_values_source())
  }
}

pub struct SortableLongDoubleValues<D> {
  pub(crate) values: D,
}

impl<D: DoubleValues> LongValues for SortableLongDoubleValues<D> {
  #[inline]
  fn long_value(&mut self, scores: Option<&mut dyn DoubleValues>) -> Result<i64> {
    Ok(NumericUtils::double_to_sortable_long(
      self.values.double_value(scores)?,
    ))
  }

  #[inline]
  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    self.values.advance_exact(doc)
  }
}

impl<S: Display> Display for SortableLongDoubleValuesSource<S> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "sortableLong({})", self.inner)
  }
}

impl<IRC: IndexReaderContext, S> SegmentCacheable<IRC> for SortableLongDoubleValuesSource<S> {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LongDoubleValuesSource<S> {
  pub(crate) inner: S,
}

impl<S: DoubleValuesSource> LongValuesSource for LongDoubleValuesSource<S> {
  type Values<LR: LeafReader> = LongDoubleValues<S::Values<LR>>;

  fn get_values<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
    scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>> {
    let values = self.inner.get_values(ctx, scores)?;
    Ok(LongDoubleValues { values })
  }

  fn needs_scores(&self) -> bool {
    self.inner.needs_scores()
  }

  type Rewritten = LongDoubleValuesSource<S::Rewritten>;

  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Rewritten>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(self.inner.rewrite(searcher)?.to_long_values_source())
  }
}

pub struct LongDoubleValues<D> {
  pub(crate) values: D,
}

impl<D: DoubleValues> LongValues for LongDoubleValues<D> {
  #[inline]
  fn long_value(&mut self, scores: Option<&mut dyn DoubleValues>) -> Result<i64> {
    Ok(self.values.double_value(scores)? as i64)
  }

  #[inline]
  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    self.values.advance_exact(doc)
  }
}

impl<IRC: IndexReaderContext, S: SegmentCacheable<IRC>> SegmentCacheable<IRC>
  for LongDoubleValuesSource<S>
{
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    self.inner.is_cacheable(ctx)
  }
}

impl<S: Display> Display for LongDoubleValuesSource<S> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "long({})", self.inner)
  }
}

// The enum also covers query-backed sources, whose rewritten values need
// the searcher when opening a leaf.
macro_rules! impl_long_source {
  ($source:ident, $cursor:ident) => {
    impl $source<DoubleValuesSourceEnum> {
      pub fn get_values<LR: LeafReader + 'static>(
        &self,
        ctx: &LeafReaderContext<LR>,
        scores: Option<&mut dyn DoubleValues>,
      ) -> Result<$cursor<Box<dyn DoubleValues>>> {
        let values = self.inner.get_values(ctx, scores)?;
        Ok($cursor { values })
      }

      pub fn needs_scores(&self) -> bool {
        self.inner.needs_scores()
      }

      pub fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
        &self,
        searcher: &IndexSearcher<IRC, SIM>,
      ) -> Result<LongDoubleValuesSource<RewrittenDoubleValuesSource<IRC, SIM>>>
      where
        IndexSearcher<IRC, SIM>: Sync,
      {
        Ok(LongDoubleValuesSource {
          inner: self.inner.rewrite(searcher)?,
        })
      }

      pub fn get_sort_field(&self, reverse: bool) -> Result<SortFieldEnum> {
        LongValuesSortField::new(self.clone().into(), reverse).map(Into::into)
      }
    }
  };
}

impl_long_source!(SortableLongDoubleValuesSource, SortableLongDoubleValues);
impl_long_source!(LongDoubleValuesSource, LongDoubleValues);

impl<IRC: IndexReaderContext + 'static, SIM: Similarity>
  LongDoubleValuesSource<RewrittenDoubleValuesSource<IRC, SIM>>
{
  pub fn get_values(
    &self,
    ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<LongDoubleValues<Box<dyn DoubleValues>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let values = self.inner.get_values(ctx, searcher)?.into();
    Ok(LongDoubleValues { values })
  }
}

/// Built-in sources for queries that take a [`DoubleValuesSource`]. Resolve the
/// source once per leaf so consumers can select the concrete cursor before scoring.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum DoubleValuesSourceEnum<Q = QueryDoubleValuesSource> {
  DoubleField(DoubleFieldDoubleValuesSource),
  FloatField(FloatFieldDoubleValuesSource),
  LongField(LongFieldDoubleValuesSource),
  CustomField(FieldValuesSource<LongToDoubleFunction>),
  DoubleLongField(DoubleLongValuesSource<LongFieldValuesSource>),
  DoubleLongConstant(DoubleLongValuesSource<ConstantLongValuesSource>),
  IndexReader(IndexReaderDoubleValuesSource),
  NoCacheConstant(NoCacheConstantDoubleValuesSource),
  TermFreq(TermFreqDoubleValuesSource),
  Feature(FeatureDoubleValuesSource),
  DoubleLongSumTotalTermFreq(DoubleLongValuesSource<SumTotalTermFreqValuesSource>),
  DoubleLongNoCacheConstant(DoubleLongValuesSource<NoCacheConstantLongValuesSource>),
  Constant(ConstantValuesSource),
  Scores,
  Wrapped(Arc<WrappedDoubleValuesSource>),
  Query(Q),
  MultiplicativeBoost(MultiplicativeBoostValuesSource<Q>),
  // Only FunctionScoreQuery::boost_by_query constructs this source.
  #[doc(hidden)]
  QueryBoost(QueryBoostValuesSource<Q>),
}

/// Rewriting replaces each query source with its weight for this searcher.
pub(crate) type RewrittenDoubleValuesSource<IRC, SIM> =
  DoubleValuesSourceEnum<WeightDoubleValuesSource<IRC, SIM>>;

impl DoubleValuesSourceEnum {
  /// Creates a sort field for this source, in descending order if reverse is true.
  pub fn get_sort_field(&self, reverse: bool) -> Result<SortFieldEnum> {
    DoubleValuesSortField::new(self.clone(), reverse).map(Into::into)
  }

  pub fn to_long_values_source(self) -> LongDoubleValuesSource<Self> {
    LongDoubleValuesSource { inner: self }
  }

  pub fn to_sortable_long_double_values_source(self) -> SortableLongDoubleValuesSource<Self> {
    SortableLongDoubleValuesSource { inner: self }
  }

  /// Returns whether computing values requires the wrapped query's scores.
  pub fn needs_scores(&self) -> bool {
    match self {
      Self::DoubleField(_)
      | Self::FloatField(_)
      | Self::LongField(_)
      | Self::CustomField(_)
      | Self::IndexReader(_)
      | Self::NoCacheConstant(_)
      | Self::TermFreq(_)
      | Self::Feature(_)
      | Self::DoubleLongSumTotalTermFreq(_)
      | Self::DoubleLongNoCacheConstant(_)
      | Self::Constant(_)
      | Self::Query(_) => false,
      Self::DoubleLongField(source) => source.needs_scores(),
      Self::DoubleLongConstant(source) => source.needs_scores(),
      Self::Scores => true,
      Self::Wrapped(source) => source.needs_scores(),
      Self::MultiplicativeBoost(source) => source.needs_scores(),
      Self::QueryBoost(source) => source.needs_scores(),
    }
  }

  /// Returns the source specialized for the given searcher.
  pub(crate) fn rewrite<IRC, SIM>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<RewrittenDoubleValuesSource<IRC, SIM>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::DoubleField(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::DoubleField),
      Self::FloatField(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::FloatField),
      Self::LongField(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::LongField),
      Self::CustomField(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::CustomField),
      Self::DoubleLongField(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::DoubleLongField),
      Self::DoubleLongConstant(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::DoubleLongConstant),
      Self::IndexReader(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::NoCacheConstant),
      Self::NoCacheConstant(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::NoCacheConstant),
      Self::TermFreq(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::TermFreq),
      Self::Feature(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::Feature),
      Self::DoubleLongSumTotalTermFreq(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::DoubleLongNoCacheConstant),
      Self::DoubleLongNoCacheConstant(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::DoubleLongNoCacheConstant),
      Self::Constant(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::Constant),
      Self::Scores => Ok(RewrittenDoubleValuesSource::Scores),
      Self::Wrapped(source) => Ok(RewrittenDoubleValuesSource::Wrapped(Arc::clone(source))),
      Self::Query(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::Query),
      Self::MultiplicativeBoost(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::MultiplicativeBoost),
      Self::QueryBoost(source) => source
        .rewrite(searcher)
        .map(RewrittenDoubleValuesSource::QueryBoost),
    }
  }
}

impl_from_for_enum!(
  DoubleValuesSourceEnum,
  DoubleFieldDoubleValuesSource => DoubleField,
  FloatFieldDoubleValuesSource => FloatField,
  LongFieldDoubleValuesSource => LongField,
  FieldValuesSource<LongToDoubleFunction> => CustomField,
  DoubleLongValuesSource<LongFieldValuesSource> => DoubleLongField,
  DoubleLongValuesSource<ConstantLongValuesSource> => DoubleLongConstant,
  IndexReaderDoubleValuesSource => IndexReader,
  NoCacheConstantDoubleValuesSource => NoCacheConstant,
  TermFreqDoubleValuesSource => TermFreq,
  FeatureDoubleValuesSource => Feature,
  DoubleLongValuesSource<SumTotalTermFreqValuesSource> => DoubleLongSumTotalTermFreq,
  DoubleLongValuesSource<NoCacheConstantLongValuesSource> => DoubleLongNoCacheConstant,
  ConstantValuesSource => Constant,
  QueryDoubleValuesSource => Query,
);

impl<S: Into<ValueSourceEnum>> From<WrappedDoubleValuesSource<S>> for DoubleValuesSourceEnum {
  fn from(source: WrappedDoubleValuesSource<S>) -> Self {
    Self::Wrapped(Arc::new(WrappedDoubleValuesSource {
      inner: source.inner.into(),
    }))
  }
}

impl<F: Fn(i64) -> f64 + Send + Sync + 'static> From<FieldValuesSource<LongToDoubleFunction<F>>>
  for DoubleValuesSourceEnum
{
  fn from(source: FieldValuesSource<LongToDoubleFunction<F>>) -> Self {
    let decoder: LongToDoubleFunction = IdentityArc::new(source.decoder.object);
    Self::CustomField(FieldValuesSource::new(source.field, decoder))
  }
}

impl<Q: Display> Display for DoubleValuesSourceEnum<Q> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::DoubleField(source) => Display::fmt(source, f),
      Self::FloatField(source) => Display::fmt(source, f),
      Self::LongField(source) => Display::fmt(source, f),
      Self::CustomField(source) => Display::fmt(source, f),
      Self::DoubleLongField(source) => Display::fmt(source, f),
      Self::DoubleLongConstant(source) => Display::fmt(source, f),
      Self::IndexReader(source) => Display::fmt(source, f),
      Self::NoCacheConstant(source) => Display::fmt(source, f),
      Self::TermFreq(source) => Display::fmt(source, f),
      Self::Feature(source) => Display::fmt(source, f),
      Self::DoubleLongSumTotalTermFreq(source) => Display::fmt(source, f),
      Self::DoubleLongNoCacheConstant(source) => Display::fmt(source, f),
      Self::Constant(source) => Display::fmt(source, f),
      Self::Scores => f.write_str("scores"),
      Self::Wrapped(source) => Display::fmt(source, f),
      Self::Query(source) => Display::fmt(source, f),
      Self::MultiplicativeBoost(source) => Display::fmt(source, f),
      Self::QueryBoost(source) => Display::fmt(source, f),
    }
  }
}

impl<IRC: IndexReaderContext, Q: SegmentCacheable<IRC>> SegmentCacheable<IRC>
  for DoubleValuesSourceEnum<Q>
{
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    match self {
      Self::DoubleField(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::FloatField(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::LongField(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::CustomField(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::DoubleLongField(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::DoubleLongConstant(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::IndexReader(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::NoCacheConstant(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::TermFreq(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::Feature(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::DoubleLongSumTotalTermFreq(source) => {
        SegmentCacheable::<IRC>::is_cacheable(source, ctx)
      },
      Self::DoubleLongNoCacheConstant(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::Constant(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::Scores => Ok(false),
      Self::Wrapped(source) => SegmentCacheable::<IRC>::is_cacheable(source.as_ref(), ctx),
      Self::Query(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::MultiplicativeBoost(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
      Self::QueryBoost(source) => SegmentCacheable::<IRC>::is_cacheable(source, ctx),
    }
  }
}

/// The concrete values selected for a leaf. Consumed before scoring starts.
pub(crate) enum LeafDoubleValues<LR: LeafReader, S> {
  DoubleField(FieldDoubleValues<LR::NumericDocValues, DoubleBitsDecoder>),
  FloatField(FieldDoubleValues<LR::NumericDocValues, FloatBitsDecoder>),
  LongField(FieldDoubleValues<LR::NumericDocValues, LongToDoubleDecoder>),
  CustomField(FieldDoubleValues<LR::NumericDocValues, LongToDoubleFunction>),
  TermFreq(TermFreqDoubleValues<TermsPosting<LR::Terms>>),
  Feature(FeatureDoubleValues<TermsPosting<LR::Terms>>),
  Constant(ConstantDoubleValues),
  Scores(ScoresDoubleValues),
  Wrapped(WrappedDoubleValues<LeafFunctionValues<LR>>),
  Query(QueryDoubleValues<S>),
  TwoPhaseQuery(TwoPhaseQueryDoubleValues<S>),
  Empty(EmptyDoubleValues),
  QueryBoost(QueryBoostValues<QueryDoubleValues<S>>),
  TwoPhaseQueryBoost(QueryBoostValues<TwoPhaseQueryDoubleValues<S>>),
  EmptyQueryBoost(QueryBoostValues<EmptyDoubleValues>),
  MultiplicativeBoost(Box<Self>),
}

pub(crate) type LeafValues<IRC, SIM> =
  LeafDoubleValues<IRCLeafReader<IRC>, QueryWeightSsScorer<IRC, SIM>>;

// Select the concrete type once per leaf. The caller handles the sources
// that need the wrapped query's score.
macro_rules! dispatch_leaf_values {
  ($values:expr, |$v:ident| $body:expr, $($pattern:pat => $other:expr),+ $(,)?) => {
    match $values {
      LeafDoubleValues::DoubleField($v) => $body,
      LeafDoubleValues::FloatField($v) => $body,
      LeafDoubleValues::LongField($v) => $body,
      LeafDoubleValues::CustomField($v) => $body,
      LeafDoubleValues::TermFreq($v) => $body,
      LeafDoubleValues::Feature($v) => $body,
      LeafDoubleValues::Constant($v) => $body,
      LeafDoubleValues::Query($v) => $body,
      LeafDoubleValues::TwoPhaseQuery($v) => $body,
      LeafDoubleValues::Empty($v) => $body,
      LeafDoubleValues::QueryBoost($v) => $body,
      LeafDoubleValues::TwoPhaseQueryBoost($v) => $body,
      LeafDoubleValues::EmptyQueryBoost($v) => $body,
      $($pattern => $other,)+
    }
  };
}
pub(crate) use dispatch_leaf_values;

impl<Q> DoubleValuesSourceEnum<Q> {
  pub(crate) fn get_field_values<LR: LeafReader, S>(
    &self,
    ctx: &LeafReaderContext<LR>,
    scores: Option<&mut dyn DoubleValues>,
  ) -> Result<LeafDoubleValues<LR, S>> {
    use LeafDoubleValues as Values;
    Ok(match self {
      Self::DoubleField(source) => source
        .get_values(ctx, scores)?
        .into_present()
        .map_or(Values::Empty(EmptyDoubleValues), Values::DoubleField),
      Self::FloatField(source) => source
        .get_values(ctx, scores)?
        .into_present()
        .map_or(Values::Empty(EmptyDoubleValues), Values::FloatField),
      Self::LongField(source) => source
        .get_values(ctx, scores)?
        .into_present()
        .map_or(Values::Empty(EmptyDoubleValues), Values::LongField),
      Self::CustomField(source) => source
        .get_values(ctx, scores)?
        .into_present()
        .map_or(Values::Empty(EmptyDoubleValues), Values::CustomField),
      Self::DoubleLongField(source) => source
        .get_values(ctx, scores)?
        .into_present()
        .map_or(Values::Empty(EmptyDoubleValues), Values::LongField),
      Self::DoubleLongConstant(source) => Values::Constant(source.get_values(ctx, scores)?.into()),
      Self::IndexReader(source) => Values::Constant(source.get_values(ctx, scores)?),
      Self::NoCacheConstant(source) => Values::Constant(source.get_values(ctx, scores)?),
      Self::TermFreq(source) => source
        .get_values(ctx, scores)?
        .map_or(Values::Empty(EmptyDoubleValues), Values::TermFreq),
      Self::Feature(source) => source
        .get_values(ctx, scores)?
        .map_or(Values::Empty(EmptyDoubleValues), Values::Feature),
      Self::DoubleLongSumTotalTermFreq(source) => {
        Values::Constant(source.get_values(ctx, scores)?.into())
      },
      Self::DoubleLongNoCacheConstant(source) => {
        Values::Constant(source.get_values(ctx, scores)?.into())
      },
      Self::Constant(source) => Values::Constant(source.get_values(ctx, scores)?),
      Self::Scores => Values::Scores(ScoresDoubleValues),
      _ => {
        return Err(LuceneError::illegal_state(
          "Query and function values require a rewritten source and its searcher",
        ));
      },
    })
  }
}

impl DoubleValuesSourceEnum {
  fn get_values<LR: LeafReader + 'static>(
    &self,
    ctx: &LeafReaderContext<LR>,
    scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Box<dyn DoubleValues>> {
    use LeafDoubleValues as Values;
    Ok(match self.get_field_values::<_, ()>(ctx, scores)? {
      Values::DoubleField(values) => Box::new(values),
      Values::FloatField(values) => Box::new(values),
      Values::LongField(values) => Box::new(values),
      Values::CustomField(values) => Box::new(values),
      Values::TermFreq(values) => Box::new(values),
      Values::Feature(values) => Box::new(values),
      Values::Constant(values) => Box::new(values),
      Values::Scores(values) => Box::new(values),
      Values::Empty(values) => Box::new(values),
      _ => {
        return Err(LuceneError::illegal_state(
          "Expected a field, constant or scores",
        ));
      },
    })
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> RewrittenDoubleValuesSource<IRC, SIM> {
  pub(crate) fn get_values(
    &self,
    ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<LeafValues<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    use LeafDoubleValues as Values;
    Ok(match self {
      Self::Query(source) => match source.get_values(ctx, searcher)? {
        QueryDoubleValuesWithEmpty::Values(values) => Values::Query(values),
        QueryDoubleValuesWithEmpty::TwoPhase(values) => Values::TwoPhaseQuery(values),
        QueryDoubleValuesWithEmpty::Empty(values) => Values::Empty(values),
      },
      Self::MultiplicativeBoost(source) => source.get_values(ctx, searcher)?,
      Self::Wrapped(source) => Values::Wrapped(source.get_values(ctx, searcher)?),
      Self::QueryBoost(source) => source.get_values(ctx, searcher)?,
      _ => return self.get_field_values(ctx, None),
    })
  }

  pub(crate) fn explain(
    &self,
    ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc_id: i32,
    searcher: &IndexSearcher<IRC, SIM>,
    score_explanation: Explanation,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::DoubleField(source) => source.explain(ctx, doc_id, score_explanation),
      Self::FloatField(source) => source.explain(ctx, doc_id, score_explanation),
      Self::LongField(source) => source.explain(ctx, doc_id, score_explanation),
      Self::CustomField(source) => source.explain(ctx, doc_id, score_explanation),
      Self::DoubleLongField(source) => source.explain(ctx, doc_id, score_explanation),
      Self::DoubleLongConstant(source) => source.explain(ctx, doc_id, score_explanation),
      Self::IndexReader(source) => source.explain(ctx, doc_id, score_explanation),
      Self::NoCacheConstant(source) => source.explain(ctx, doc_id, score_explanation),
      Self::TermFreq(source) => source.explain(ctx, doc_id, score_explanation),
      Self::Feature(source) => source.explain(ctx, doc_id, score_explanation),
      Self::DoubleLongSumTotalTermFreq(source) => source.explain(ctx, doc_id, score_explanation),
      Self::DoubleLongNoCacheConstant(source) => source.explain(ctx, doc_id, score_explanation),
      Self::Constant(source) => source.explain(ctx, doc_id, score_explanation),
      Self::Scores => Ok(score_explanation),
      Self::Wrapped(source) => source.explain(ctx, doc_id, searcher, score_explanation),
      Self::Query(source) => source.explain(ctx, doc_id, searcher, score_explanation),
      Self::MultiplicativeBoost(source) => source.explain(ctx, doc_id, searcher, score_explanation),
      Self::QueryBoost(source) => source.explain(ctx, doc_id, searcher, score_explanation),
    }
  }
}

/// Returns similarities to the byte query vector for documents with a vector in this leaf.
///
/// An unknown field or a different vector encoding is an error. If the field is known
/// but there is no vector scorer, `None` acts like [`double_values::EMPTY`](crate::core::search::double_values::EMPTY)
/// and the caller can skip the leaf.
pub fn similarity_to_query_vector_u8<LR: LeafReader>(
  ctx: &LeafReaderContext<LR>,
  query_vector: &[u8],
  vector_field: &str,
) -> Result<Option<impl DoubleValues + use<LR>>> {
  let field_infos = ctx.reader().get_field_infos()?;
  let field_info = field_infos
    .field_info_by_name(vector_field)?
    .ok_or_else(|| LuceneError::illegal_argument(format!("Unknown field {vector_field}")))?;
  if *field_info.get_vector_encoding() != VectorEncoding::BYTE(1) {
    return Err(LuceneError::illegal_argument(format!(
      "Field {vector_field} does not have the expected vector encoding: {}",
      VectorEncoding::BYTE(1)
    )));
  }
  ByteVectorSimilarityValuesSource::new(query_vector, vector_field).get_values(ctx, None)
}

/// Returns similarities to the `f32` query vector for documents with a vector in this leaf.
///
/// An unknown field or a different vector encoding is an error. If the field is known
/// but there is no vector scorer, `None` acts like [`double_values::EMPTY`](crate::core::search::double_values::EMPTY)
/// and the caller can skip the leaf.
pub fn similarity_to_query_vector_f32<LR: LeafReader>(
  ctx: &LeafReaderContext<LR>,
  query_vector: &[f32],
  vector_field: &str,
) -> Result<Option<impl DoubleValues + use<LR>>> {
  let field_infos = ctx.reader().get_field_infos()?;
  let field_info = field_infos
    .field_info_by_name(vector_field)?
    .ok_or_else(|| LuceneError::illegal_argument(format!("Unknown field {vector_field}")))?;
  if *field_info.get_vector_encoding() != VectorEncoding::FLOAT32(4) {
    return Err(LuceneError::illegal_argument(format!(
      "Field {vector_field} does not have the expected vector encoding: {}",
      VectorEncoding::FLOAT32(4)
    )));
  }
  FloatVectorSimilarityValuesSource::new(query_vector, vector_field).get_values(ctx, None)
}

/// Creates a [`DoubleValuesSource`] that wraps a generic NumericDocValues field.
///
/// `field` must have numeric doc values. The decoder converts each stored
/// `i64` value to `f64`, for example `from_field("cents", |v| v as f64 / 100.0)`.
/// Queries and sorts share the decoder across leaves and require it to be
/// `Send + Sync + 'static`.
pub fn from_field<F, D>(field: F, decoder: D) -> FieldValuesSource<LongToDoubleFunction<D>>
where
  F: Into<String>,
  D: Fn(i64) -> f64,
{
  FieldValuesSource::new(field, LongToDoubleFunction::new(Arc::new(decoder)))
}

/// Creates a [`DoubleValuesSource`] that wraps a double-valued field.
pub fn from_double_field<F: Into<String>>(field: F) -> DoubleFieldDoubleValuesSource {
  FieldValuesSource::new(field, DoubleBitsDecoder)
}

/// Creates a [`DoubleValuesSource`] that wraps a float-valued field.
pub fn from_float_field<F: Into<String>>(field: F) -> FloatFieldDoubleValuesSource {
  FieldValuesSource::new(field, FloatBitsDecoder)
}

/// Creates a [`DoubleValuesSource`] that wraps a long-valued field.
pub fn from_long_field<F: Into<String>>(field: F) -> LongFieldDoubleValuesSource {
  FieldValuesSource::new(field, LongToDoubleDecoder)
}

/// Creates a [`DoubleValuesSource`] that wraps an int-valued field.
pub fn from_int_field<F: Into<String>>(field: F) -> LongFieldDoubleValuesSource {
  from_long_field(field)
}

/// A value source that exposes the current document's score.
///
/// Evaluating this source requires the wrapped query to provide scores.
pub const SCORES: DoubleValuesSourceEnum = DoubleValuesSourceEnum::Scores;

#[doc(hidden)]
pub struct ScoresDoubleValues;

impl DoubleValues for ScoresDoubleValues {
  #[inline]
  fn double_value(&mut self, scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    let scores = scores.ok_or_else(|| LuceneError::illegal_state("SCORES requires scores"))?;
    scores.double_value(None)
  }

  fn advance_exact(&mut self, _doc: i32) -> Result<bool> {
    Ok(true)
  }
}

/// Creates a [`DoubleValuesSource`] that always returns a constant value.
pub fn constant(value: f64) -> ConstantValuesSource {
  ConstantValuesSource { value }
}

/// Converts a stored NumericDocValues value to a double.
pub trait FieldValueDecoder: Clone {
  fn decode(&self, raw: i64) -> f64;
}

/// The decoder supplied to [`from_field`]. Clones retain the same function
/// identity when a query or sort erases its concrete type.
pub type LongToDoubleFunction<F = dyn Fn(i64) -> f64 + Send + Sync> = IdentityArc<F>;

impl<F: Fn(i64) -> f64 + ?Sized> FieldValueDecoder for LongToDoubleFunction<F> {
  #[inline]
  fn decode(&self, raw: i64) -> f64 {
    (self.object)(raw)
  }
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

impl DoubleValuesSource for ConstantValuesSource {
  type Values<LR: LeafReader> = ConstantDoubleValues;
  type Rewritten = Self;

  fn rewrite<IRC: IndexReaderContext, SIM>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Rewritten>
  where
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(*self)
  }

  fn get_values<LR: LeafReader>(
    &self,
    _ctx: &LeafReaderContext<LR>,
    _scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>> {
    Ok(ConstantDoubleValues { value: self.value })
  }

  fn needs_scores(&self) -> bool {
    false
  }

  fn explain<LR: LeafReader>(
    &self,
    _ctx: &LeafReaderContext<LR>,
    _doc_id: i32,
    _score_explanation: Explanation,
  ) -> Result<Explanation> {
    Ok(Explanation::match_no_details(self.value, self.to_string()))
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
    // For magnitudes in [0.001, 10⁷), use the fractional digit count from
    // Rust’s short decimal representation to round at that precision.
    if (1e-3..1e7).contains(&value.abs()) {
      let decimal = format!("{value:?}");
      let precision = decimal
        .split_once('.')
        .map_or(1, |(_, fraction)| fraction.len());
      return write!(f, "constant({value:.precision$})");
    }
    // Outside this range, use scientific notation with at least one fractional digit.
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
  pub(crate) value: f64,
}

impl DoubleValues for ConstantDoubleValues {
  fn double_value(&mut self, _scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    Ok(self.value)
  }

  fn advance_exact(&mut self, _doc: i32) -> Result<bool> {
    Ok(true)
  }
}

/// Returns values that wrap the scores from a [`Scorable`].
///
/// The caller positions the scorer. Each call to [`DoubleValues::double_value`]
/// reads its current score. Use a score-caching scorer when separate consumers
/// repeatedly request the same score.
pub fn from_scorer<S: Scorable>(scorer: S) -> ScorerDoubleValues<S> {
  ScorerDoubleValues { scorer }
}

/// Reads the current score. `advance_exact` always returns `true` without
/// moving the scorer, so its caller must position the scorer first.
pub struct ScorerDoubleValues<S> {
  scorer: S,
}

impl<S: Scorable> DoubleValues for ScorerDoubleValues<S> {
  fn double_value(&mut self, _scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    self.scorer.score().map(f64::from)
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

impl<D> FieldValuesSource<D> {
  fn new<F: Into<String>>(field: F, decoder: D) -> Self {
    Self {
      field: field.into(),
      decoder,
    }
  }
}

impl<D> Display for FieldValuesSource<D> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "double({})", self.field)
  }
}

impl<D: FieldValueDecoder> DoubleValuesSource for FieldValuesSource<D> {
  type Values<LR: LeafReader> = FieldDoubleValues<Numeric<LR>, D>;

  fn get_values<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
    _scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>> {
    let values = DocValues::get_numeric(ctx.reader(), &self.field)?;
    Ok(FieldDoubleValues::new(values, self.decoder.clone()))
  }

  fn needs_scores(&self) -> bool {
    false
  }

  fn explain<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
    doc_id: i32,
    _score_explanation: Explanation,
  ) -> Result<Explanation> {
    let mut values = self.get_values(ctx, None)?;
    if values.advance_exact(doc_id)? {
      Ok(Explanation::match_no_details(
        values.double_value(None)?,
        self.to_string(),
      ))
    } else {
      Ok(Explanation::no_match_no_details(self.to_string()))
    }
  }

  type Rewritten = Self;

  fn rewrite<IRC: IndexReaderContext, SIM>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Rewritten>
  where
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(self.clone())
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

impl<N, D> FieldDoubleValues<N, D> {
  pub(crate) fn new(values: N, decoder: D) -> Self {
    Self { values, decoder }
  }
}

impl<N, D> FieldDoubleValues<NumericDocValuesWithEmpty<N>, D> {
  /// Selects the field-backed cursor before a scorer starts iterating documents.
  pub(crate) fn into_present(self) -> Option<FieldDoubleValues<N, D>> {
    match self.values {
      NumericDocValuesWithEmpty::A(values) => Some(FieldDoubleValues::new(values, self.decoder)),
      NumericDocValuesWithEmpty::B(_) => None,
    }
  }
}

impl<N: NumericDocValues, D: FieldValueDecoder> DoubleValues for FieldDoubleValues<N, D> {
  fn double_value(&mut self, _scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    let raw = self.values.long_value()?;
    Ok(self.decoder.decode(raw))
  }

  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    self.values.advance_exact(doc)
  }
}

/// Sorts documents by the values produced by a DoubleValuesSource.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct DoubleValuesSortField {
  pub(crate) base: SortField,
  producer: Arc<DoubleValuesSourceEnum>,
}

impl DoubleValuesSortField {
  fn new(producer: DoubleValuesSourceEnum, reverse: bool) -> Result<Self> {
    let producer = Arc::new(producer);
    let comparator = DoubleValuesComparatorSource::new(Arc::clone(&producer));
    let base = SortField::with_comparator_reverse(
      Some(producer.to_string()),
      Some(FieldComparatorSourceEnum::DoubleValues(IdentityArc::new(
        Arc::new(comparator),
      ))),
      reverse,
    )?;
    Ok(Self { base, producer })
  }

  fn comparator_source_mut(&mut self) -> Result<&mut DoubleValuesComparatorSource> {
    let Some(FieldComparatorSourceEnum::DoubleValues(source)) = &mut self.base.comparator_source
    else {
      return Err(LuceneError::illegal_state(
        "DoubleValuesSortField requires a DoubleValuesComparatorSource",
      ));
    };
    Ok(Arc::make_mut(&mut source.object))
  }
}

impl SortFiledBase for DoubleValuesSortField {
  fn set_missing_value<T: Into<MissingValueEnum>>(&mut self, missing_value: T) -> Result<()> {
    let missing_value = missing_value.into();
    let value = match missing_value {
      MissingValueEnum::Double(value) => value,
      MissingValueEnum::Float(value) => f64::from(value),
      MissingValueEnum::Long(value) => value as f64,
      MissingValueEnum::Int(value) => f64::from(value),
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
    // These sources return themselves from rewrite.
    if matches!(
      self.producer.as_ref(),
      DoubleValuesSourceEnum::DoubleField(_)
        | DoubleValuesSourceEnum::FloatField(_)
        | DoubleValuesSourceEnum::LongField(_)
        | DoubleValuesSourceEnum::CustomField(_)
        | DoubleValuesSourceEnum::TermFreq(_)
        | DoubleValuesSourceEnum::Feature(_)
        | DoubleValuesSourceEnum::NoCacheConstant(_)
        | DoubleValuesSourceEnum::Constant(_)
        | DoubleValuesSourceEnum::Scores
    ) {
      return Ok(None);
    }
    if let Some(FieldComparatorSourceEnum::DoubleValues(source)) = &self.base.comparator_source
      && source.object.rewritten.is_some()
    {
      return Ok(None);
    }
    let reverse = self.base.get_reverse();
    let mut rewritten = match self.producer.rewrite(searcher)? {
      RewrittenDoubleValuesSource::DoubleLongField(source) => Self::new(source.into(), reverse)?,
      RewrittenDoubleValuesSource::DoubleLongConstant(source) => Self::new(source.into(), reverse)?,
      RewrittenDoubleValuesSource::NoCacheConstant(source) => Self::new(source.into(), reverse)?,
      RewrittenDoubleValuesSource::DoubleLongNoCacheConstant(source) => {
        Self::new(source.into(), reverse)?
      },
      source => {
        let mut field = Self::new(self.producer.as_ref().clone(), reverse)?;
        field.comparator_source_mut()?.rewritten = Some(Arc::new(source));
        field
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

impl Display for DoubleValuesSortField {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "<{}>", self.base.get_field().ok_or(fmt::Error)?)?;
    if self.base.get_reverse() {
      f.write_str("!")?;
    }
    Ok(())
  }
}

/// The leaf owns its values and borrows the scorer on each read.
#[doc(hidden)]
pub struct DoubleValuesHolder<D> {
  pub(crate) values: D,
}

impl<D: DoubleValues> DoubleValues for DoubleValuesHolder<D> {
  #[inline]
  fn double_value(&mut self, scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    // Canonicalize NaNs when converting through the numeric doc values representation.
    let value = self.values.double_value(scores)?;
    Ok(f64::from_bits(BitUtil::double_to_long_bits(value) as u64))
  }

  #[inline]
  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    self.values.advance_exact(doc)
  }
}

#[derive(Clone)]
pub struct DoubleValuesComparatorSource {
  producer: Arc<DoubleValuesSourceEnum>,
  // A Sort is independent of the reader type. Recover the weight once per leaf
  // using the same searcher that rewrote the source.
  pub(crate) rewritten: Option<Arc<dyn Any + Send + Sync>>,
  missing_value: f64,
}

impl DoubleValuesComparatorSource {
  fn new(producer: Arc<DoubleValuesSourceEnum>) -> Self {
    Self {
      producer,
      rewritten: None,
      missing_value: 0.0,
    }
  }

  fn set_missing_value(&mut self, missing_value: f64) {
    self.missing_value = missing_value;
  }

  pub(crate) fn get_leaf_comparator<LR: LeafReader>(
    &self,
    comparator: &mut DoubleComparator,
    context: &LeafReaderContext<LR>,
  ) -> Result<LeafFieldComparatorEnum<LR>> {
    use LeafDoubleValues as Values;
    use LeafFieldComparatorEnum as Leaf;
    match self.producer.get_field_values::<_, ()>(context, None)? {
      Values::DoubleField(values) => {
        DoubleLeafComparator::from_source(comparator, context, values).map(Leaf::DoubleField)
      },
      Values::FloatField(values) => {
        DoubleLeafComparator::from_source(comparator, context, values).map(Leaf::FloatField)
      },
      Values::LongField(values) => {
        DoubleLeafComparator::from_source(comparator, context, values).map(Leaf::LongField)
      },
      Values::CustomField(values) => {
        DoubleLeafComparator::from_source(comparator, context, values).map(Leaf::CustomField)
      },
      Values::TermFreq(values) => {
        DoubleLeafComparator::from_source(comparator, context, values).map(Leaf::TermFreq)
      },
      Values::Feature(values) => {
        DoubleLeafComparator::from_source(comparator, context, values).map(Leaf::Feature)
      },
      Values::Constant(values) => {
        DoubleLeafComparator::from_source(comparator, context, values).map(Leaf::Constant)
      },
      Values::Scores(values) => {
        DoubleLeafComparator::from_source(comparator, context, values).map(Leaf::Scores)
      },
      Values::Empty(values) => {
        DoubleLeafComparator::from_source(comparator, context, values).map(Leaf::EmptyDouble)
      },
      _ => Err(LuceneError::illegal_state(
        "Expected a field, constant or scores",
      )),
    }
  }
}

pub(crate) fn get_query_values<IRC: IndexReaderContext, SIM: Similarity>(
  rewritten: &Option<Arc<dyn Any + Send + Sync>>,
  context: &LeafReaderContext<IRCLeafReader<IRC>>,
  searcher: &IndexSearcher<IRC, SIM>,
) -> Result<Option<Box<dyn DoubleValues>>>
where
  IndexSearcher<IRC, SIM>: Sync,
{
  let Some(source) = rewritten else {
    return Ok(None);
  };
  let source = source
    .downcast_ref::<RewrittenDoubleValuesSource<IRC, SIM>>()
    .ok_or_else(|| {
      LuceneError::illegal_state("Sort was rewritten for a different searcher type")
    })?;
  Ok(Some(source.get_values(context, searcher)?.into()))
}

impl FieldComparatorSource for Arc<DoubleValuesComparatorSource> {
  type Comparator = DoubleComparator;

  fn new_comparator(
    &self,
    field_name: &str,
    num_hits: usize,
    _pruning: Pruning,
    reversed: bool,
  ) -> Result<Self::Comparator> {
    let mut comparator = DoubleComparator::new(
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

impl Display for DoubleValuesComparatorSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    Display::fmt(&self.producer, f)
  }
}

/// Creates a value source that returns scores from a query.
pub fn from_query(query: Query) -> QueryDoubleValuesSource {
  QueryDoubleValuesSource {
    query: Box::new(query),
  }
}

/// A query whose scores can be used as values after rewriting against a searcher.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct QueryDoubleValuesSource {
  query: Box<Query>,
}

impl QueryDoubleValuesSource {
  /// Creates a sort field for this source, in descending order if reverse is true.
  pub fn get_sort_field(&self, reverse: bool) -> Result<SortFieldEnum> {
    DoubleValuesSortField::new(self.clone().into(), reverse).map(Into::into)
  }

  pub fn to_long_values_source(self) -> LongDoubleValuesSource<DoubleValuesSourceEnum> {
    DoubleValuesSourceEnum::from(self).to_long_values_source()
  }

  pub fn to_sortable_long_double_values_source(
    self,
  ) -> SortableLongDoubleValuesSource<DoubleValuesSourceEnum> {
    DoubleValuesSourceEnum::from(self).to_sortable_long_double_values_source()
  }

  /// Rewrites the query and creates a weight that supplies its scores.
  pub fn rewrite<IRC, SIM>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<WeightDoubleValuesSource<IRC, SIM>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let query = searcher.rewrite(self.query.as_ref().clone())?;
    let weight = query.create_weight(searcher, &ScoreMode::Complete, 1.0)?;
    Ok(WeightDoubleValuesSource { weight })
  }
}

impl Display for QueryDoubleValuesSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let query = self.query.to_string("").map_err(|_| fmt::Error)?;
    write!(f, "score({query})")
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for QueryDoubleValuesSource {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}

/// A rewritten query source that asks its weight for an optional scorer per leaf.
pub struct WeightDoubleValuesSource<IRC: IndexReaderContext + 'static, SIM: Similarity> {
  weight: QueryWeight<IRC, SIM>,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> WeightDoubleValuesSource<IRC, SIM> {
  /// Returns the scores for a leaf, or empty values if its weight has no scorer.
  pub fn get_values(
    &self,
    ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<QueryDoubleValuesWithEmpty<QueryWeightSsScorer<IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let Some(scorer) = self.weight.scorer(ctx, searcher)? else {
      return Ok(QueryDoubleValuesWithEmpty::Empty(EmptyDoubleValues));
    };
    Ok(match scorer.has_two_phase_iterator() {
      TwoPhaseState::No => QueryDoubleValuesWithEmpty::Values(QueryDoubleValues { scorer }),
      TwoPhaseState::Yes => QueryDoubleValuesWithEmpty::TwoPhase(TwoPhaseQueryDoubleValues {
        scorer,
        two_phase_match: None,
      }),
    })
  }

  /// Explains the wrapped query's score for the given document.
  pub fn explain(
    &self,
    ctx: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc_id: i32,
    searcher: &IndexSearcher<IRC, SIM>,
    _score_explanation: Explanation,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.weight.explain(ctx, doc_id, searcher)
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Display
  for WeightDoubleValuesSource<IRC, SIM>
{
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let query = self
      .weight
      .get_query()
      .to_string("")
      .map_err(|_| fmt::Error)?;
    write!(f, "score({query})")
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> SegmentCacheable<IRC>
  for WeightDoubleValuesSource<IRC, SIM>
{
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}

/// A query's values, including leaves where the weight has no scorer.
pub enum QueryDoubleValuesWithEmpty<S> {
  Values(QueryDoubleValues<S>),
  TwoPhase(TwoPhaseQueryDoubleValues<S>),
  Empty(EmptyDoubleValues),
}

impl<S: Scorer> DoubleValues for QueryDoubleValuesWithEmpty<S> {
  fn double_value(&mut self, scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    match self {
      Self::Values(values) => values.double_value(scores),
      Self::TwoPhase(values) => values.double_value(scores),
      Self::Empty(values) => values.double_value(scores),
    }
  }

  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    match self {
      Self::Values(values) => values.advance_exact(doc),
      Self::TwoPhase(values) => values.advance_exact(doc),
      Self::Empty(values) => values.advance_exact(doc),
    }
  }
}

/// Values from a query whose iterator only visits matching documents.
pub struct QueryDoubleValues<S> {
  scorer: S,
}

impl<S: Scorer> DoubleValues for QueryDoubleValues<S> {
  fn double_value(&mut self, _scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    self.scorer.score().map(f64::from)
  }

  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    let mut current = self.scorer.doc_id();
    if current < doc {
      current = self.scorer.advance(doc)?;
    }
    Ok(current == doc)
  }
}

/// Values from a query that must verify its approximation before scoring.
pub struct TwoPhaseQueryDoubleValues<S> {
  scorer: S,
  // Cache the confirmation for repeated advance_exact calls on this candidate.
  two_phase_match: Option<bool>,
}

impl<S: Scorer> DoubleValues for TwoPhaseQueryDoubleValues<S> {
  fn double_value(&mut self, _scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    self.scorer.score().map(f64::from)
  }

  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    let mut current = self.scorer.approx_doc_id();
    if current < doc {
      current = self.scorer.approx_advance(doc)?;
      self.two_phase_match = None;
    }
    if current != doc {
      return Ok(false);
    }
    // Reuse the two-phase decision until the approximation advances.
    if let Some(matched) = self.two_phase_match {
      return Ok(matched);
    }
    let matched = self.scorer.matches()?;
    self.two_phase_match = Some(matched);
    Ok(matched)
  }
}
