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
use std::fmt;
use std::fmt::{Display, Formatter};
use std::io::Cursor;
use std::ops::Deref;
use std::rc::Rc;
use std::sync::Arc;

use byteorder::{ByteOrder, LE};

use crate::core::store::DataInput;
use crate::core::store::random_access_input::RandomAccessInput;
use crate::core::util::TryIntoInt;
use crate::core::util::accountable::Accountable;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::group_vint_util::{GroupVIntUtil, IntReader};
use crate::core::util::ram_usage_estimator::{size_of_slice, size_of_vec};
pub type ByteBuffersDataInputRef<'a> = ByteBuffersDataInput<&'a [u8]>;
pub type ByteBuffersDataInputOwned = ByteBuffersDataInput<Vec<u8>>;

pub trait ByteBuffersDataInputBlock {
  fn as_slice(&self) -> &[u8];
}

impl ByteBuffersDataInputBlock for Vec<u8> {
  fn as_slice(&self) -> &[u8] {
    self
  }
}

impl ByteBuffersDataInputBlock for &[u8] {
  fn as_slice(&self) -> &[u8] {
    self
  }
}

impl ByteBuffersDataInputBlock for Rc<Vec<u8>> {
  fn as_slice(&self) -> &[u8] {
    self.as_ref()
  }
}

impl ByteBuffersDataInputBlock for Arc<Vec<u8>> {
  fn as_slice(&self) -> &[u8] {
    self.as_ref()
  }
}

/// A [`DataInput`] and [`RandomAccessInput`] over a logical sequence of bytes
/// stored in one or more blocks. Sequential reads use a shared position within
/// the input. Absolute reads leave that position unchanged.
pub struct ByteBuffersDataInput<B> {
  pub(crate) blocks: InputBlocks<B>,
  block_mask: usize,
  block_bits: usize,
  length: usize,
  offset: usize,
  pos: usize,
  scratch: Vec<u8>,
}
pub(crate) enum InputBlocks<B> {
  Single(Cursor<B>),
  Boxed(Box<[Cursor<B>]>),
}

impl<B> InputBlocks<B> {
  #[inline]
  fn get(&self, index: usize) -> Option<&Cursor<B>> {
    match self {
      Self::Boxed(blocks) => blocks.get(index),
      Self::Single(block) if index == 0 => Some(block),
      Self::Single(_) => None,
    }
  }
}

impl<B> Deref for InputBlocks<B> {
  type Target = [Cursor<B>];

  fn deref(&self) -> &Self::Target {
    match self {
      Self::Single(block) => std::slice::from_ref(block),
      Self::Boxed(blocks) => blocks,
    }
  }
}

impl<B: ByteBuffersDataInputBlock> ByteBuffersDataInput<B> {
  /// Exposes `length` bytes starting at the first cursor’s position. The caller
  /// supplies the block layout. With multiple blocks, use one power-of-two size
  /// for all but the last block, which can be shorter. Only the first cursor’s
  /// position contributes to the starting offset.
  pub fn new<I>(blocks: I, length: usize) -> Result<Self>
  where
    I: IntoIterator<Item = Cursor<B>>,
  {
    let blocks = blocks.into_iter().collect::<Vec<_>>();
    Self::from_blocks(InputBlocks::Boxed(blocks.into_boxed_slice()), length)
  }

  pub(crate) fn from_cursor(block: Cursor<B>, length: usize) -> Result<Self> {
    Self::from_blocks(InputBlocks::Single(block), length)
  }

