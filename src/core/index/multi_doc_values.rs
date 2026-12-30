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
use crate::core::codecs::dummy::dummy_numeric_doc_values::DummyNumericDocValues;
use crate::core::codecs::dummy::dummy_sorted_doc_values::DummySortedDocValues;
use crate::core::index::binary_doc_values::{BinaryDocValues, BinaryDocValuesEnum2};
use crate::core::index::doc_values::SortedDocValuesWithEmpty;
use crate::core::index::doc_values::{DocValues, EmptyNumeric};
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::doc_values_type::DocValuesType;
use crate::core::index::index_reader::{CacheHelper, IndexReader, IndexReaderContextType};
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::{
  LRBinaryDocValues, LRNormNumericDocValues, LRNumericDocValues, LRSortedDocValues,
  LRSortedNumericDocValues, LRSortedSetDocValues, LeafReader,
};
use crate::core::index::numeric_doc_values::{NumericDocValues, NumericDocValuesEnum2};
use crate::core::index::ordinal_map::OrdinalMap;
use crate::core::index::reader_util::ReaderUtil;
use crate::core::index::singleton_sorted_numeric_doc_values::SingletonSortedNumericDocValues;
use crate::core::index::sorted_doc_values::{
  SortedDocValues, SortedDocValuesEnum2WithUnsupportedSecondPostingsAndAttributes,
};
use crate::core::index::sorted_doc_values_terms_enum::SortedDocValuesTermsEnum;
use crate::core::index::sorted_numeric_doc_values::{
  SingletonOrMultiSortedNumericDocValuesEnum, SortedNumericDocValues, SortedNumericDocValuesEnum2,
};
use crate::core::index::sorted_set_doc_values::SortedSetDocValues;
use crate::core::index::sorted_set_doc_values_terms_enum::SortedSetDocValuesTermsEnum;
use crate::core::index::sorted_set_doc_values_writer::{
  SingletonOrMultiSortedSetDocValuesEnum, SortedSetDocValuesWithEmpty,
};
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;

use crate::core::util::TryIntoInt;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::long_values::LongValues;
use crate::core::util::packed::PackedInts;
use std::sync::Arc;

/// Provides [`DocValues`] and norms in the top-level document ID space of an
/// [`IndexReader`]. A single leaf supplies its own cursor. A composite may need
/// to visit several leaves and build a global ordinal map. For faster access, use
/// [`IndexReader::get_context`] to iterate over leaves and read each [`LeafReader`]
/// directly.
pub struct MultiDocValues;

pub type MultiNormNumericDocValues<IR> = NumericDocValuesEnum2<
  LRNormNumericDocValues<IRCLeafReader<IndexReaderContextType<IR>>>,
  NumericDocValuesImpl<IndexReaderContextType<IR>>,
>;
pub type MultiNumericDocValues<IR> = NumericDocValuesEnum2<
  LRNumericDocValues<IRCLeafReader<IndexReaderContextType<IR>>>,
  NumericDocValuesImpl1<IndexReaderContextType<IR>>,
>;
pub type MultiBinaryDocValues<IR> = BinaryDocValuesEnum2<
  LRBinaryDocValues<IRCLeafReader<IndexReaderContextType<IR>>>,
  BinaryDocValuesImpl<IndexReaderContextType<IR>>,
>;
pub type MultiSortedNumericDocValues<IR> = SingletonOrMultiSortedNumericDocValuesEnum<
  LRSortedNumericDocValues<IRCLeafReader<IndexReaderContextType<IR>>>,
  SortedNumericDocValuesImpl<IndexReaderContextType<IR>>,
>;
pub type MultiSortedDocValuesType<IR> =
  SortedDocValuesEnum2WithUnsupportedSecondPostingsAndAttributes<
    LRSortedDocValues<IRCLeafReader<IndexReaderContextType<IR>>>,
    MultiSortedDocValues<
      SortedDocValuesWithEmpty<LRSortedDocValues<IRCLeafReader<IndexReaderContextType<IR>>>>,
    >,
  >;
pub type MultiSortedSetDocValuesType<IR> = SingletonOrMultiSortedSetDocValuesEnum<
  LRSortedSetDocValues<IRCLeafReader<IndexReaderContextType<IR>>>,
  MultiSortedSetDocValues<
    SortedSetDocValuesWithEmpty<LRSortedSetDocValues<IRCLeafReader<IndexReaderContextType<IR>>>>,
  >,
>;

impl MultiDocValues {
  /// Returns the field’s norms, opening leaf cursors as needed. Returns `None`
  /// if no leaf has norms for this field.
  pub fn get_norm_values<IR>(
    reader: IR,
    field: &str,
  ) -> Result<Option<MultiNormNumericDocValues<IR>>>
  where
    IR: IndexReader,
  {
    let reader = reader.get_context()?;
    let leaves = reader.leaves()?;
    let size = leaves.len();

    if size == 0 {
      return Ok(None);
    } else if size == 1 {
      return match leaves[0].reader().get_norm_values(field)? {
        Some(v) => Ok(Some(NumericDocValuesEnum2::A(v))),
        None => Ok(None),
      };
    }
    // Check the metadata before constructing a cursor spanning multiple leaves.
    let mut norm_found = false;
    for leaf in leaves.iter() {
      if let Some(info) = leaf.reader().get_field_infos()?.field_info_by_name(field)?
        && info.has_norms()
      {
        norm_found = true;
        break;
      }
    }

    if !norm_found {
      return Ok(None);
    }
    Ok(Some(NumericDocValuesEnum2::B(NumericDocValuesImpl::new(
      reader,
      field.to_string(),
    ))))
  }

