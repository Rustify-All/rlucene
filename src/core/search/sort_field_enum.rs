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
use crate::core::document::feature_sort_field::FeatureSortField;
use crate::core::document::lat_lon_point_sort_field::LatLonPointSortField;
use crate::core::document::xy_point_sort_field::XYPointSortField;
use crate::core::index::doc_values::SortedSet;
use crate::core::index::index_sorter::ComparableProvidersVisitor;
use crate::core::index::index_sorter::{
  CPEnumType1, CPEnumType2, ComparableProvider, DocComparatorImpl, IndexSorter,
  StringComparableProvider, StringSorter,
};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::ordinal_map::OrdinalMap;
use crate::core::search::double_values_source::DoubleValuesSortField;
use crate::core::search::field_comparator::FieldComparatorEnum;
use crate::core::search::long_values_source::LongValuesSortField;
use crate::core::search::pruning::Pruning;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort_field::{
  IndexSorterEnumSorter, MissingValueEnum, NPImpl1, SProviderImpl2, SortField, SortFieldType,
  SortFiledBase,
};
use crate::core::search::sorted_numeric_sort_field::{
  IndexSorterNumeric, NPImpl2, SortedNumericSortField,
};
use crate::core::search::sorted_set_selector::SortedDocValuesWrap;
use crate::core::search::sorted_set_sort_field::{SProviderImpl1, SortedSetSortField};
use crate::core::store::DataOutput;
use crate::core::util::error::lucene_error::Result;
use crate::impl_from_for_enum;
use crate::join::ToParentBlockJoinSortField;
use crate::queries::function::value_source::ValueSourceSortField;
use crate::spatial3d::geo_3d_point_outside_sort_field::Geo3DPointOutsideSortField;
use crate::spatial3d::geo_3d_point_sort_field::Geo3DPointSortField;
use std::fmt;
use std::fmt::Display;
use std::hash::Hash;

/// A sort criterion. Delegates comparison and rewriting to the concrete
/// field, including distance, function and block-join sorts.
#[derive(Clone, PartialEq, Eq)]
pub enum SortFieldEnum {
  SortedNumeric(SortedNumericSortField),
  SortedSet(SortedSetSortField),
  ToParentBlockJoin(ToParentBlockJoinSortField),
  Sorter(SortField),
  XYPoint(XYPointSortField),
  Feature(FeatureSortField),
  LatLonPoint(LatLonPointSortField),
  Geo3DPoint(Geo3DPointSortField),
  Geo3DPointOutside(Geo3DPointOutsideSortField),
  DoubleValues(DoubleValuesSortField),
  LongValues(LongValuesSortField),
  ValueSource(ValueSourceSortField),
}

macro_rules! dispatch_sort_field {
  ($self:expr, |$sort_field:ident| $body:expr) => {{
    match $self {
      SortFieldEnum::SortedNumeric($sort_field) => $body,
      SortFieldEnum::SortedSet($sort_field) => $body,
      SortFieldEnum::ToParentBlockJoin($sort_field) => $body,
      SortFieldEnum::Sorter($sort_field) => $body,
      SortFieldEnum::XYPoint($sort_field) => $body,
      SortFieldEnum::Feature($sort_field) => $body,
      SortFieldEnum::LatLonPoint($sort_field) => $body,
      SortFieldEnum::Geo3DPoint($sort_field) => $body,
      SortFieldEnum::Geo3DPointOutside($sort_field) => $body,
      SortFieldEnum::DoubleValues($sort_field) => $body,
      SortFieldEnum::LongValues($sort_field) => $body,
      SortFieldEnum::ValueSource($sort_field) => $body,
    }
  }};
}

macro_rules! dispatch_sort_field_base {
  ($self:expr, |$sort_field:ident| $body:expr) => {{
    match $self {
      SortFieldEnum::SortedNumeric(sort_field) => {
        let $sort_field = &sort_field.base;
        $body
      },
      SortFieldEnum::SortedSet(sort_field) => {
        let $sort_field = &sort_field.base;
        $body
      },
      SortFieldEnum::ToParentBlockJoin(sort_field) => {
        let $sort_field = &sort_field.base;
        $body
      },
      SortFieldEnum::Sorter($sort_field) => $body,
      SortFieldEnum::XYPoint(sort_field) => {
        let $sort_field = &sort_field.base;
        $body
      },
      SortFieldEnum::DoubleValues(sort_field) => {
        let $sort_field = &sort_field.base;
        $body
      },
      SortFieldEnum::LongValues(sort_field) => {
        let $sort_field = &sort_field.base;
        $body
      },
      SortFieldEnum::ValueSource(sort_field) => {
        let $sort_field = &sort_field.base;
        $body
      },
      SortFieldEnum::Feature(sort_field) => {
        let $sort_field = &sort_field.base;
        $body
      },
      SortFieldEnum::LatLonPoint(sort_field) => {
        let $sort_field = &sort_field.base;
        $body
      },
      SortFieldEnum::Geo3DPoint(sort_field) => {
        let $sort_field = &sort_field.base;
        $body
      },
      SortFieldEnum::Geo3DPointOutside(sort_field) => {
        let $sort_field = &sort_field.base;
        $body
      },
    }
  }};
}