  fn from_blocks(blocks: InputBlocks<B>, length: usize) -> Result<Self> {
    let (block_bits, block_mask) = if blocks.len() <= 1 {
      // A single block can have an arbitrary size. Preserve all offset bits.
      (32, !0)
    } else {
      // The first block sets the page size for all intermediate blocks.
      let block_bytes = blocks[0].get_ref().as_slice().len();
      let block_bits = block_bytes.trailing_zeros() as usize;
      (block_bits, (1 << block_bits) - 1)
    };
    // The internal position includes the first block’s initial offset.
    let offset = blocks
      .first()
      .map_or(0, |block| block.position())
      .try_convert()?;
    Ok(Self {
      blocks,
      block_mask,
      block_bits,
      length,
      offset,
      pos: offset,
      scratch: Vec::new(),
    })
  }
  pub(crate) fn with_reusable_scratch<R>(
    &mut self,
    scratch: &mut Vec<u8>,
    read: impl FnOnce(&mut Self) -> Result<R>,
  ) -> Result<R> {
    std::mem::swap(&mut self.scratch, scratch);
    let result = read(self);
    std::mem::swap(&mut self.scratch, scratch);
    result
  }

  pub(crate) fn with_window<R>(
    &mut self,
    offset: usize,
    length: usize,
    read: impl FnOnce(&mut Self) -> Result<R>,
  ) -> Result<R> {
    if offset > self.length || length > self.length - offset {
      return Err(LuceneError::illegal_argument(format!(
        "slice(offset={offset}, length={length}) is out of bounds: {}",
        self.length
      )));
    }
    let original = (self.offset, self.length, self.pos);
    self.offset += offset;
    self.length = length;
    self.pos = self.offset;
    let result = read(self);
    (self.offset, self.length, self.pos) = original;
    result
  }

  fn block_index(&self, pos: usize) -> usize {
    pos >> self.block_bits
  }
  fn block_offset(&self, pos: usize) -> usize {
    pos & (self.block_mask)
  }
  fn read_buffer<T, C>(
    &mut self,
    len: usize,
    output: &mut [T],
    type_size: usize,
    converter: C,
  ) -> Result<()>
  where
    C: Fn(&[u8]) -> T,
  {
    let pos = self.pos;
    let total_bytes = len * type_size;
    if total_bytes > 0
      && let Some(block) = self.blocks.get(self.block_index(pos))
      && pos + total_bytes <= self.length + self.offset
      && let Some(bytes) = block
        .get_ref()
        .as_slice()
        .get(self.block_offset(pos)..)
        .and_then(|bytes| bytes.get(..total_bytes))
    {
      // Advance the cursor before decoding a complete chunk from one block.
      self.pos += total_bytes;
      output
        .iter_mut()
        .zip(bytes.chunks_exact(type_size).map(converter))
        .for_each(|(out, value)| *out = value);
      return Ok(());
    }

    let mut completed = 0;
    while completed < len {
      let block_offset = self.block_offset(self.pos);
      let block = self
        .blocks
        .get(self.block_index(self.pos))
        .ok_or_else(|| LuceneError::eof(format!("{}", self.pos)))?;
      let block_bytes = block.get_ref().as_slice();
      let available = block_bytes
        .len()
        .saturating_sub(block_offset)
        .min((self.length + self.offset).saturating_sub(self.pos));
      let chunk = (available / type_size).min(len - completed);
      if chunk == 0 {
        // Complete one boundary element locally instead of gathering the
        // entire numeric request into a temporary buffer.
        let mut bytes = [0; BitUtil::LONG_BYTES];
        self.do_read_bytes(self.pos, type_size, &mut bytes[..type_size])?;
        output[completed] = converter(&bytes[..type_size]);
        self.pos += type_size;
        completed += 1;
      } else {
        let bytes_read = chunk * type_size;
        self.pos += bytes_read;
        output[completed..completed + chunk]
          .iter_mut()
          .zip(
            block_bytes[block_offset..block_offset + bytes_read]
              .chunks_exact(type_size)
              .map(&converter),
          )
          .for_each(|(out, value)| *out = value);
        completed += chunk;
      }
    }
    Ok(())
  }
  fn do_read_longs(&mut self, len: usize, output: &mut [i64]) -> Result<()> {
    self.read_buffer(len, output, BitUtil::LONG_BYTES, LE::read_i64)
  }
  fn do_read_bytes(&self, mut pos: usize, mut len: usize, output: &mut [u8]) -> Result<()> {
    let mut output_offset = 0;
    while len > 0 {
      let block_index = self.block_index(pos);
      let block_offset = self.block_offset(pos);

      if block_index >= self.blocks.len() || pos + len > self.length + self.offset {
        return Err(LuceneError::eof(format!("{pos}")));
      }

      let block = self.blocks.get(block_index).ok_or_else(|| {
        LuceneError::eof(format!("missing block {block_index} at position {pos}"))
      })?;
      let block_bytes = block.get_ref().as_slice();
      let chunk = len.min(block_bytes.len().saturating_sub(block_offset));
      if chunk == 0 {
        return Err(LuceneError::eof(format!("{pos}")));
      }

      output[output_offset..output_offset + chunk]
        .copy_from_slice(&block_bytes[block_offset..block_offset + chunk]);

      pos += chunk;
      len -= chunk;
      output_offset += chunk;
    }
    Ok(())
  }