  /// Returns numeric values, opening leaf cursors as needed, or `None` if no leaf
  /// has numeric DocValues for the field.
  pub fn get_numeric_values<IR>(
    reader: IR,
    field: &str,
  ) -> Result<Option<MultiNumericDocValues<IR>>>
  where
    IR: IndexReader,
  {
    let reader = reader.get_context()?;
    let leaves = reader.leaves()?;
    let size = leaves.len();

    if size == 0 {
      return Ok(None);
    } else if size == 1 {
      return match leaves[0].reader().get_numeric_doc_values(field)? {
        Some(v) => Ok(Some(NumericDocValuesEnum2::A(v))),
        None => Ok(None),
      };
    }

    let mut any_real = false;
    for leaf in leaves.iter() {
      if let Some(info) = leaf.reader().get_field_infos()?.field_info_by_name(field)?
        && *info.get_doc_values_type() == DocValuesType::Numeric
      {
        any_real = true;
        break;
      }
    }

    if !any_real {
      return Ok(None);
    }

    Ok(Some(NumericDocValuesEnum2::B(NumericDocValuesImpl1::new(
      reader,
      field.to_string(),
    ))))
  }

  /// Returns binary values, opening leaf cursors as needed, or `None` if no leaf
  /// has binary DocValues for the field.
  pub fn get_binary_values<IR>(reader: IR, field: &str) -> Result<Option<MultiBinaryDocValues<IR>>>
  where
    IR: IndexReader,
  {
    let reader = reader.get_context()?;
    let leaves = reader.leaves()?;
    let size = leaves.len();

    if size == 0 {
      return Ok(None);
    } else if size == 1 {
      return match leaves[0].reader().get_binary_doc_values(field)? {
        Some(v) => Ok(Some(BinaryDocValuesEnum2::A(v))),
        None => Ok(None),
      };
    }

    let mut any_real = false;
    for leaf in leaves.iter() {
      if let Some(info) = leaf.reader().get_field_infos()?.field_info_by_name(field)?
        && *info.get_doc_values_type() == DocValuesType::Binary
      {
        any_real = true;
        break;
      }
    }

    if !any_real {
      return Ok(None);
    }

    Ok(Some(BinaryDocValuesEnum2::B(BinaryDocValuesImpl::new(
      reader,
      field.to_string(),
    ))))
  }
  /// Returns sorted numeric values or `None` if no leaf supplies them. For a composite,
  /// collect each leaf cursor up front, substituting empty cursors for missing values.
  /// For faster local access use [`LeafReader::get_sorted_numeric_doc_values`].
  pub fn get_sorted_numeric_values<IR>(
    reader: IR,
    field: &str,
  ) -> Result<Option<MultiSortedNumericDocValues<IR>>>
  where
    IR: IndexReader,
  {
    let reader = reader.get_context()?;
    let leaves = reader.leaves()?;
    let size = leaves.len();

    if size == 0 {
      return Ok(None);
    } else if size == 1 {
      return match leaves[0].reader().get_sorted_numeric_doc_values(field)? {
        Some(v) => Ok(Some(SingletonOrMultiSortedNumericDocValuesEnum::Singleton(
          v,
        ))),
        None => Ok(None),
      };
    }

    let mut any_real = false;
    let mut values = Vec::with_capacity(size);
    let mut total_cost = 0i64;

    for leaf in leaves.iter() {
      let v = leaf.reader().get_sorted_numeric_doc_values(field)?;
      let dv = match v {
        Some(v) => {
          any_real = true;
          SortedNumericDocValuesEnum2::B(v)
        },
        None => SortedNumericDocValuesEnum2::A(DocValues::empty_sorted_numeric()?),
      };

      total_cost += dv.cost()?;
      values.push(dv);
    }

    if !any_real {
      return Ok(None);
    }

    Ok(Some(SingletonOrMultiSortedNumericDocValuesEnum::Multi(
      SortedNumericDocValuesImpl::new(reader, values, total_cost),
    )))
  }
  /// Returns sorted values or `None` if no leaf supplies them. With multiple leaves,
  /// empty cursors preserve the slots of missing fields. Building the global ordinal
  /// map can be expensive. Prefer [`LeafReader::get_sorted_doc_values`] for local access.
  pub fn get_sorted_values<IR>(r: IR, field: &str) -> Result<Option<MultiSortedDocValuesType<IR>>>
  where
    IR: IndexReader,
  {
    let max_doc = r.max_doc()?;
    let reader = r.get_context()?;
    let leaves = reader.leaves()?;
    let size = leaves.len();

    if size == 0 {
      return Ok(None);
    } else if size == 1 {
      return match leaves[0].reader().get_sorted_doc_values(field)? {
        Some(v) => Ok(Some(
          SortedDocValuesEnum2WithUnsupportedSecondPostingsAndAttributes::A(v),
        )),
        None => Ok(None),
      };
    }

    let mut any_real = false;
    let mut values = Vec::with_capacity(size);
    let mut starts: Vec<usize> = Vec::with_capacity(size + 1);
    let mut total_cost: i64 = 0;

    for ctx in leaves.iter() {
      let v = match ctx.reader().get_sorted_doc_values(field)? {
        Some(s) => {
          any_real = true;
          total_cost += s.cost()?;
          SortedDocValuesWithEmpty::A(s)
        },
        None => SortedDocValuesWithEmpty::B(DocValues::empty_sorted()),
      };

      values.push(v);
      starts.push(ctx.doc_base);
    }

    starts.push(max_doc as usize);

    if !any_real {
      Ok(None)
    } else {
      let owner = reader
        .reader()
        .get_reader_cache_helper()?
        .map(|helper| helper.get_key());

      let mapping =
        OrdinalMap::build_from_sorted(owner, values.as_mut_slice(), PackedInts::DEFAULT)?;

      Ok(Some(
        SortedDocValuesEnum2WithUnsupportedSecondPostingsAndAttributes::B(
          MultiSortedDocValues::new(starts, values, mapping, total_cost),
        ),
      ))
    }
  }
  /// Returns sorted-set values or `None` if no leaf supplies them. With multiple leaves,
  /// empty cursors preserve the slots of missing fields. Building the global ordinal
  /// map can be expensive. Prefer [`LeafReader::get_sorted_set_doc_values`] for local access.
  pub fn get_sorted_set_values<IR>(
    r: IR,
    field: &str,
  ) -> Result<Option<MultiSortedSetDocValuesType<IR>>>
  where
    IR: IndexReader,
  {
    let max_doc = r.max_doc()?;
    let reader = r.get_context()?;
    let leaves = reader.leaves()?;
    let size = leaves.len();

    if size == 0 {
      return Ok(None);
    } else if size == 1 {
      return match leaves[0].reader().get_sorted_set_doc_values(field)? {
        Some(v) => Ok(Some(SingletonOrMultiSortedSetDocValuesEnum::Singleton(v))),
        None => Ok(None),
      };
    }

    let mut any_real = false;
    let mut values = Vec::with_capacity(size);
    let mut starts: Vec<usize> = Vec::with_capacity(size + 1);
    let mut total_cost: i64 = 0;

    for ctx in leaves.iter() {
      let v = match ctx.reader().get_sorted_set_doc_values(field)? {
        Some(s) => {
          any_real = true;
          total_cost += s.cost()?;
          SortedSetDocValuesWithEmpty::A(s)
        },
        None => SortedSetDocValuesWithEmpty::B(DocValues::empty_sorted_set()?),
      };

      values.push(v);
      starts.push(ctx.doc_base);
    }

    starts.push(max_doc as usize);

    if !any_real {
      Ok(None)
    } else {
      let owner = reader
        .reader()
        .get_reader_cache_helper()?
        .map(|helper| helper.get_key());

      let mapping =
        OrdinalMap::build_from_sorted_set(owner, values.as_mut_slice(), PackedInts::DEFAULT)?;

      Ok(Some(SingletonOrMultiSortedSetDocValuesEnum::Multi(
        MultiSortedSetDocValues::new(values, starts, mapping, total_cost),
      )))
    }
  }
}
/// Exposes [`SortedDocValues`] across leaves using global term ordinals.
pub struct MultiSortedDocValues<S> {
  /// One document base per leaf followed by the top-level `max_doc` sentinel.
  pub doc_starts: Arc<Vec<usize>>,
  /// One cursor per leaf, including empty cursors for missing fields.
  pub values: Vec<S>,
  /// Maps leaf ordinals to global ordinals and resolves a global ordinal to a source leaf.
  pub mapping: Arc<OrdinalMap>,

