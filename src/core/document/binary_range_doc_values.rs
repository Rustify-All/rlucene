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
use crate::core::index::BytesRefValue;
use crate::core::index::binary_doc_values::BinaryDocValues;
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::util::CoreHelper;
use crate::core::util::error::lucene_error::Result;

/// Reads one packed range for each document with binary doc values.
/// The first half contains the lower bounds and the second the upper bounds.
pub struct BinaryRangeDocValues<T> {
  in_: T,
  packed_value: Vec<u8>,
  num_dims: usize,
  num_bytes_per_dimension: usize,
  doc_id: i32,
}

impl<T: BinaryDocValues> BinaryRangeDocValues<T> {
  /// Wraps `inner` with a reusable buffer for `num_dims` dimensions.
  /// `num_bytes_per_dimension` is the encoded width of a single bound.
  /// The full range occupies `2 * num_dims * num_bytes_per_dimension` bytes.
  pub fn new(inner: T, num_dims: usize, num_bytes_per_dimension: usize) -> Self {
    let packed_value = vec![0u8; 2 * num_dims * num_bytes_per_dimension];
    Self {
      in_: inner,
      packed_value,
      num_dims,
      num_bytes_per_dimension,
      doc_id: -1,
    }
  }

  /// Borrows the current packed range. Use only after an advance that
  /// found a value. A failed exact lookup leaves the buffer unchanged.
  pub fn get_packed_value(&self) -> &[u8] {
    &self.packed_value
  }

  fn decode_ranges(&mut self) -> Result<()> {
    let value = self.in_.binary_value()?;
    let bytes_ref = value.as_bytes_ref();
    // Reuse the packed buffer. All doc values for this field have the same encoded length.
    let len = 2 * self.num_dims * self.num_bytes_per_dimension;
    CoreHelper::check_from_index_size(bytes_ref.offset, len, bytes_ref.bytes.len())?;
    self
      .packed_value
      .copy_from_slice(&bytes_ref.bytes[bytes_ref.offset..bytes_ref.offset + len]);
    Ok(())
  }
}

impl<T: BinaryDocValues> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for BinaryRangeDocValues<T>
{
}
impl<T: BinaryDocValues> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for BinaryRangeDocValues<T>
{
}

impl<T: BinaryDocValues> DocIdSetIterator for BinaryRangeDocValues<T> {
  fn doc_id(&self) -> i32 {
    self.in_.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.doc_id = self.in_.next_doc()?;
    if self.doc_id != NO_MORE_DOCS {
      self.decode_ranges()?;
    }
    Ok(self.doc_id)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    let res = self.in_.advance(target)?;
    if res != NO_MORE_DOCS {
      self.decode_ranges()?;
    }
    Ok(res)
  }

  fn cost(&self) -> Result<i64> {
    self.in_.cost()
  }
}

impl<T: BinaryDocValues> DocValuesIterator for BinaryRangeDocValues<T> {
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    let res = self.in_.advance_exact(target)?;
    if res {
      self.decode_ranges()?;
    }
    Ok(res)
  }
}

impl<T: BinaryDocValues> BinaryDocValues for BinaryRangeDocValues<T> {
  type Value<'a>
    = T::Value<'a>
  where
    Self: 'a;

  fn binary_value(&self) -> Result<Self::Value<'_>> {
    self.in_.binary_value()
  }
}