  fn do_read_floats(&mut self, len: usize, output: &mut [f32]) -> Result<()> {
    self.read_buffer(len, output, BitUtil::FLOAT_BYTES, LE::read_f32)
  }

  pub fn seek(&mut self, position: usize) -> Result<()> {
    self.pos = position + self.offset;
    if position > self.length() {
      self.pos = self.length;
      return Err(LuceneError::eof(format!("{}", self.pos)));
    }
    Ok(())
  }
}

impl<B> ByteBuffersDataInput<B> {
  pub fn position(&self) -> Result<usize> {
    self.pos.checked_sub(self.offset).ok_or_else(|| {
      LuceneError::illegal_state(format!(
        "underflow, pos {} offset {}",
        self.pos, self.offset
      ))
    })
  }

  pub fn length(&self) -> usize {
    self.length
  }
}
impl<B> ByteBuffersDataInput<B>
where
  B: ByteBuffersDataInputBlock + Clone,
{
  pub fn slice(&self, offset: usize, length: usize) -> Result<ByteBuffersDataInput<B>> {
    if offset > self.length || length > self.length - offset {
      return Err(LuceneError::illegal_argument(format!(
        "slice(offset={}, length={}) is out of bounds: {}",
        offset, length, self.length
      )));
    }
    if let [block] = &*self.blocks {
      let mut cursor = Cursor::new(block.get_ref().clone());
      cursor.set_position(block.position() + offset as u64);
      return Self::from_cursor(cursor, length);
    }
    let blocks = Self::slice_buffer_list(&self.blocks, offset, length);
    Self::from_blocks(InputBlocks::Boxed(blocks.into_boxed_slice()), length)
  }
  pub fn slice_buffer_list(blocks: &[Cursor<B>], offset: usize, length: usize) -> Vec<Cursor<B>> {
    // A zero-length slice at the end of a full block may have no blocks.
    if blocks.is_empty() {
      return Vec::new();
    }

    if blocks.len() == 1 {
      let mut new_cursor = Cursor::new(blocks[0].get_ref().clone());
      new_cursor.set_position(blocks[0].position() + offset as u64);
      return vec![new_cursor];
    }

    let abs_start = blocks[0].position() + offset as u64;
    let abs_end = abs_start + length as u64;

    let block_bytes = blocks[0].get_ref().as_slice().len() as u64;
    debug_assert!(block_bytes.is_power_of_two());
    let block_bits = block_bytes.trailing_zeros() as u64;
    let block_mask = (1u64 << block_bits) - 1;

    let start_block_index = (abs_start / block_bytes) as usize;
    let end_block_index = ((abs_end / block_bytes) as usize).min(blocks.len() - 1);

    // Preserve block sizes and use the first cursor to indicate the slice start.
    blocks[start_block_index..=end_block_index]
      .iter()
      .enumerate()
      .map(|(i, block)| {
        let vec_data = block.get_ref().clone();

        let mut new_cursor = Cursor::new(vec_data);
        if i == 0 {
          // Only the first block can begin at a nonzero offset.
          let block_offset = abs_start & block_mask;
          new_cursor.set_position(block_offset);
        } else {
          // Later blocks start at byte zero.
          new_cursor.set_position(0);
        }
        new_cursor
      })
      .collect()
  }
}