  total_cost: i64,
  next_leaf: usize,
  current_values: Option<usize>,
  current_doc_start: i32,
  doc_id: i32,
}

impl<S> MultiSortedDocValues<S> {
  pub fn new<T, O>(doc_starts: T, values: Vec<S>, mapping: O, total_cost: i64) -> Self
  where
    T: Into<Arc<Vec<usize>>>,
    O: Into<Arc<OrdinalMap>>,
  {
    let doc_starts = doc_starts.into();
    let mapping = mapping.into();
    Self {
      doc_starts,
      values,
      mapping,
      total_cost,
      next_leaf: 0,
      current_values: None,
      current_doc_start: 0,
      doc_id: -1,
    }
  }
}

impl<S> DocValuesIterator for MultiSortedDocValues<S>
where
  S: SortedDocValues,
{
  fn advance_exact(&mut self, target_doc_id: i32) -> Result<bool> {
    if target_doc_id < self.doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "can only advance beyond current document: on docID={} but targetDocID={}",
        self.doc_id, target_doc_id
      )));
    }

    let reader_index = ReaderUtil::sub_index(target_doc_id as usize, &self.doc_starts);
    if reader_index < 0 {
      return Err(LuceneError::illegal_state("reader_index should be >= 0"));
    }
    let reader_index = reader_index as usize;
    if reader_index >= self.next_leaf {
      if reader_index == self.values.len() {
        return Err(LuceneError::illegal_argument(format!(
          "Out of range: {}",
          target_doc_id
        )));
      }
      self.current_doc_start = self.doc_starts[reader_index] as i32;
      self.current_values = Some(reader_index);
      self.next_leaf = reader_index + 1;
    }

    self.doc_id = target_doc_id;

    let idx = match self.current_values {
      None => return Ok(false),
      Some(i) => i,
    };

    // Translate the top-level target to the leaf’s local document ID.
    let exists = self.values[idx].advance_exact(target_doc_id - self.current_doc_start)?;

    Ok(exists)
  }
}

impl<S> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for MultiSortedDocValues<S>
where
  S: SortedDocValues,
{
}
impl<S> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for MultiSortedDocValues<S> where
  S: SortedDocValues
{
}

