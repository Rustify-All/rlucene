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

use crate::core::store::data_input_ext::DataInputExt;
use std::any::type_name;
use std::fmt::{Display, Formatter};

use crate::core::store::data_input::DataInput;
use crate::core::util::TryIntoInt;
use crate::core::util::access::ByteSource;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::group_vint_util::GroupVIntUtil;

/// [`DataInput`] backed by a byte array.
///
/// # Warning
/// Reads rely on slice indexing and do not check the logical end of the input.
/// Reading past the backing bytes panics instead of returning an EOF error.
///
/// # Note
/// This is an experimental API.
#[derive(Default)]
pub struct ByteArrayDataInput<B>
// The byte source can own its storage or borrow it. The logical range is
// tracked separately by the absolute position and exclusive limit.
{
  pub(crate) bytes: B,
  pos: usize,
  limit: usize,
}
impl<B> ByteArrayDataInput<B>
where
  B: Default,
{
  pub fn new() -> Self {
    Self::default()
  }
}

impl<B> ByteArrayDataInput<B>
where
  B: ByteSource,
{
  pub fn with_bytes(bytes: B) -> Self {
    let len = bytes.as_slice().len();
    Self::with_range(bytes, 0, len)
  }
}

impl<B> ByteArrayDataInput<B> {
  pub fn with_range(bytes: B, offset: usize, length: usize) -> Self {
    Self {
      bytes,
      pos: offset,
      limit: offset + length,
    }
  }

  pub fn reset_meta(&mut self, offset: usize, length: usize) {
    self.pos = offset;
    self.limit = offset + length;
  }
  pub fn reset_with_range(&mut self, bytes: B, offset: usize, length: usize) {
    self.bytes = bytes;
    self.pos = offset;
    self.limit = offset + length;
  }
  /// Resets the position to zero, even if the last reset used a nonzero offset.
  /// In that case this moves the cursor before the start of the selected range.
  pub fn rewind(&mut self) {
    self.pos = 0;
  }

  pub fn get_position(&self) -> usize {
    self.pos
  }
  pub fn set_position(&mut self, pos: usize) {
    self.pos = pos;
  }
  pub fn length(&self) -> usize {
    self.limit
  }
  pub fn eof(&self) -> bool {
    self.pos == self.limit
  }
}

impl<B> Display for ByteArrayDataInput<B> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    let address = self as *const Self as usize;
    write!(f, "{}@{:x}", type_name::<Self>(), address)
  }
}

impl<B> crate::core::util::close::Closeable for ByteArrayDataInput<B> {}

impl<B> DataInput for ByteArrayDataInput<B>
where
  B: ByteSource,
{
  // Indexing beyond the backing slice panics. Callers must check the limit.
  fn read_byte(&mut self) -> Result<u8> {
    let bytes = self.bytes.as_slice();
    let pos = self.pos;
    self.pos += 1;
    Ok(bytes[pos])
  }

  fn get_bytes<'a>(&'a mut self, len: usize) -> Result<std::borrow::Cow<'a, [u8]>> {
    let bytes = &self.bytes.as_slice()[self.pos..self.pos + len];
    self.pos += len;
    Ok(std::borrow::Cow::Borrowed(bytes))
  }

  // As with a single byte, an out-of-range read panics at the slice operation.
  fn read_bytes(&mut self, b: &mut [u8], offset: usize, len: usize) -> Result<()> {
    let copy_source = &self.bytes.as_slice()[self.pos..self.pos + len];
    b[offset..][..copy_source.len()].copy_from_slice(copy_source);
    self.pos += len;
    Ok(())
  }

  fn read_short(&mut self) -> Result<i16> {
    let pos = self.pos;
    self.pos += BitUtil::SHORT_BYTES;
    Ok(BitUtil::get_i16_le(self.bytes.as_slice(), pos))
  }

  fn read_int(&mut self) -> Result<i32> {
    let pos = self.pos;
    self.pos += BitUtil::INT_BYTES;
    Ok(BitUtil::get_i32_le(self.bytes.as_slice(), pos))
  }

  fn read_group_vint(&mut self, dst: &mut [i32], offset: usize) -> Result<()> {
    GroupVIntUtil::read_group_vint_i32(self, dst, offset)
  }

  fn read_long(&mut self) -> Result<i64> {
    let pos = self.pos;
    self.pos += BitUtil::LONG_BYTES;
    Ok(BitUtil::get_i64_le(self.bytes.as_slice(), pos))
  }

  fn skip_bytes(&mut self, num_bytes: i64) -> Result<()> {
    let num_bytes: usize = num_bytes.try_convert()?;
    self.pos += num_bytes;
    Ok(())
  }
}

impl<B> DataInputExt for ByteArrayDataInput<B> where B: ByteSource {}