impl<B> Display for ByteBuffersDataInput<B> {
  fn fmt(&self, f: &mut Formatter) -> fmt::Result {
    let blocks_len = self.blocks.len();
    let position = self.position();
    write!(
      f,
      "{} bytes, block size: {}, blocks: {}, position: ",
      self.length,
      1u64 << self.block_bits,
      blocks_len
    )?;
    match position {
      Ok(position) => write!(f, "{position}")?,
      Err(_) => f.write_str("ERR")?,
    }
    if self.offset != 0 {
      write!(f, " [offset: {}]", self.offset)?;
    }
    Ok(())
  }
}

impl<B> crate::core::util::close::Closeable for ByteBuffersDataInput<B> {}

impl<B> DataInput for ByteBuffersDataInput<B>
where
  B: ByteBuffersDataInputBlock,
{
  #[inline(always)]
  fn read_byte(&mut self) -> Result<u8> {
    if self.pos >= self.length + self.offset {
      return Err(LuceneError::eof(format!("{}", self.pos)));
    }
    let block_index = self.block_index(self.pos);
    let block_offset = self.block_offset(self.pos);
    let block = self
      .blocks
      .get(block_index)
      .ok_or_else(|| LuceneError::eof(format!("{}", self.pos)))?;
    let value = *block
      .get_ref()
      .as_slice()
      .get(block_offset)
      .ok_or_else(|| LuceneError::eof(format!("{}", self.pos)))?;
    self.pos += 1;
    Ok(value)
  }
  fn read_vint(&mut self) -> Result<i32> {
    let mut b = DataInput::read_byte(self)? as i32;
    let mut i = b & 0x7F;
    let mut shift = 7;
    if (b & 0x80) == 0 {
      return Ok(i);
    }

    if self
      .pos
      .checked_add(4)
      .is_some_and(|end| end <= self.length + self.offset)
    {
      let block_index = self.block_index(self.pos);
      let block_offset = self.block_offset(self.pos);
      if let Some(bytes) = self
        .blocks
        .get(block_index)
        .and_then(|block| block.get_ref().as_slice().get(block_offset..))
        .and_then(|bytes| bytes.get(..4))
      {
        for &byte in bytes {
          b = byte as i32;
          self.pos += 1;
          i |= (b & 0x7F).wrapping_shl(shift);
          shift += 7;
          if (b & 0x80) == 0 {
            return Ok(i);
          }
        }
      }
    }

    // Keep incremental reads and wrapping behavior for short tails,
    // cross-block input and continuation sequences longer than five bytes.
    while (b & 0x80) != 0 {
      b = DataInput::read_byte(self)? as i32;
      i |= (b & 0x7F).wrapping_shl(shift);
      shift += 7;
    }
    Ok(i)
  }
  fn get_bytes<'a>(&'a mut self, len: usize) -> Result<std::borrow::Cow<'a, [u8]>> {
    if len == 0 {
      return Ok(std::borrow::Cow::Borrowed(&[]));
    }
    let pos = self.pos;
    if len > (self.length + self.offset).saturating_sub(pos) {
      // For a request past the logical end, advance to EOF just as a copying
      // read would after consuming the available prefix.
      self.pos = self.length + self.offset;
      return Err(LuceneError::eof(format!("{}", self.pos)));
    }
    let block_index = self.block_index(pos);
    let block_offset = self.block_offset(pos);
    let contiguous = self.blocks.get(block_index).is_some_and(|block| {
      block
        .get_ref()
        .as_slice()
        .len()
        .checked_sub(block_offset)
        .is_some_and(|remaining| len <= remaining)
    });
    if contiguous {
      self.pos += len;
      return Ok(std::borrow::Cow::Borrowed(
        &self.blocks[block_index].get_ref().as_slice()[block_offset..block_offset + len],
      ));
    }
    let mut bytes = std::mem::take(&mut self.scratch);
    let result = if len > 1 && bytes.len() < len && len / 2 >= bytes.capacity() {
      let preserve_error_length = bytes.capacity() == 0;
      bytes = Vec::with_capacity(len);
      let mut pos = self.pos;
      let mut remaining = len;
      let result = loop {
        let block_index = self.block_index(pos);
        let block_offset = self.block_offset(pos);
        if block_index >= self.blocks.len() || pos + remaining > self.length + self.offset {
          break Err(LuceneError::eof(format!("{pos}")));
        }
        let block_bytes = self.blocks[block_index].get_ref().as_slice();
        let chunk = remaining.min(block_bytes.len().saturating_sub(block_offset));
        if chunk == 0 {
          break Err(LuceneError::eof(format!("{pos}")));
        }
        bytes.extend_from_slice(&block_bytes[block_offset..block_offset + chunk]);
        pos += chunk;
        remaining -= chunk;
        if remaining == 0 {
          break Ok(());
        }
      };
      if result.is_ok() {
        self.pos += len;
      } else if preserve_error_length {
        bytes.resize(len, 0);
      }
      result
    } else {
      if bytes.len() < len {
        bytes.resize(len, 0);
      }
      self.read_bytes(&mut bytes, 0, len)
    };
    self.scratch = bytes;
    result?;
    Ok(std::borrow::Cow::Borrowed(&self.scratch[..len]))
  }

  /// Copies `len` bytes into `b` starting at `offset`. The destination must have
  /// room for the whole request. A read past the logical end copies the
  /// available prefix and advances to EOF before returning an error.
  fn read_bytes(&mut self, b: &mut [u8], offset: usize, len: usize) -> Result<()> {
    let output = &mut b[offset..(offset + len)];
    if len == 1 {
      output[0] = DataInput::read_byte(self)?;
      return Ok(());
    }
    let available = (self.length + self.offset).saturating_sub(self.pos);
    if len > available {
      // Preserve the readable prefix and cursor progress before reporting EOF.
      self.do_read_bytes(self.pos, available, &mut output[..available])?;
      self.pos += available;
      return Err(LuceneError::eof(format!("{}", self.pos)));
    }
    self.do_read_bytes(self.pos, len, output)?;
    self.pos += len;
    Ok(())
  }

  fn read_short(&mut self) -> Result<i16> {
    let block_offset = self.block_offset(self.pos);
    let value = if self.pos + BitUtil::SHORT_BYTES <= self.length + self.offset
      && block_offset + BitUtil::SHORT_BYTES <= self.block_mask
    {
      let block = self
        .blocks
        .get(self.block_index(self.pos))
        .ok_or_else(|| LuceneError::eof(format!("{}", self.pos)))?;
      let block_bytes = block.get_ref().as_slice();
      if block_offset + BitUtil::SHORT_BYTES <= block_bytes.len() {
        LE::read_i16(&block_bytes[block_offset..])
      } else {
        let mut bytes = [0; BitUtil::SHORT_BYTES];
        self.do_read_bytes(self.pos, BitUtil::SHORT_BYTES, &mut bytes)?;
        LE::read_i16(&bytes)
      }
    } else {
      let mut bytes = [0; BitUtil::SHORT_BYTES];
      self.do_read_bytes(self.pos, BitUtil::SHORT_BYTES, &mut bytes)?;
      LE::read_i16(&bytes)
    };
    self.pos += BitUtil::SHORT_BYTES;
    Ok(value)
  }

  fn read_int(&mut self) -> Result<i32> {
    let block_offset = self.block_offset(self.pos);
    let value = if self.pos + BitUtil::INT_BYTES <= self.length + self.offset
      && block_offset + BitUtil::INT_BYTES <= self.block_mask
    {
      let block = self
        .blocks
        .get(self.block_index(self.pos))
        .ok_or_else(|| LuceneError::eof(format!("{}", self.pos)))?;
      let block_bytes = block.get_ref().as_slice();
      if block_offset + BitUtil::INT_BYTES <= block_bytes.len() {
        LE::read_i32(&block_bytes[block_offset..])
      } else {
        let mut bytes = [0; BitUtil::INT_BYTES];
        self.do_read_bytes(self.pos, BitUtil::INT_BYTES, &mut bytes)?;
        LE::read_i32(&bytes)
      }
    } else {
      let mut bytes = [0; BitUtil::INT_BYTES];
      self.do_read_bytes(self.pos, BitUtil::INT_BYTES, &mut bytes)?;
      LE::read_i32(&bytes)
    };
    self.pos += BitUtil::INT_BYTES;
    Ok(value)
  }

  fn read_group_vint(&mut self, dst: &mut [i32], offset: usize) -> Result<()> {
    let block_index = self.block_index(self.pos);
    let block_offset = self.block_offset(self.pos);
    let block = self
      .blocks
      .get(block_index)
      .ok_or_else(|| LuceneError::eof(format!("{}", self.pos)))?;
    let block_remain = block
      .get_ref()
      .as_slice()
      .len()
      .saturating_sub(block_offset);
    let input_remain = (self.length + self.offset).saturating_sub(self.pos);
    let remain = block_remain.min(input_remain);
    let pos = self.position()?;
    // Decoding reads the flag byte through this input, which advances the cursor.
    // Add the remaining byte count to that updated position so the flag counts too.
    let len = GroupVIntUtil::read_group_vint_i32_with_reader(self, remain, pos, dst, offset)?;
    self.pos += len;
    Ok(())
  }
  fn read_long(&mut self) -> Result<i64> {
    let block_offset = self.block_offset(self.pos);
    let value = if self.pos + BitUtil::LONG_BYTES <= self.length + self.offset
      && block_offset + BitUtil::LONG_BYTES <= self.block_mask
    {
      let block = self
        .blocks
        .get(self.block_index(self.pos))
        .ok_or_else(|| LuceneError::eof(format!("{}", self.pos)))?;
      let block_bytes = block.get_ref().as_slice();
      if block_offset + BitUtil::LONG_BYTES <= block_bytes.len() {
        LE::read_i64(&block_bytes[block_offset..])
      } else {
        let mut bytes = [0; BitUtil::LONG_BYTES];
        self.do_read_bytes(self.pos, BitUtil::LONG_BYTES, &mut bytes)?;
        LE::read_i64(&bytes)
      }
    } else {
      let mut bytes = [0; BitUtil::LONG_BYTES];
      self.do_read_bytes(self.pos, BitUtil::LONG_BYTES, &mut bytes)?;
      LE::read_i64(&bytes)
    };
    self.pos += BitUtil::LONG_BYTES;
    Ok(value)
  }

  fn read_longs(&mut self, dst: &mut [i64], offset: usize, len: usize) -> Result<()> {
    self.do_read_longs(len, &mut dst[offset..(offset + len)])
  }

  fn read_floats(&mut self, dst: &mut [f32], offset: usize, len: usize) -> Result<()> {
    self.do_read_floats(len, &mut dst[offset..(offset + len)])
  }

  fn skip_bytes(&mut self, num_bytes: i64) -> Result<()> {
    if num_bytes < 0 {
      return Err(LuceneError::illegal_argument(format!(
        "num_bytes must be >= 0, got {num_bytes}"
      )));
    }
    let num_bytes: usize = num_bytes.try_convert()?;
    let skip_to = self.position()? + num_bytes;
    self.seek(skip_to)
  }
}