macro_rules! dispatch_sort_field_base_mut {
  ($self:expr, |$sort_field:ident| $body:expr) => {{
    match $self {
      SortFieldEnum::SortedNumeric(sort_field) => {
        let $sort_field = &mut sort_field.base;
        $body
      },
      SortFieldEnum::SortedSet(sort_field) => {
        let $sort_field = &mut sort_field.base;
        $body
      },
      SortFieldEnum::ToParentBlockJoin(sort_field) => {
        let $sort_field = &mut sort_field.base;
        $body
      },
      SortFieldEnum::Sorter($sort_field) => $body,
      SortFieldEnum::XYPoint(sort_field) => {
        let $sort_field = &mut sort_field.base;
        $body
      },
      SortFieldEnum::DoubleValues(sort_field) => {
        let $sort_field = &mut sort_field.base;
        $body
      },
      SortFieldEnum::LongValues(sort_field) => {
        let $sort_field = &mut sort_field.base;
        $body
      },
      SortFieldEnum::ValueSource(sort_field) => {
        let $sort_field = &mut sort_field.base;
        $body
      },
      SortFieldEnum::Feature(sort_field) => {
        let $sort_field = &mut sort_field.base;
        $body
      },
      SortFieldEnum::LatLonPoint(sort_field) => {
        let $sort_field = &mut sort_field.base;
        $body
      },
      SortFieldEnum::Geo3DPoint(sort_field) => {
        let $sort_field = &mut sort_field.base;
        $body
      },
      SortFieldEnum::Geo3DPointOutside(sort_field) => {
        let $sort_field = &mut sort_field.base;
        $body
      },
    }
  }};
}

impl SortFieldEnum {
  pub fn get_reverse(&self) -> bool {
    dispatch_sort_field_base!(self, |sort_field| sort_field.get_reverse())
  }
  pub fn get_field(&self) -> Option<&str> {
    dispatch_sort_field_base!(self, |sort_field| sort_field.get_field())
  }
  pub fn get_type(&self) -> SortFieldType {
    dispatch_sort_field_base!(self, |sort_field| sort_field.get_type())
  }
  pub fn get_missing_value(&self) -> Option<&MissingValueEnum> {
    dispatch_sort_field_base!(self, |sort_field| sort_field.get_missing_value())
  }
  pub fn set_optimize_sort_with_indexed_data(&mut self, optimize_sort_with_indexed_data: bool) {
    dispatch_sort_field_base_mut!(self, |sort_field| {
      sort_field.set_optimize_sort_with_indexed_data(optimize_sort_with_indexed_data)
    })
  }
}

impl SortFiledBase for SortFieldEnum {
  fn set_missing_value<T>(&mut self, missing_value: T) -> Result<()>
  where
    T: Into<MissingValueEnum>,
  {
    let missing_value = missing_value.into();
    dispatch_sort_field!(self, |sort_field| sort_field
      .set_missing_value(missing_value))
  }

  fn rewrite<IRC, SIM>(
    &self,
    searcher: &crate::core::search::index_searcher::IndexSearcher<IRC, SIM>,
  ) -> Result<Option<SortFieldEnum>>
  where
    SIM: Similarity,
    IRC: crate::core::index::index_reader_context::IndexReaderContext,
    IndexSearcher<IRC, SIM>: Sync,
  {
    dispatch_sort_field!(self, |sort_field| sort_field.rewrite(searcher))
  }

  fn needs_scores(&self) -> bool {
    dispatch_sort_field!(self, |sort_field| sort_field.needs_scores())
  }

  type IndexSort = IndexSortEnum;

