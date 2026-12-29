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
use crate::core::document::field::FieldDataEnum::Dummy;
use crate::core::document::field::{Field, FieldBase, FieldDataEnum};
use crate::core::document::field_type::FieldType;
use crate::core::document::invertable_field::InvertableType;
use crate::core::document::range_field_query::{QueryType, RangeFieldQuery, RangeFieldQueryBase};
use crate::core::index::BinaryValueEnum;
use crate::core::index::BytesRef;
use crate::core::index::indexable_field::{
  IndexableField, IndexingTokenStream, ReusedIndexingTokenStream,
};
use crate::core::index::indexable_field_type::IndexableFieldType;
use crate::core::util::CoreHelper;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::Number;
use crate::core::util::numeric_utils::NumericUtils;
use std::borrow::Cow;
use std::fmt;
/// Indexes up to four dimensions of `f64` ranges as pairs of lower and upper
/// bounds. One dimension describes an interval, two a rectangle, three a box
/// and four a hyperrectangle represented by eight numbers.
///
/// A document can have several ranges for the same field. Use `f64::NEG_INFINITY`
/// or `f64::INFINITY` for an open end. Choose [`Self::new_intersects_query`],
/// [`Self::new_within_query`], [`Self::new_contains_query`] or
/// [`Self::new_crosses_query`] for the required spatial relation.
pub struct DoubleRange {
  parent_field: Field,
}
/// Each `f64` range bound occupies 8 bytes.
pub const BYTES: usize = std::mem::size_of::<f64>();

impl DoubleRange {
  /// Creates a field from one to four lower and upper bounds. Both inputs
  /// must have the same length and each minimum must be at most its maximum.
  /// Lower and upper bounds may independently use arrays, vectors, or slices.
  pub fn new<T, L, U>(name: T, min: L, max: U) -> Result<Self>
  where
    T: Into<Cow<'static, str>>,
    L: AsRef<[f64]>,
    U: AsRef<[f64]>,
  {
    let min = min.as_ref();
    let field_type = Self::get_type(min.len())?;
    let mut parent_field = Field::new(name, Dummy(()), field_type);
    Self::set_range_values_internal(&mut parent_field, min, max.as_ref())?;
    Ok(DoubleRange { parent_field })
  }

  /// Configures two indexed point dimensions for each range dimension.
  fn get_type(dimensions: usize) -> Result<FieldType> {
    if dimensions > 4 {
      return Err(LuceneError::illegal_argument(
        "DoubleRange does not support greater than 4 dimensions",
      ));
    }
    let mut ft = FieldType::new();
    // Each logical dimension contributes two point dimensions, one per bound.
    ft.set_dimensions(dimensions * 2, BYTES)?;
    ft.freeze();
    Ok(ft)
  }

  /// Updates the range using independently supplied arrays, vectors, or slices.
  pub fn set_range_values<L, U>(&mut self, min: L, max: U) -> Result<()>
  where
    L: AsRef<[f64]>,
    U: AsRef<[f64]>,
  {
    Self::set_range_values_internal(&mut self.parent_field, min.as_ref(), max.as_ref())
  }

  fn set_range_values_internal(parent_field: &mut Field, min: &[f64], max: &[f64]) -> Result<()> {
    check_args(min, max)?;

    let dims = parent_field.field_type().point_dimension_count();
    if min.len() * 2 != dims || max.len() * 2 != dims {
      return Err(LuceneError::illegal_argument(format!(
        "field (name={}) uses {} dimensions; cannot change to (incoming) {} dimensions",
        parent_field.name(),
        dims / 2,
        min.len()
      )));
    }

    let bytes = match &mut parent_field.fields_data {
      FieldDataEnum::Binary(b) => &mut b.bytes,
      FieldDataEnum::Dummy(_) => {
        let new_bytes = vec![0u8; BYTES * 2 * min.len()];
        parent_field.fields_data = BytesRef::from_bytes(new_bytes).into();
        match &mut parent_field.fields_data {
          FieldDataEnum::Binary(b) => &mut b.bytes,
          _ => return Err(LuceneError::illegal_state("should not be here")),
        }
      },
      _ => Err(LuceneError::illegal_state(
        "Unsupported FieldDataEnum variant",
      ))?,
    };

    verify_and_encode(min, max, bytes)
  }