impl<B> DataInputExt for ByteBuffersDataInput<B> where B: ByteBuffersDataInputBlock {}
// Absolute reads leave the sequential position unchanged.
// TODO: Consider a separate operation to resume reading just after an absolute read.
impl<B> RandomAccessInput for ByteBuffersDataInput<B>
where
  B: ByteBuffersDataInputBlock,
{
  fn length(&self) -> Result<usize> {
    Ok(self.length)
  }

  #[inline]
  fn read_byte(&self, pos: usize) -> Result<u8> {
    let pos = pos + self.offset;
    if pos >= self.length + self.offset {
      return Err(LuceneError::eof(format!("{pos}")));
    }
    let block = self
      .blocks
      .get(self.block_index(pos))
      .ok_or_else(|| LuceneError::eof(format!("{pos}")))?;
    block
      .get_ref()
      .as_slice()
      .get(self.block_offset(pos))
      .copied()
      .ok_or_else(|| LuceneError::eof(format!("{pos}")))
  }

  #[inline]
  fn read_bytes(&self, pos: usize, len: usize) -> Result<std::borrow::Cow<'_, [u8]>> {
    let end = pos
      .checked_add(len)
      .ok_or_else(|| LuceneError::eof(format!("{pos}")))?;
    if end > self.length {
      return Err(LuceneError::eof(format!("{pos}")));
    }
    if len == 0 {
      return Ok(std::borrow::Cow::Borrowed(&[]));
    }
    let absolute_pos = pos + self.offset;
    let block = self
      .blocks
      .get(self.block_index(absolute_pos))
      .ok_or_else(|| LuceneError::eof(format!("{absolute_pos}")))?;
    let block_offset = self.block_offset(absolute_pos);
    if let Some(bytes) = block
      .get_ref()
      .as_slice()
      .get(block_offset..block_offset + len)
    {
      return Ok(std::borrow::Cow::Borrowed(bytes));
    }
    let mut bytes = Vec::with_capacity(len);
    while bytes.len() < len {
      let pos = absolute_pos + bytes.len();
      let remaining = len - bytes.len();
      let block_index = self.block_index(pos);
      let block_offset = self.block_offset(pos);
      if block_index >= self.blocks.len() || pos + remaining > self.length + self.offset {
        return Err(LuceneError::eof(format!("{pos}")));
      }
      let block = self.blocks.get(block_index).ok_or_else(|| {
        LuceneError::eof(format!("missing block {block_index} at position {pos}"))
      })?;
      let block_bytes = block.get_ref().as_slice();
      let chunk = remaining.min(block_bytes.len().saturating_sub(block_offset));
      if chunk == 0 {
        return Err(LuceneError::eof(format!("{pos}")));
      }
      bytes.extend_from_slice(&block_bytes[block_offset..block_offset + chunk]);
    }
    Ok(std::borrow::Cow::Owned(bytes))
  }

  fn read_short(&self, pos: usize) -> Result<i16> {
    let pos = pos + self.offset;
    let block_offset = self.block_offset(pos);
    if pos + BitUtil::SHORT_BYTES <= self.length + self.offset
      && block_offset + BitUtil::SHORT_BYTES <= self.block_mask
    {
      let block = self
        .blocks
        .get(self.block_index(pos))
        .ok_or_else(|| LuceneError::eof(format!("{pos}")))?;
      let block_bytes = block.get_ref().as_slice();
      if block_offset + BitUtil::SHORT_BYTES <= block_bytes.len() {
        return Ok(LE::read_i16(&block_bytes[block_offset..]));
      }
    }
    let mut bytes = [0; BitUtil::SHORT_BYTES];
    self.do_read_bytes(pos, BitUtil::SHORT_BYTES, &mut bytes)?;
    Ok(LE::read_i16(&bytes))
  }

  fn read_int(&self, pos: usize) -> Result<i32> {
    let pos = pos + self.offset;
    let block_offset = self.block_offset(pos);
    if pos + BitUtil::INT_BYTES <= self.length + self.offset
      && block_offset + BitUtil::INT_BYTES <= self.block_mask
    {
      let block = self
        .blocks
        .get(self.block_index(pos))
        .ok_or_else(|| LuceneError::eof(format!("{pos}")))?;
      let block_bytes = block.get_ref().as_slice();
      if block_offset + BitUtil::INT_BYTES <= block_bytes.len() {
        return Ok(LE::read_i32(&block_bytes[block_offset..]));
      }
    }
    let mut bytes = [0; BitUtil::INT_BYTES];
    self.do_read_bytes(pos, BitUtil::INT_BYTES, &mut bytes)?;
    Ok(LE::read_i32(&bytes))
  }

  fn read_long(&self, pos: usize) -> Result<i64> {
    let pos = pos + self.offset;
    let block_offset = self.block_offset(pos);
    if pos + BitUtil::LONG_BYTES <= self.length + self.offset
      && block_offset + BitUtil::LONG_BYTES <= self.block_mask
    {
      let block = self
        .blocks
        .get(self.block_index(pos))
        .ok_or_else(|| LuceneError::eof(format!("{pos}")))?;
      let block_bytes = block.get_ref().as_slice();
      if block_offset + BitUtil::LONG_BYTES <= block_bytes.len() {
        return Ok(LE::read_i64(&block_bytes[block_offset..]));
      }
    }
    let mut bytes = [0; BitUtil::LONG_BYTES];
    self.do_read_bytes(pos, BitUtil::LONG_BYTES, &mut bytes)?;
    Ok(LE::read_i64(&bytes))
  }

  fn prefetch(&self, _pos: usize, _len: usize) -> Result<()> {
    Ok(())
  }
}

