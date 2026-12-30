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
use std::io::Cursor;

use crate::core::store::IndexInput;
use crate::core::store::random_access_input::RandomAccessInput;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;

/// Backend operations used by a buffered index input.
pub trait BufferedIndexInputBase: crate::core::util::clone::TryClone + CloseableRef {
  /// Prepares or validates a seek to `pos`. The next [`Self::read_internal`]
  /// receives an explicit file position, allowing positional backends to
  /// perform only a bounds check here.
  fn seek_internal(&self, pos: usize) -> Result<()>;
  /// Reads `len` bytes at `file_pointer` into `b` at its current cursor position
  /// and advances the destination cursor. The caller supplies enough space.
  fn read_internal(&self, b: &mut Cursor<Vec<u8>>, len: usize, file_pointer: usize) -> Result<()>;

  /// A buffered view of a portion of this file.
  type Slice: IndexInput + RandomAccessInput;
  /// Creates a view of `length` bytes at `offset`, starting at position zero.
  /// Avoid adding a second buffer when the underlying input already buffers reads.
  fn slice(&self, slice_description: &str, offset: usize, length: usize) -> Result<Self::Slice>;

  /// The number of bytes in the file.
  fn length(&self) -> usize;
}
