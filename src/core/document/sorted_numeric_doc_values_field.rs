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
use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::document::field::{Field, FieldBase, FieldDataEnum};
use crate::core::document::field_type::FieldType;
use crate::core::document::invertable_field::InvertableType;
use crate::core::document::sorted_numeric_doc_values_range_query::SortedNumericDocValuesRangeQuery;
use crate::core::document::sorted_numeric_doc_values_set_query::SortedNumericDocValuesSetQuery;
use crate::core::index::BinaryValueEnum;
use crate::core::index::BytesRef;
use crate::core::index::doc_values_skip_index_type::DocValuesSkipIndexType;
use crate::core::index::doc_values_type::DocValuesType;
use crate::core::index::indexable_field::{
  IndexableField, IndexingTokenStream, ReusedIndexingTokenStream,
};
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::Number;
use std::borrow::Cow;
use std::fmt::{Display, Formatter};
use std::sync::LazyLock;

/// Frozen type for sorted numeric doc values without a skip index.
static TYPE: LazyLock<FieldType> = LazyLock::new(|| {
  let mut ft = FieldType::new();
  expect_invariant!(
    ft.set_doc_values_type(DocValuesType::SortedNumeric),
    "the built-in sorted-numeric doc-values field type is mutable and unfrozen"
  );
  ft.freeze();
  ft
});

static INDEXED_TYPE: LazyLock<FieldType> = LazyLock::new(|| {
  let mut ft = expect_invariant!(
    FieldType::from_ref(&*TYPE),
    "the built-in sorted-numeric doc-values field type can be copied"
  );
  expect_invariant!(
    ft.set_doc_values_skip_index_type(DocValuesSkipIndexType::Range),
    "the copied sorted-numeric doc-values field type is mutable and unfrozen"
  );
  ft.freeze();
  ft
});

/// Stores one or more `i64` values per document for scoring, sorting or
/// retrieval. Add a separate [`StoredField`](super::stored_field::StoredField)
/// if the value should also be stored.
///
/// Use [`NumericUtils`](crate::core::util::numeric_utils::NumericUtils) to preserve
/// floating-point sort order. Convert `f64` with `double_to_sortable_long`
/// and `f32` with `float_to_sortable_int`, widening the latter to `i64`.
///
/// ```rust
/// use rlucene::core::document::{
///     document::Document, sorted_numeric_doc_values_field::SortedNumericDocValuesField,
/// };
/// use rlucene::core::util::numeric_utils::NumericUtils;
///
/// let mut document = Document::new();
/// document.add(SortedNumericDocValuesField::new("count", 5));
/// document.add(SortedNumericDocValuesField::new("count", 14));
/// let value = NumericUtils::float_to_sortable_int(-5.3);
/// document.add(SortedNumericDocValuesField::new("temperature", i64::from(value)));
/// ```
pub struct SortedNumericDocValuesField {
  parent_field: Field,
}

impl SortedNumericDocValuesField {
  /// Creates a new sorted numeric DocValues field.
  pub fn new<T>(name: T, value: i64) -> Self
  where
    T: Into<Cow<'static, str>>,
  {
    Self::with_type(name, value, TYPE.clone())
  }

  /// Creates a new sorted numeric DocValues field that also creates a skip index.
  pub fn indexed_field<T>(name: T, value: i64) -> Self
  where
    T: Into<Cow<'static, str>>,
  {
    Self::with_type(name, value, INDEXED_TYPE.clone())
  }

  pub fn with_type<T>(name: T, value: i64, field_type: FieldType) -> Self
  where
    T: Into<Cow<'static, str>>,
  {
    let parent_field = Field::new(name, value, field_type);
    Self { parent_field }
  }
  /// Matches documents with a value in `lower_value..=upper_value`, including
  /// both endpoints. Also works with single-valued `NumericDocValuesField`s.
  /// For an open end, use `i64::MIN` or `i64::MAX`. To exclude an endpoint,
  /// use `checked_add(1)` for the lower bound or `checked_sub(1)` for the upper
  /// bound. Overflow means the requested interval is empty.
  ///
  /// Advancing directly to the next match can be slow. Combine this query
  /// with a selective clause, or use an `IndexOrDocValuesQuery` with a point
  /// query such as [`LongPoint::new_range_query`](super::long_point::LongPoint::new_range_query).
  /// The numeric field types `IntField`, `LongField`, `FloatField` and
  /// `DoubleField` provide range queries combining these approaches.
  pub fn new_slow_range_query<T>(
    field: T,
    lower_value: i64,
    upper_value: i64,
  ) -> SortedNumericDocValuesRangeQuery
  where
    T: Into<String>,
  {
    let field = field.into();
    SortedNumericDocValuesRangeQuery::new(field, lower_value, upper_value)
  }
  /// Matches any of the specified values. Like [`Self::new_slow_range_query`],
  /// this works best alongside a selective query or a point query.
  /// Accepts an owned vector, array, or borrowed slice of values.
  pub fn new_slow_set_query<T, V>(field: T, values: V) -> Result<SortedNumericDocValuesSetQuery>
  where
    T: Into<String>,
    V: Into<Vec<i64>>,
  {
    let field = field.into();
    SortedNumericDocValuesSetQuery::new(field, values.into())
  }
}

impl Display for SortedNumericDocValuesField {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    self.parent_field.fmt(f)
  }
}

impl FieldBase for SortedNumericDocValuesField {
  fn set_long_value(&mut self, value: i64) -> Result<()> {
    self.parent_field.set_long_value(value)
  }
}

impl IndexableField for SortedNumericDocValuesField {
  fn name(&self) -> &str {
    self.parent_field.name()
  }

  type FieldType<'a>
    = &'a FieldType
  where
    Self: 'a;

  fn field_type(&self) -> Self::FieldType<'_> {
    self.parent_field.field_type()
  }
  fn token_stream<'a, A>(
    &'a mut self,
    analyzer: &'a A,
    reuse_token_stream: &'a mut Option<ReusedIndexingTokenStream>,
  ) -> Result<IndexingTokenStream<'a>>
  where
    A: Analyzer,
  {
    self.parent_field.token_stream(analyzer, reuse_token_stream)
  }

  fn binary_value(&self) -> Result<Option<BinaryValueEnum<'_>>> {
    self.parent_field.binary_value()
  }

  fn take_binary_value(&mut self) -> Result<Option<BytesRef<Vec<u8>>>> {
    self.parent_field.take_binary_value()
  }

  fn string_value(&self) -> Result<Option<Cow<'_, str>>> {
    self.parent_field.string_value()
  }

  fn take_string_value(&mut self) -> Result<Option<String>> {
    self.parent_field.take_string_value()
  }

  fn take_reader_value(&mut self) -> Result<Option<ReaderEnum>> {
    self.parent_field.take_reader_value()
  }

  fn numeric_value(&self) -> Result<Option<Number>> {
    self.parent_field.numeric_value()
  }

  type StoredValue<'a>
    = &'a FieldDataEnum
  where
    Self: 'a;

  fn stored_value(&self) -> Result<Option<Self::StoredValue<'_>>> {
    self.parent_field.stored_value()
  }

  fn invertable_type(&self) -> &InvertableType {
    self.parent_field.invertable_type()
  }
}