impl<B> IntReader for ByteBuffersDataInput<B>
where
  B: ByteBuffersDataInputBlock,
{
  fn read(&mut self, pos: usize) -> Result<i32> {
    RandomAccessInput::read_int(self, pos)
  }
}

// Estimate block and scratch storage. The borrowed-slice implementation
// counts only descriptors and scratch space. The shared-owner variants count
// the referenced vectors for each block.
impl Accountable for ByteBuffersDataInput<Vec<u8>> {
  fn ram_bytes_used(&self) -> Result<i64> {
    let mut size = size_of_slice(&self.blocks).saturating_add(size_of_vec(&self.scratch));
    for block in self.blocks.iter() {
      size = size.saturating_add(size_of_vec(block.get_ref()));
    }
    Ok(size)
  }
}

impl Accountable for ByteBuffersDataInput<&[u8]> {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(size_of_slice(&self.blocks).saturating_add(size_of_vec(&self.scratch)))
  }
}

impl Accountable for ByteBuffersDataInput<Rc<Vec<u8>>> {
  fn ram_bytes_used(&self) -> Result<i64> {
    let mut size = size_of_slice(&self.blocks).saturating_add(size_of_vec(&self.scratch));
    for block in self.blocks.iter() {
      size = size
        .saturating_add(std::mem::size_of_val(block.get_ref().as_ref()) as i64)
        .saturating_add(size_of_vec(block.get_ref().as_ref()));
    }
    Ok(size)
  }
}

impl Accountable for ByteBuffersDataInput<Arc<Vec<u8>>> {
  fn ram_bytes_used(&self) -> Result<i64> {
    let mut size = size_of_slice(&self.blocks).saturating_add(size_of_vec(&self.scratch));
    for block in self.blocks.iter() {
      size = size
        .saturating_add(std::mem::size_of_val(block.get_ref().as_ref()) as i64)
        .saturating_add(size_of_vec(block.get_ref().as_ref()));
    }
    Ok(size)
  }
}