impl<S> DocIdSetIterator for MultiSortedDocValues<S>
where
  S: SortedDocValues,
{
  fn doc_id(&self) -> i32 {
    self.doc_id
  }

  fn next_doc(&mut self) -> Result<i32> {
    loop {
      while self.current_values.is_none() {
        if self.next_leaf == self.values.len() {
          self.doc_id = NO_MORE_DOCS;
          return Ok(self.doc_id);
        }
        self.current_doc_start = self.doc_starts[self.next_leaf] as i32;
        self.current_values = Some(self.next_leaf);
        self.next_leaf += 1;
      }

      let idx = self
        .current_values
        .ok_or_else(|| LuceneError::illegal_state("current_values is None"))?;
      let new_doc_id = self.values[idx].next_doc()?;

      if new_doc_id == NO_MORE_DOCS {
        self.current_values = None;
      } else {
        self.doc_id = self.current_doc_start + new_doc_id;
        return Ok(self.doc_id);
      }
    }
  }

  fn advance(&mut self, target_doc_id: i32) -> Result<i32> {
    if target_doc_id <= self.doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "can only advance beyond current document: on docID={} but targetDocID={}",
        self.doc_id, target_doc_id
      )));
    }

    let reader_index = ReaderUtil::sub_index(target_doc_id as usize, &self.doc_starts);
    if reader_index < 0 {
      return Err(LuceneError::illegal_state("reader_index should be >= 0"));
    }
    let reader_index = reader_index as usize;
    if reader_index >= self.next_leaf {
      if reader_index == self.values.len() {
        self.current_values = None;
        self.doc_id = NO_MORE_DOCS;
        return Ok(self.doc_id);
      }
      self.current_doc_start = self.doc_starts[reader_index] as i32;
      self.current_values = Some(reader_index);
      self.next_leaf = reader_index + 1;
    }

    let idx = self
      .current_values
      .ok_or_else(|| LuceneError::illegal_state("current_values is None"))?;
    let new_doc_id = self.values[idx].advance(target_doc_id - self.current_doc_start)?;

    if new_doc_id == NO_MORE_DOCS {
      self.current_values = None;
      self.next_doc()
    } else {
      self.doc_id = self.current_doc_start + new_doc_id;
      Ok(self.doc_id)
    }
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.total_cost)
  }
}

impl<S> SortedDocValues for MultiSortedDocValues<S>
where
  S: SortedDocValues,
{
  type OrdValue<'a>
    = S::OrdValue<'a>
  where
    Self: 'a;

  fn ord_value(&mut self) -> Result<i32> {
    let seg_idx = match self.current_values {
      Some(i) => i,
      None => return Err(LuceneError::illegal_state("current_values is None")),
    };

    let local_ord = self.values[seg_idx].ord_value()? as usize;

    let global_ord = self
      .mapping
      .get_global_ords(self.next_leaf - 1)
      .get(local_ord)?;

    Ok(global_ord as i32)
  }

  fn lookup_ord(&mut self, ord: i32) -> Result<Self::OrdValue<'_>> {
    let ord = ord as usize;
    let sub_index = self.mapping.get_first_segment_number(ord)?;
    let segment_ord = self.mapping.get_first_segment_ord(ord)?.try_convert()?;
    self.values[sub_index].lookup_ord(segment_ord)
  }

  fn get_value_count(&self) -> Result<i32> {
    self.mapping.get_value_count().try_convert()
  }

  type TermsEnum<'a>
    = SortedDocValuesTermsEnum<&'a mut Self>
  where
    S: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    self.default_terms_enum()
  }
}

/// Exposes [`SortedSetDocValues`] across leaves using global term ordinals.
pub struct MultiSortedSetDocValues<T> {
  /// One document base per leaf followed by the top-level `max_doc` sentinel.
  pub doc_starts: Arc<Vec<usize>>,

  /// One cursor per leaf, including empty cursors for missing fields.
  pub values: Vec<T>,

  /// Maps leaf ordinals to global ordinals and resolves a global ordinal to a source leaf.
  pub mapping: Arc<OrdinalMap>,

  total_cost: i64,
  next_leaf: usize,
  current_values: Option<usize>,
  current_doc_start: i32,
  doc_id: i32,
}

impl<T> MultiSortedSetDocValues<T> {
  pub fn new<V, R>(values: Vec<T>, doc_starts: R, mapping: V, total_cost: i64) -> Self
  where
    V: Into<Arc<OrdinalMap>>,
    R: Into<Arc<Vec<usize>>>,
  {
    let doc_starts = doc_starts.into();
    let mapping = mapping.into();
    debug_assert_eq!(doc_starts.len(), values.len() + 1);
    Self {
      doc_starts,
      values,
      mapping,
      total_cost,
      next_leaf: 0,
      current_values: None,
      current_doc_start: 0,
      doc_id: -1,
    }
  }
}

impl<T> DocValuesIterator for MultiSortedSetDocValues<T>
where
  T: SortedSetDocValues,
{
  fn advance_exact(&mut self, target_doc_id: i32) -> Result<bool> {
    if target_doc_id < self.doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "can only advance beyond current document: on docID={} but targetDocID={}",
        self.doc_id, target_doc_id
      )));
    }

    let reader_index = ReaderUtil::sub_index(target_doc_id as usize, &self.doc_starts);
    if reader_index < 0 {
      return Err(LuceneError::illegal_state("reader_index should be >= 0"));
    }
    let reader_index = reader_index as usize;

    if reader_index >= self.next_leaf {
      if reader_index == self.values.len() {
        return Err(LuceneError::illegal_argument(format!(
          "Out of range: {}",
          target_doc_id
        )));
      }
      self.current_doc_start = self.doc_starts[reader_index] as i32;
      self.current_values = Some(reader_index);
      self.next_leaf = reader_index + 1;
    }

    self.doc_id = target_doc_id;

    let idx = match self.current_values {
      None => return Ok(false),
      Some(i) => i,
    };

    self.values[idx].advance_exact(target_doc_id - self.current_doc_start)
  }
}

