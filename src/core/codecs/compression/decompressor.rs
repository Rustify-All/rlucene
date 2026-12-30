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
use crate::core::index::BytesRef;
use crate::core::store::DataInput;
use crate::core::util::error::lucene_error::Result;

/// A decompressor.
pub trait Decompressor: Clone {
  /// Decodes the range `offset..offset + length` of the original data from
  /// `input`. The range must fit within `original_length` uncompressed bytes.
  ///
  /// The decoder can skip blocks outside the range or decompress additional
  /// bytes as needed. It may resize the destination's backing buffer. On
  /// success, `bytes.offset` locates the result within that buffer and
  /// `bytes.length` equals `length`.
  fn decompress<DI>(
    &mut self,
    input: &mut DI,
    original_length: i32,
    offset: i32,
    length: i32,
    bytes: &mut BytesRef<Vec<u8>>,
  ) -> Result<()>
  where
    DI: DataInput;
}
