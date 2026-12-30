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
use std::sync::Arc;

use crate::core::index::BytesRef;
use crate::core::index::doc_values_field_updates::{
  AbstractIterator, AbstractIteratorBase, DocValuesFieldInnerIter, DocValuesFieldIterator,
  DocValuesFieldIteratorEnum, DocValuesFieldUpdatesBase, PAGE_SIZE,
  SingleValueDocValuesFieldUpdatesBase,
};
use crate::core::index::doc_values_type::DocValuesType;
use crate::core::util::access::ByteSource;
use crate::core::util::accountable::Accountable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::long_values::LongValues;
use crate::core::util::packed::PackedInts;
use crate::core::util::packed::abstract_paged_mutable::{
  AbstractPagedMutable, AbstractPagedMutableBaseEnum,
};
use crate::core::util::packed::paged_growable_writer::PagedGrowableWriter;
use crate::core::util::packed::paged_mutable::PagedMutable;
use std::mem::size_of_val;

/// Buffers numeric DocValues updates for one field. The shared update machinery
/// tracks document IDs while this buffer holds values at the corresponding indices.
pub(crate) struct NumericDocValuesFieldUpdates {
  values: AbstractPagedMutable<AbstractPagedMutableBaseEnum>,
  min_value: i64,

  values_iter: Option<Arc<AbstractPagedMutable<AbstractPagedMutableBaseEnum>>>,
}
impl NumericDocValuesFieldUpdates {
  pub(crate) fn new() -> Result<NumericDocValuesFieldUpdates> {
    let sub_reader = AbstractPagedMutableBaseEnum::GrowableWriter(
      // Updates arrive without a known value range, so grow the bit width as needed.
      PagedGrowableWriter::with_fill_page(1, PackedInts::DEFAULT),
    );
    let values = AbstractPagedMutable::new(1, PAGE_SIZE, sub_reader)?;
    Ok(NumericDocValuesFieldUpdates {
      values,
      min_value: 0,
      values_iter: None,
    })
  }
  // For a known range, store offsets from the minimum with enough bits to cover
  // the full span. Wrapping subtraction and addition preserve the bit pattern even
  // when the span exceeds i64::MAX.
  pub(crate) fn with_range(min_value: i64, max_value: i64) -> Result<NumericDocValuesFieldUpdates> {
    let bits_per_value = PackedInts::unsigned_bits_required(max_value.wrapping_sub(min_value));
    let sub_reader = AbstractPagedMutableBaseEnum::Mutable(PagedMutable::with_overhead_ratio(
      PAGE_SIZE,
      bits_per_value,
      PackedInts::DEFAULT,
    ));
    let values = AbstractPagedMutable::new(1, PAGE_SIZE, sub_reader)?;
    Ok(NumericDocValuesFieldUpdates {
      values,
      min_value,
      values_iter: None,
    })
  }
}

impl DocValuesFieldUpdatesBase for NumericDocValuesFieldUpdates {
  fn finish(&mut self) {
    self.values_iter = Some(Arc::new(self.values.take()));
  }

  fn add_value(&mut self, _doc: i32, value: i64, index: usize) -> Result<()> {
    self.values.set(index, value.wrapping_sub(self.min_value))?;
    Ok(())
  }

  fn add_byte_ref<B: ByteSource>(
    &mut self,
    _doc: i32,
    _value: &BytesRef<B>,
    _index: usize,
  ) -> Result<()> {
    Err(LuceneError::unreachable(
      "numericDocValuesFieldUpdates does not support add_byte_ref",
    ))
  }

  fn add_iterator<I>(&mut self, doc_id: i32, iterator: &I, index: usize) -> Result<()>
  where
    I: DocValuesFieldIterator,
  {
    self.add_value(doc_id, iterator.long_value()?, index)
  }

  fn iterator(
    &self,
    inner: DocValuesFieldInnerIter,
    del_gen: i64,
  ) -> Result<DocValuesFieldIteratorEnum> {
    let values_iter = self
      .values_iter
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("numeric values iterator is not initialized"))?;
    let base = AbstractIteratorNumeric::new(values_iter.clone(), 0, self.min_value);
    Ok(DocValuesFieldIteratorEnum::AbstractNumeric(
      AbstractIterator::new(inner, del_gen, base),
    ))
  }

  fn swap(&mut self, i: usize, j: usize) -> Result<()> {
    let tmp_val = self.values.get(j)?;
    let value = self.values.get(i)?;
    self.values.set(j, value)?;
    self.values.set(i, tmp_val)?;
    Ok(())
  }

  fn grow(&mut self, size: usize) -> Result<()> {
    let value_result = self.values.grow_with_size(size)?;
    if let Some(values) = value_result {
      self.values = values;
    }
    Ok(())
  }

  fn resize(&mut self, size: usize) -> Result<()> {
    self.values = self.values.resize(size)?;
    Ok(())
  }

  fn sub_type(&self) -> DocValuesType {
    DocValuesType::Numeric
  }
}

impl Accountable for NumericDocValuesFieldUpdates {
  fn ram_bytes_used(&self) -> Result<i64> {
    if let Some(values) = &self.values_iter {
      Ok((size_of_val(values.as_ref()) as i64).saturating_add(values.ram_bytes_used()?))
    } else {
      self.values.ram_bytes_used()
    }
  }
}
pub(crate) struct AbstractIteratorNumeric {
  values: Arc<AbstractPagedMutable<AbstractPagedMutableBaseEnum>>,
  value: i64,
  min_value: i64,
}
impl AbstractIteratorNumeric {
  pub(crate) fn new(
    values: Arc<AbstractPagedMutable<AbstractPagedMutableBaseEnum>>,
    value: i64,
    min_value: i64,
  ) -> Self {
    AbstractIteratorNumeric {
      values,
      value,
      min_value,
    }
  }
}
impl AbstractIteratorBase for AbstractIteratorNumeric {
  fn set(&mut self, idx: usize) -> Result<()> {
    self.value = self.values.get(idx)?.wrapping_add(self.min_value);
    Ok(())
  }

  fn long_value(&self) -> Result<i64> {
    Ok(self.value)
  }

  fn binary_value(&self) -> Result<BytesRef<&[u8]>> {
    Err(LuceneError::unsupported_operation(
      "NumericDocValuesFieldUpdatesIterator does not support binary_value",
    ))
  }
}

#[derive(Default, Clone, Copy)]
pub struct SingleValueNumericDocValuesFieldUpdates {
  value: i64,
}
impl SingleValueNumericDocValuesFieldUpdates {
  pub(crate) fn new(value: i64) -> SingleValueNumericDocValuesFieldUpdates {
    SingleValueNumericDocValuesFieldUpdates { value }
  }
}
impl SingleValueDocValuesFieldUpdatesBase for SingleValueNumericDocValuesFieldUpdates {
  fn binary_value(&self) -> Result<&BytesRef<Vec<u8>>> {
    Err(LuceneError::unreachable(
      "SingleValueNumericDocValuesFieldUpdates does not support binary_value",
    ))
  }

  fn long_value(&self) -> Result<i64> {
    Ok(self.value)
  }

  fn sub_type(&self) -> DocValuesType {
    DocValuesType::Numeric
  }
}