impl<T> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for MultiSortedSetDocValues<T>
where
  T: SortedSetDocValues,
{
}
impl<T> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for MultiSortedSetDocValues<T>
where
  T: SortedSetDocValues,
{
}

impl<T> DocIdSetIterator for MultiSortedSetDocValues<T>
where
  T: SortedSetDocValues,
{
  fn doc_id(&self) -> i32 {
    self.doc_id
  }

  fn next_doc(&mut self) -> Result<i32> {
    loop {
      while self.current_values.is_none() {
        if self.next_leaf == self.values.len() {
          self.doc_id = NO_MORE_DOCS;
          return Ok(self.doc_id);
        }

        self.current_doc_start = self.doc_starts[self.next_leaf] as i32;
        self.current_values = Some(self.next_leaf);
        self.next_leaf += 1;
      }

      let idx = self
        .current_values
        .ok_or_else(|| LuceneError::illegal_state("current_values is None"))?;
      let new_doc_id = self.values[idx].next_doc()?;

      if new_doc_id == NO_MORE_DOCS {
        self.current_values = None;
      } else {
        self.doc_id = self.current_doc_start + new_doc_id;
        return Ok(self.doc_id);
      }
    }
  }

  fn advance(&mut self, target_doc_id: i32) -> Result<i32> {
    if target_doc_id <= self.doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "can only advance beyond current document: on docID={} but targetDocID={}",
        self.doc_id, target_doc_id
      )));
    }

    let reader_index = ReaderUtil::sub_index(target_doc_id as usize, &self.doc_starts);
    if reader_index < 0 {
      return Err(LuceneError::illegal_state("reader_index should be >= 0"));
    }
    let reader_index = reader_index as usize;

    if reader_index >= self.next_leaf {
      if reader_index == self.values.len() {
        self.current_values = None;
        self.doc_id = NO_MORE_DOCS;
        return Ok(self.doc_id);
      }

      self.current_doc_start = self.doc_starts[reader_index] as i32;
      self.current_values = Some(reader_index);
      self.next_leaf = reader_index + 1;
    }

    let idx = self
      .current_values
      .ok_or_else(|| LuceneError::illegal_state("current_values is None"))?;
    let new_doc_id = self.values[idx].advance(target_doc_id - self.current_doc_start)?;

    if new_doc_id == NO_MORE_DOCS {
      self.current_values = None;
      self.next_doc()
    } else {
      self.doc_id = self.current_doc_start + new_doc_id;
      Ok(self.doc_id)
    }
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.total_cost)
  }
}

impl<T> SortedSetDocValues for MultiSortedSetDocValues<T>
where
  T: SortedSetDocValues,
{
  type OrdValue<'a>
    = T::OrdValue<'a>
  where
    Self: 'a;

  fn next_ord(&mut self) -> Result<i64> {
    let idx = match self.current_values {
      Some(i) => i,
      None => return Err(LuceneError::illegal_state("current_values is None")),
    };

    let segment_ord = self.values[idx].next_ord()? as usize;
    let global = self
      .mapping
      .get_global_ords(self.next_leaf - 1)
      .get(segment_ord)?;

    Ok(global)
  }

  fn doc_value_count(&mut self) -> Result<i32> {
    let idx = self
      .current_values
      .ok_or_else(|| LuceneError::illegal_state("current_values is None"))?;
    self.values[idx].doc_value_count()
  }

  fn lookup_ord(&mut self, ord: i64) -> Result<Self::OrdValue<'_>> {
    let ord = ord as usize;
    let sub_index = self.mapping.get_first_segment_number(ord)?;
    let segment_ord = self.mapping.get_first_segment_ord(ord)?;
    self.values[sub_index].lookup_ord(segment_ord)
  }

  fn get_value_count(&self) -> Result<i64> {
    Ok(self.mapping.get_value_count())
  }

  type TermsEnum<'a>
    = SortedSetDocValuesTermsEnum<&'a mut Self>
  where
    T: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    self.default_terms_enum()
  }

  type SortedDocValues = DummySortedDocValues;
}

pub struct NumericDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
  next_leaf: usize,
  current_values: Option<LRNormNumericDocValues<IRC::LeafReader>>,
  reader: IRC,
  doc_id: i32,
  field: String,
  current_doc_base: i32,
}
impl<IRC> NumericDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
  pub fn new<FName>(reader: IRC, field: FName) -> Self
  where
    FName: Into<String>,
  {
    let field = field.into();
    Self {
      next_leaf: 0,
      current_values: None,
      reader,
      doc_id: -1,
      field,
      current_doc_base: 0,
    }
  }
}

impl<IRC> DocValuesIterator for NumericDocValuesImpl<IRC> where IRC: IndexReaderContext {}

impl<IRC> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for NumericDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
}
impl<IRC> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for NumericDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
}