  /// Returns the lower bound at the zero-based dimension index.
  /// An index outside the range of dimensions returns an error.
  pub fn get_min(&self, dimension: usize) -> Result<f64> {
    CoreHelper::check_index(
      dimension,
      self.parent_field.field_type().point_dimension_count() / 2,
    )?;
    match &self.parent_field.fields_data {
      FieldDataEnum::Binary(b) => Ok(decode_min(&b.bytes, dimension)),
      _ => Err(LuceneError::illegal_argument(
        "Unsupported FieldDataEnum variant",
      )),
    }
  }

  /// Returns the upper bound at the zero-based dimension index.
  /// An index outside the range of dimensions returns an error.
  pub fn get_max(&self, dimension: usize) -> Result<f64> {
    CoreHelper::check_index(
      dimension,
      self.parent_field.field_type().point_dimension_count() / 2,
    )?;
    match &self.parent_field.fields_data {
      FieldDataEnum::Binary(b) => Ok(decode_max(&b.bytes, dimension)),
      _ => Err(LuceneError::illegal_argument(
        "Unsupported FieldDataEnum variant",
      )),
    }
  }

  /// Create a query for matching indexed ranges that intersect the defined range.
  ///
  /// # Parameters
  /// - `field`: field name.
  /// - `min`: array of min values. Accepts `f64::NEG_INFINITY`.
  /// - `max`: array of max values. Accepts `f64::INFINITY`.
  ///
  /// # Returns
  /// Query for matching intersecting ranges (overlap, within, or contains).
  ///
  /// # Errors
  /// Returns an error if `min` or `max` is invalid.
  pub fn new_intersects_query<T, L, U>(field: T, min: L, max: U) -> Result<RangeFieldQuery>
  where
    T: Into<String>,
    L: AsRef<[f64]>,
    U: AsRef<[f64]>,
  {
    Self::new_relation_query(field, min, max, QueryType::Intersects)
  }

  /// Create a query for matching indexed ranges that contain the defined range.
  ///
  /// # Parameters
  /// - `field`: field name.
  /// - `min`: array of min values. Accepts `BitUtil::F64_MIN_VALUE`.
  /// - `max`: array of max values. Accepts `f64::MAX`.
  ///
  /// # Returns
  /// Query for matching ranges that contain the defined range.
  ///
  /// # Errors
  /// Returns an error if `min` or `max` is invalid.
  pub fn new_contains_query<T, L, U>(field: T, min: L, max: U) -> Result<RangeFieldQuery>
  where
    T: Into<String>,
    L: AsRef<[f64]>,
    U: AsRef<[f64]>,
  {
    Self::new_relation_query(field, min, max, QueryType::Contains)
  }

  /// Create a query for matching indexed ranges that are within the defined range.
  ///
  /// # Parameters
  /// - `field`: field name.
  /// - `min`: array of min values. Accepts `BitUtil::F64_MIN_VALUE`.
  /// - `max`: array of max values. Accepts `f64::MAX`.
  ///
  /// # Returns
  /// Query for matching ranges within the defined range.
  ///
  /// # Errors
  /// Returns an error if `min` or `max` is invalid.
  pub fn new_within_query<T, L, U>(field: T, min: L, max: U) -> Result<RangeFieldQuery>
  where
    T: Into<String>,
    L: AsRef<[f64]>,
    U: AsRef<[f64]>,
  {
    Self::new_relation_query(field, min, max, QueryType::Within)
  }

  /// Create a query for matching indexed ranges that cross the defined range. A cross relation is
  /// any set of ranges that are not disjoint and not wholly contained by the query. Effectively,
  /// it is the complement of union(WITHIN, DISJOINT).
  ///
  /// # Parameters
  /// - `field`: field name.
  /// - `min`: array of min values. Accepts `BitUtil::F64_MIN_VALUE`.
  /// - `max`: array of max values. Accepts `f64::MAX`.
  ///
  /// # Returns
  /// Query for matching ranges that cross the defined range.
  ///
  /// # Errors
  /// Returns an error if `min` or `max` is invalid.
  pub fn new_crosses_query<T, L, U>(field: T, min: L, max: U) -> Result<RangeFieldQuery>
  where
    T: Into<String>,
    L: AsRef<[f64]>,
    U: AsRef<[f64]>,
  {
    Self::new_relation_query(field, min, max, QueryType::Crosses)
  }

  /// Helper method for creating the desired relational query.
  fn new_relation_query<T, L, U>(
    field: T,
    min: L,
    max: U,
    relation: QueryType,
  ) -> Result<RangeFieldQuery>
  where
    T: Into<String>,
    L: AsRef<[f64]>,
    U: AsRef<[f64]>,
  {
    let min = min.as_ref();
    let max = max.as_ref();
    check_args(min, max)?;
    RangeFieldQuery::new(
      field.into(),
      encode_range(min, max)?,
      min.len(),
      relation,
      DoubleRangeFieldQuery,
    )
  }
}