  fn get_index_sorter(&self) -> Result<Option<Self::IndexSort>> {
    match self {
      SortFieldEnum::SortedNumeric(sort_field) => {
        let sorter = sort_field.get_index_sorter()?;
        Ok(sorter.map(IndexSortEnum::SortedNumeric))
      },
      SortFieldEnum::SortedSet(sort_field) => {
        let sorter = sort_field.get_index_sorter()?;
        Ok(sorter.map(IndexSortEnum::SortedSet))
      },
      SortFieldEnum::ToParentBlockJoin(sort_field) => {
        Ok(sort_field.get_index_sorter()?.map(IndexSortEnum::Sorter))
      },
      SortFieldEnum::Sorter(sort_field) => {
        let sorter = sort_field.get_index_sorter()?;
        Ok(sorter.map(IndexSortEnum::Sorter))
      },
      SortFieldEnum::XYPoint(sort_field) => {
        let sorter = sort_field.get_index_sorter()?;
        Ok(sorter.map(IndexSortEnum::Sorter))
      },
      SortFieldEnum::DoubleValues(sort_field) => {
        Ok(sort_field.get_index_sorter()?.map(IndexSortEnum::Sorter))
      },
      SortFieldEnum::LongValues(sort_field) => {
        Ok(sort_field.get_index_sorter()?.map(IndexSortEnum::Sorter))
      },
      SortFieldEnum::ValueSource(sort_field) => {
        Ok(sort_field.get_index_sorter()?.map(IndexSortEnum::Sorter))
      },
      SortFieldEnum::Feature(sort_field) => {
        let sorter = sort_field.get_index_sorter()?;
        Ok(sorter.map(IndexSortEnum::Sorter))
      },
      SortFieldEnum::LatLonPoint(sort_field) => {
        let sorter = sort_field.get_index_sorter()?;
        Ok(sorter.map(IndexSortEnum::Sorter))
      },
      SortFieldEnum::Geo3DPoint(sort_field) => {
        let sorter = sort_field.get_index_sorter()?;
        Ok(sorter.map(IndexSortEnum::Sorter))
      },
      SortFieldEnum::Geo3DPointOutside(sort_field) => {
        let sorter = sort_field.get_index_sorter()?;
        Ok(sorter.map(IndexSortEnum::Sorter))
      },
    }
  }

  fn serialize<DO>(&self, out: &mut DO) -> Result<()>
  where
    DO: DataOutput,
  {
    dispatch_sort_field!(self, |sort_field| sort_field.serialize(out))
  }

  type FieldComparator = FieldComparatorEnum;

  fn get_comparator(&self, num_hits: usize, pruning: Pruning) -> Result<Self::FieldComparator> {
    match self {
      SortFieldEnum::SortedNumeric(sort_field) => {
        let comparator = sort_field.get_comparator(num_hits, pruning)?;
        Ok(comparator)
      },
      SortFieldEnum::SortedSet(sort_field) => {
        let comparator = sort_field.get_comparator(num_hits, pruning)?;
        Ok(comparator.into())
      },
      SortFieldEnum::Sorter(sort_field) => {
        let comparator = sort_field.get_comparator(num_hits, pruning)?;
        Ok(comparator)
      },
      SortFieldEnum::XYPoint(sort_field) => {
        let comparator = sort_field.get_comparator(num_hits, pruning)?;
        Ok(comparator.into())
      },
      SortFieldEnum::DoubleValues(sort_field) => sort_field.get_comparator(num_hits, pruning),
      SortFieldEnum::ToParentBlockJoin(sort_field) => sort_field.get_comparator(num_hits, pruning),
      SortFieldEnum::LongValues(sort_field) => sort_field.get_comparator(num_hits, pruning),
      SortFieldEnum::ValueSource(sort_field) => sort_field.get_comparator(num_hits, pruning),
      SortFieldEnum::Feature(sort_field) => {
        let comparator = sort_field.get_comparator(num_hits, pruning)?;
        Ok(comparator.into())
      },
      SortFieldEnum::LatLonPoint(sort_field) => {
        let comparator = sort_field.get_comparator(num_hits, pruning)?;
        Ok(comparator.into())
      },
      SortFieldEnum::Geo3DPoint(sort_field) => {
        let comparator = sort_field.get_comparator(num_hits, pruning)?;
        Ok(comparator.into())
      },
      SortFieldEnum::Geo3DPointOutside(sort_field) => {
        let comparator = sort_field.get_comparator(num_hits, pruning)?;
        Ok(comparator.into())
      },
    }
  }
}

impl Display for SortFieldEnum {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    dispatch_sort_field!(self, |sort_field| write!(f, "{sort_field}"))
  }
}

impl Hash for SortFieldEnum {
  fn hash<H>(&self, state: &mut H)
  where
    H: std::hash::Hasher,
  {
    dispatch_sort_field!(self, |sort_field| sort_field.hash(state))
  }
}