impl<IRC> DocIdSetIterator for NumericDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
  fn doc_id(&self) -> i32 {
    self.doc_id
  }

  fn next_doc(&mut self) -> Result<i32> {
    let leaves = self.reader.leaves()?;
    loop {
      if self.current_values.is_none() {
        if self.next_leaf == leaves.len() {
          self.doc_id = NO_MORE_DOCS;
          return Ok(self.doc_id);
        }

        let leaf = &leaves[self.next_leaf];
        self.current_doc_base = leaf.doc_base as i32;
        self.current_values = leaf.reader().get_norm_values(&self.field)?;

        self.next_leaf += 1;
        continue;
      }

      let new_doc_id = self
        .current_values
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("current_values is None"))?
        .next_doc()?;

      if new_doc_id == NO_MORE_DOCS {
        self.current_values = None;
      } else {
        self.doc_id = self.current_doc_base + new_doc_id;
        return Ok(self.doc_id);
      }
    }
  }

  fn advance(&mut self, target_doc_id: i32) -> Result<i32> {
    let leaves = self.reader.leaves()?;
    if target_doc_id <= self.doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "can only advance beyond current document: on docID={} but targetDocID={}",
        self.doc_id, target_doc_id
      )));
    }

    let reader_index = ReaderUtil::sub_index_with_leaves(target_doc_id, leaves);

    if reader_index >= self.next_leaf {
      if reader_index == leaves.len() {
        self.current_values = None;
        self.doc_id = NO_MORE_DOCS;
        return Ok(self.doc_id);
      }

      let leaf = &leaves[reader_index];
      self.current_doc_base = leaf.doc_base as i32;
      self.current_values = leaf.reader().get_norm_values(&self.field)?;

      if self.current_values.is_none() {
        return self.next_doc();
      }

      self.next_leaf = reader_index + 1;
    }

    let new_doc_id = self
      .current_values
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("current_values is None"))?
      .advance(target_doc_id - self.current_doc_base)?;

    if new_doc_id == NO_MORE_DOCS {
      self.current_values = None;
      self.next_doc()
    } else {
      self.doc_id = self.current_doc_base + new_doc_id;
      Ok(self.doc_id)
    }
  }

  fn cost(&self) -> Result<i64> {
    Ok(0)
  }
}

impl<IRC> NumericDocValues for NumericDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
  fn long_value(&mut self) -> Result<i64> {
    match self.current_values {
      Some(ref mut values) => values.long_value(),
      None => Err(LuceneError::illegal_state("current_values is none")),
    }
  }
}

pub struct NumericDocValuesImpl1<IRC>
where
  IRC: IndexReaderContext,
{
  next_leaf: usize,
  current_values: Option<LRNumericDocValues<IRC::LeafReader>>,
  reader: IRC,
  doc_id: i32,
  field: String,
  current_doc_base: i32,
}

impl<IRC> NumericDocValuesImpl1<IRC>
where
  IRC: IndexReaderContext,
{
  pub fn new<FName>(reader: IRC, field: FName) -> Self
  where
    FName: Into<String>,
  {
    let field = field.into();
    Self {
      next_leaf: 0,
      current_values: None,
      reader,
      doc_id: -1,
      field,
      current_doc_base: 0,
    }
  }
}

impl<IRC> DocValuesIterator for NumericDocValuesImpl1<IRC>
where
  IRC: IndexReaderContext,
{
  fn advance_exact(&mut self, target_doc_id: i32) -> Result<bool> {
    let leaves = self.reader.leaves()?;
    if target_doc_id < self.doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "can only advance beyond current document: on docID={} but targetDocID={}",
        self.doc_id, target_doc_id
      )));
    }

    let reader_index = ReaderUtil::sub_index_with_leaves(target_doc_id, leaves);

    if reader_index >= self.next_leaf {
      if reader_index == leaves.len() {
        return Err(LuceneError::illegal_argument(format!(
          "Out of range: {}",
          target_doc_id
        )));
      }

      let leaf = &leaves[reader_index];
      self.current_doc_base = leaf.doc_base as i32;
      self.current_values = leaf.reader().get_numeric_doc_values(&self.field)?;
      self.next_leaf = reader_index + 1;
    }

    self.doc_id = target_doc_id;

    match self.current_values {
      None => Ok(false),
      Some(ref mut v) => v.advance_exact(target_doc_id - self.current_doc_base),
    }
  }
}

impl<IRC> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for NumericDocValuesImpl1<IRC>
where
  IRC: IndexReaderContext,
{
}
impl<IRC> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for NumericDocValuesImpl1<IRC>
where
  IRC: IndexReaderContext,
{
}

impl<IRC> DocIdSetIterator for NumericDocValuesImpl1<IRC>
where
  IRC: IndexReaderContext,
{
  fn doc_id(&self) -> i32 {
    self.doc_id
  }

  fn next_doc(&mut self) -> Result<i32> {
    let leaves = self.reader.leaves()?;
    loop {
      while self.current_values.is_none() {
        if self.next_leaf == leaves.len() {
          self.doc_id = NO_MORE_DOCS;
          return Ok(self.doc_id);
        }
        let leaf = &leaves[self.next_leaf];
        self.current_doc_base = leaf.doc_base as i32;
        self.current_values = leaf.reader().get_numeric_doc_values(&self.field)?;
        self.next_leaf += 1;
      }

      let new_doc_id = self
        .current_values
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("current_values is None"))?
        .next_doc()?;

      if new_doc_id == NO_MORE_DOCS {
        self.current_values = None;
      } else {
        self.doc_id = self.current_doc_base + new_doc_id;
        return Ok(self.doc_id);
      }
    }
  }

  fn advance(&mut self, target_doc_id: i32) -> Result<i32> {
    let leaves = self.reader.leaves()?;
    if target_doc_id <= self.doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "can only advance beyond current document: on docID={} but targetDocID={}",
        self.doc_id, target_doc_id
      )));
    }

    let reader_index = ReaderUtil::sub_index_with_leaves(target_doc_id, leaves);

    if reader_index >= self.next_leaf {
      if reader_index == leaves.len() {
        self.current_values = None;
        self.doc_id = NO_MORE_DOCS;
        return Ok(self.doc_id);
      }
      let leaf = &leaves[reader_index];
      self.current_doc_base = leaf.doc_base as i32;
      self.current_values = leaf.reader().get_numeric_doc_values(&self.field)?;
      self.next_leaf = reader_index + 1;

      if self.current_values.is_none() {
        return self.next_doc();
      }
    }

    let new_doc_id = self
      .current_values
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("current_values is None"))?
      .advance(target_doc_id - self.current_doc_base)?;

    if new_doc_id == NO_MORE_DOCS {
      self.current_values = None;
      self.next_doc()
    } else {
      self.doc_id = self.current_doc_base + new_doc_id;
      Ok(self.doc_id)
    }
  }

  fn cost(&self) -> Result<i64> {
    Ok(0)
  }
}

