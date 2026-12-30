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

use crate::core::store::IndexInput;
use crate::core::util::bkd::heap_point_reader::HeapPointReader;
use crate::core::util::bkd::heap_point_write::HeapPointValue;
use crate::core::util::bkd::offline_point_reader::OfflinePointReader;
use crate::core::util::bkd::point_value::{PointValue, PointValueRef};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// One-pass iterator over a range of points stored in memory or on disk.
pub(crate) trait PointReader: Closeable {
  /// Advances the iterator.
  ///
  /// Returns `Ok(true)` if there is another point available,
  /// or `Ok(false)` if iteration is complete.
  ///
  /// # Errors
  ///
  /// Propagates errors encountered while reading the next point.
  fn next(&mut self) -> Result<bool>;

  /// Point representation, which may borrow from the reader.
  type Value<'a>: PointValue
  where
    Self: 'a;
  /// Returns the current point after a successful call to [`Self::next`].
  fn point_value(&mut self) -> Result<Self::Value<'_>>;
}

pub enum PointReaderEnum<I>
where
  I: IndexInput,
{
  Offline(OfflinePointReader<I>),
  Heap(HeapPointReader),
}
impl<I> PointReaderEnum<I>
where
  I: IndexInput,
{
  pub fn remove_points(&mut self) -> Option<HeapPointValue> {
    match self {
      PointReaderEnum::Offline(_) => None,
      PointReaderEnum::Heap(heap) => heap.remove_points(),
    }
  }
}
impl<I> Closeable for PointReaderEnum<I>
where
  I: IndexInput,
{
  fn close(&mut self) -> Result<()> {
    match self {
      PointReaderEnum::Offline(offline) => offline.close(),
      PointReaderEnum::Heap(heap) => heap.close(),
    }
  }
}
impl<I> PointReader for PointReaderEnum<I>
where
  I: IndexInput,
{
  fn next(&mut self) -> Result<bool> {
    match self {
      PointReaderEnum::Offline(offline) => offline.next(),
      PointReaderEnum::Heap(heap) => heap.next(),
    }
  }

  type Value<'a>
    = PointValueRef<'a>
  where
    Self: 'a;

  fn point_value(&mut self) -> Result<Self::Value<'_>> {
    match self {
      PointReaderEnum::Offline(offline) => Ok(PointValueRef::Offline(offline.point_value()?)),
      PointReaderEnum::Heap(heap) => Ok(PointValueRef::Heap(heap.point_value()?)),
    }
  }
}