impl_from_for_enum!(
    SortFieldEnum,
    SortField => Sorter,
    DoubleValuesSortField => DoubleValues,
    LongValuesSortField => LongValues,
    ValueSourceSortField => ValueSource,
    SortedNumericSortField => SortedNumeric,
    SortedSetSortField => SortedSet,
    ToParentBlockJoinSortField => ToParentBlockJoin,
    XYPointSortField=> XYPoint,
    FeatureSortField=> Feature,
    LatLonPointSortField=> LatLonPoint,
    Geo3DPointSortField=> Geo3DPoint,
    Geo3DPointOutsideSortField=> Geo3DPointOutside,
);
/// Per-leaf providers that map a document ID to a comparable integer key
/// for sorting documents across segments.
pub enum CPType<LR>
where
  LR: LeafReader,
{
  SortedNumeric(CPEnumType2<NPImpl2, LR>),
  SortedSet(StringComparableProvider<SortedDocValuesWrap<SortedSet<LR>>>),
  Sorter(CPEnumType1<NPImpl1, LR, SProviderImpl2>),
}

impl<LR> ComparableProvider for CPType<LR>
where
  LR: LeafReader,
{
  #[inline]
  fn get_as_comparable_long(&mut self, doc_id: i32) -> Result<i64> {
    match self {
      Self::SortedNumeric(inner) => inner.get_as_comparable_long(doc_id),
      Self::SortedSet(inner) => inner.get_as_comparable_long(doc_id),
      Self::Sorter(inner) => inner.get_as_comparable_long(doc_id),
    }
  }
}
/// Index sorters for plain fields and fields that select a single value
/// from sorted numeric or sorted set doc values.
pub enum IndexSortEnum {
  SortedNumeric(IndexSorterNumeric),
  SortedSet(StringSorter<SProviderImpl1>),
  Sorter(IndexSorterEnumSorter),
}
impl IndexSorter for IndexSortEnum {
  fn get_provider_name(&self) -> &str {
    match self {
      IndexSortEnum::SortedNumeric(sorter) => sorter.get_provider_name(),
      IndexSortEnum::SortedSet(sorter) => sorter.get_provider_name(),
      IndexSortEnum::Sorter(sorter) => sorter.get_provider_name(),
    }
  }

  type ComparableProvider<LR>
    = CPType<LR>
  where
    LR: LeafReader;

  fn visit_comparable_providers<LR, V>(&self, readers: &[LR], visitor: V) -> Result<V::Output>
  where
    LR: LeafReader,
    V: ComparableProvidersVisitor,
  {
    match self {
      Self::SortedNumeric(sorter) => sorter.visit_comparable_providers(readers, visitor),
      Self::SortedSet(sorter) => sorter.visit_comparable_providers(readers, visitor),
      Self::Sorter(sorter) => sorter.visit_comparable_providers(readers, visitor),
    }
  }

  fn get_comparable_providers<LR>(
    &self,
    readers: &[LR],
  ) -> Result<Vec<Self::ComparableProvider<LR>>>
  where
    LR: LeafReader,
  {
    Ok(match self {
      IndexSortEnum::SortedNumeric(sorter) => sorter
        .get_comparable_providers(readers)?
        .into_iter()
        .map(CPType::SortedNumeric)
        .collect(),
      IndexSortEnum::SortedSet(sorter) => sorter
        .get_comparable_providers(readers)?
        .into_iter()
        .map(CPType::SortedSet)
        .collect(),
      IndexSortEnum::Sorter(sorter) => sorter
        .get_comparable_providers(readers)?
        .into_iter()
        .map(CPType::Sorter)
        .collect(),
    })
  }

  fn get_ordinal_map<LR>(&self, readers: &[LR]) -> Result<Option<OrdinalMap>>
  where
    LR: LeafReader,
  {
    match self {
      IndexSortEnum::SortedNumeric(sorter) => sorter.get_ordinal_map(readers),
      IndexSortEnum::SortedSet(sorter) => sorter.get_ordinal_map(readers),
      IndexSortEnum::Sorter(sorter) => sorter.get_ordinal_map(readers),
    }
  }

  fn get_missing_value(&self) -> MissingValueEnum {
    match self {
      IndexSortEnum::SortedNumeric(sorter) => sorter.get_missing_value(),
      IndexSortEnum::SortedSet(sorter) => sorter.get_missing_value(),
      IndexSortEnum::Sorter(sorter) => sorter.get_missing_value(),
    }
  }

  type DocComparator = DocComparatorImpl;

  fn get_doc_comparator<LR>(&self, leaf_reader: &LR, max_doc: i32) -> Result<Self::DocComparator>
  where
    LR: LeafReader,
  {
    match self {
      IndexSortEnum::SortedNumeric(sorter) => sorter.get_doc_comparator(leaf_reader, max_doc),
      IndexSortEnum::SortedSet(sorter) => Ok(DocComparatorImpl::String(
        sorter.get_doc_comparator(leaf_reader, max_doc)?,
      )),
      IndexSortEnum::Sorter(sorter) => sorter.get_doc_comparator(leaf_reader, max_doc),
    }
  }
}

use crate::core::search::index_searcher::IndexSearcher;