impl<IRC> NumericDocValues for NumericDocValuesImpl1<IRC>
where
  IRC: IndexReaderContext,
{
  fn long_value(&mut self) -> Result<i64> {
    match self.current_values {
      Some(ref mut values) => values.long_value(),
      None => Err(LuceneError::illegal_state("current_values is none")),
    }
  }
}

pub struct BinaryDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
  next_leaf: usize,
  current_values: Option<LRBinaryDocValues<IRC::LeafReader>>,
  reader: IRC,
  doc_id: i32,
  field: String,
  current_doc_base: i32,
}

impl<IRC> BinaryDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
  pub fn new<FName>(reader: IRC, field: FName) -> Self
  where
    FName: Into<String>,
  {
    let field = field.into();
    Self {
      next_leaf: 0,
      current_values: None,
      reader,
      doc_id: -1,
      field,
      current_doc_base: 0,
    }
  }
}
impl<IRC> DocValuesIterator for BinaryDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
  fn advance_exact(&mut self, target_doc_id: i32) -> Result<bool> {
    let leaves = self.reader.leaves()?;
    if target_doc_id < self.doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "can only advance beyond current document: on docID={} but targetDocID={}",
        self.doc_id, target_doc_id
      )));
    }

    let reader_index = ReaderUtil::sub_index_with_leaves(target_doc_id, leaves);

    if reader_index >= self.next_leaf {
      if reader_index == leaves.len() {
        return Err(LuceneError::illegal_argument(format!(
          "Out of range: {}",
          target_doc_id
        )));
      }

      let leaf = &leaves[reader_index];
      self.current_doc_base = leaf.doc_base as i32;
      self.current_values = leaf.reader().get_binary_doc_values(&self.field)?;
      self.next_leaf = reader_index + 1;
    }

    self.doc_id = target_doc_id;

    match self.current_values {
      None => Ok(false),
      Some(ref mut v) => v.advance_exact(target_doc_id - self.current_doc_base),
    }
  }
}
impl<IRC> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for BinaryDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
}
impl<IRC> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for BinaryDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
}