impl FieldBase for DoubleRange {}

impl IndexableField for DoubleRange {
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
    todo!()
  }

  fn numeric_value(&self) -> Result<Option<Number>> {
    Err(LuceneError::illegal_argument(
      "cannot convert DoubleRange to a single numeric value",
    ))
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

impl fmt::Display for DoubleRange {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "DoubleRange <{}: ", self.parent_field.name())?;

    let dims = self.parent_field.field_type().point_dimension_count() / 2;

    match &self.parent_field.fields_data {
      FieldDataEnum::Binary(bytes) => {
        for dim in 0..dims {
          if dim > 0 {
            write!(f, " ")?;
          }
          let min = decode_min(&bytes.bytes, dim);
          let max = decode_max(&bytes.bytes, dim);
          write!(f, "[{} : {}]", min, max)?;
        }
      },
      _ => {
        write!(f, "Unsupported FieldDataEnum variant")?;
      },
    }

    write!(f, ">")
  }
}

/// Validates the arguments.
fn check_args(min: &[f64], max: &[f64]) -> Result<()> {
  if min.is_empty() || max.is_empty() {
    return Err(LuceneError::illegal_argument(
      "min/max range values cannot be null or empty",
    ));
  }
  if min.len() != max.len() {
    return Err(LuceneError::illegal_argument("min/max ranges must agree"));
  }
  if min.len() > 4 {
    return Err(LuceneError::illegal_argument(
      "DoubleRange does not support greater than 4 dimensions",
    ));
  }
  Ok(())
}

/// Encodes the min, max ranges into a byte array.
pub(crate) fn encode_range(min: &[f64], max: &[f64]) -> Result<Vec<u8>> {
  check_args(min, max)?;
  let mut bytes = vec![0u8; BYTES * 2 * min.len()];
  verify_and_encode(min, max, &mut bytes)?;
  Ok(bytes)
}

/// Encodes the ranges into a sortable byte array (`f64::NAN` not allowed).
///
/// Example for 4 dimensions (8 bytes per dimension value):
/// minD1 ... minD4 | maxD1 ... maxD4
pub fn verify_and_encode(min: &[f64], max: &[f64], bytes: &mut [u8]) -> Result<()> {
  for d in 0..min.len() {
    let i = d * BYTES;
    let j = min.len() * BYTES + d * BYTES;

    if min[d].is_nan() {
      return Err(LuceneError::illegal_argument(
        "invalid min value (NaN) in DoubleRange",
      ));
    }
    if max[d].is_nan() {
      return Err(LuceneError::illegal_argument(
        "invalid max value (NaN) in DoubleRange",
      ));
    }
    if min[d] > max[d] {
      return Err(LuceneError::illegal_argument(format!(
        "min value ({}) is greater than max value ({})",
        min[d], max[d]
      )));
    }

    encode(min[d], bytes, i);
    encode(max[d], bytes, j);
  }

  Ok(())
}

/// Encodes the given value into the byte array at the defined offset.
fn encode(val: f64, bytes: &mut [u8], offset: usize) {
  NumericUtils::long_to_sortable_bytes(NumericUtils::double_to_sortable_long(val), bytes, offset);
}

/// Decodes one lower bound from the first half of the packed range.
fn decode_min(bytes: &[u8], dimension: usize) -> f64 {
  let offset = dimension * BYTES;
  NumericUtils::sortable_long_to_double(NumericUtils::sortable_bytes_to_long(bytes, offset))
}

/// Decodes one upper bound from the second half of the packed range.
fn decode_max(bytes: &[u8], dimension: usize) -> f64 {
  let offset = bytes.len() / 2 + dimension * BYTES;
  NumericUtils::sortable_long_to_double(NumericUtils::sortable_bytes_to_long(bytes, offset))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DoubleRangeFieldQuery;

impl RangeFieldQueryBase for DoubleRangeFieldQuery {
  fn to_string(&self, value: &[u8], dimension: usize) -> Result<String> {
    Ok(to_string(value, dimension))
  }
}

fn to_string(ranges: &[u8], dimension: usize) -> String {
  format!(
    "[{} : {}]",
    decode_min(ranges, dimension),
    decode_max(ranges, dimension)
  )
}