impl<IRC> DocIdSetIterator for BinaryDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
  fn doc_id(&self) -> i32 {
    self.doc_id
  }

  fn next_doc(&mut self) -> Result<i32> {
    let leaves = self.reader.leaves()?;
    loop {
      while self.current_values.is_none() {
        if self.next_leaf == leaves.len() {
          self.doc_id = NO_MORE_DOCS;
          return Ok(self.doc_id);
        }

        let leaf = &leaves[self.next_leaf];
        self.current_doc_base = leaf.doc_base as i32;
        self.current_values = leaf.reader().get_binary_doc_values(&self.field)?;
        self.next_leaf += 1;
      }

      let new_doc_id = self
        .current_values
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("current_values is None"))?
        .next_doc()?;

      if new_doc_id == NO_MORE_DOCS {
        self.current_values = None;
      } else {
        self.doc_id = self.current_doc_base + new_doc_id;
        return Ok(self.doc_id);
      }
    }
  }

  fn advance(&mut self, target_doc_id: i32) -> Result<i32> {
    let leaves = self.reader.leaves()?;
    if target_doc_id <= self.doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "can only advance beyond current document: on docID={} but targetDocID={}",
        self.doc_id, target_doc_id
      )));
    }

    let reader_index = ReaderUtil::sub_index_with_leaves(target_doc_id, leaves);

    if reader_index >= self.next_leaf {
      if reader_index == leaves.len() {
        self.current_values = None;
        self.doc_id = NO_MORE_DOCS;
        return Ok(self.doc_id);
      }

      let leaf = &leaves[reader_index];
      self.current_doc_base = leaf.doc_base as i32;
      self.current_values = leaf.reader().get_binary_doc_values(&self.field)?;
      self.next_leaf = reader_index + 1;

      if self.current_values.is_none() {
        return self.next_doc();
      }
    }

    let new_doc_id = self
      .current_values
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("current_values is None"))?
      .advance(target_doc_id - self.current_doc_base)?;

    if new_doc_id == NO_MORE_DOCS {
      self.current_values = None;
      self.next_doc()
    } else {
      self.doc_id = self.current_doc_base + new_doc_id;
      Ok(self.doc_id)
    }
  }

  fn cost(&self) -> Result<i64> {
    Ok(0)
  }
}
impl<IRC> BinaryDocValues for BinaryDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
  type Value<'a>
    = <LRBinaryDocValues<IRC::LeafReader> as BinaryDocValues>::Value<'a>
  where
    Self: 'a;

  fn binary_value(&self) -> Result<Self::Value<'_>> {
    match self.current_values {
      Some(ref values) => values.binary_value(),
      None => Err(LuceneError::illegal_state("current_values is none")),
    }
  }
}
pub struct SortedNumericDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
  next_leaf: usize,
  current_values_index: Option<usize>,
  values: Vec<
    SortedNumericDocValuesEnum2<
      SingletonSortedNumericDocValues<EmptyNumeric>,
      LRSortedNumericDocValues<IRC::LeafReader>,
    >,
  >,
  reader: IRC,
  doc_id: i32,
  current_doc_base: i32,
  final_total_cost: i64,
}
impl<IRC> SortedNumericDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
  pub fn new(
    reader: IRC,
    values: Vec<
      SortedNumericDocValuesEnum2<
        SingletonSortedNumericDocValues<EmptyNumeric>,
        LRSortedNumericDocValues<IRC::LeafReader>,
      >,
    >,
    total_cost: i64,
  ) -> Self {
    Self {
      next_leaf: 0,
      current_values_index: None,
      values,
      reader,
      doc_id: -1,
      current_doc_base: 0,
      final_total_cost: total_cost,
    }
  }
}
impl<IRC> DocValuesIterator for SortedNumericDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
  fn advance_exact(&mut self, target_doc_id: i32) -> Result<bool> {
    let leaves = self.reader.leaves()?;
    if target_doc_id < self.doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "can only advance beyond current document: on docID={} but targetDocID={}",
        self.doc_id, target_doc_id
      )));
    }

    let reader_index = ReaderUtil::sub_index_with_leaves(target_doc_id, leaves);

    if reader_index >= self.next_leaf {
      if reader_index == leaves.len() {
        return Err(LuceneError::illegal_argument(format!(
          "Out of range: {}",
          target_doc_id
        )));
      }

      let leaf = &leaves[reader_index];
      self.current_doc_base = leaf.doc_base as i32;
      self.current_values_index = Some(reader_index);
      self.next_leaf = reader_index + 1;
    }

    self.doc_id = target_doc_id;
    match self.current_values_index {
      None => Ok(false),
      Some(current_values) => {
        let current_values = &mut self.values[current_values];
        current_values.advance_exact(target_doc_id - self.current_doc_base)
      },
    }
  }
}
impl<IRC> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for SortedNumericDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
}
impl<IRC> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for SortedNumericDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
}

impl<IRC> DocIdSetIterator for SortedNumericDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
  fn doc_id(&self) -> i32 {
    self.doc_id
  }

  fn next_doc(&mut self) -> Result<i32> {
    let leaves = self.reader.leaves()?;
    loop {
      if self.current_values_index.is_none() {
        if self.next_leaf == leaves.len() {
          self.doc_id = NO_MORE_DOCS;
          return Ok(self.doc_id);
        }

        let leaf = &leaves[self.next_leaf];
        self.current_doc_base = leaf.doc_base as i32;
        self.current_values_index = Some(self.next_leaf);
        self.next_leaf += 1;
      }

      let idx = self
        .current_values_index
        .ok_or_else(|| LuceneError::illegal_state("current_values is None"))?;
      let new_doc = self.values[idx].next_doc()?;

      if new_doc == NO_MORE_DOCS {
        self.current_values_index = None;
      } else {
        self.doc_id = self.current_doc_base + new_doc;
        return Ok(self.doc_id);
      }
    }
  }

  fn advance(&mut self, target_doc_id: i32) -> Result<i32> {
    let leaves = self.reader.leaves()?;
    if target_doc_id <= self.doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "can only advance beyond current document: on docID={} but targetDocID={}",
        self.doc_id, target_doc_id
      )));
    }

    let reader_index = ReaderUtil::sub_index_with_leaves(target_doc_id, leaves);

    if reader_index >= self.next_leaf {
      if reader_index == leaves.len() {
        self.current_values_index = None;
        self.doc_id = NO_MORE_DOCS;
        return Ok(self.doc_id);
      }

      let leaf = &leaves[reader_index];
      self.current_doc_base = leaf.doc_base as i32;
      self.current_values_index = Some(reader_index);
      self.next_leaf = reader_index + 1;
    }

    let idx = self
      .current_values_index
      .ok_or_else(|| LuceneError::illegal_state("current_values is None"))?;
    let new_doc = self.values[idx].advance(target_doc_id - self.current_doc_base)?;

    if new_doc == NO_MORE_DOCS {
      self.current_values_index = None;
      self.next_doc()
    } else {
      self.doc_id = self.current_doc_base + new_doc;
      Ok(self.doc_id)
    }
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.final_total_cost)
  }
}
impl<IRC> SortedNumericDocValues for SortedNumericDocValuesImpl<IRC>
where
  IRC: IndexReaderContext,
{
  fn doc_value_count(&mut self) -> Result<i32> {
    match self.current_values_index {
      Some(ref v) => self.values[*v].doc_value_count(),
      None => Err(LuceneError::illegal_state("current_values is none")),
    }
  }

  fn next_value(&mut self) -> Result<i64> {
    match self.current_values_index {
      Some(ref v) => self.values[*v].next_value(),
      None => Err(LuceneError::illegal_state("current_values is none")),
    }
  }

  type NumericDocValues = DummyNumericDocValues;
}
