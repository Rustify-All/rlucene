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
use parking_lot::Mutex;
use std::fmt::{Display, Formatter};
use std::io::Cursor;
use std::sync::Arc;

use byteorder::{ByteOrder, LE};

use crate::core::store::index_input::IndexInput;
use crate::core::store::random_access_input::RandomAccessInput;
use crate::core::store::{BufferedIndexInputBase, Context, DataInput, IOContext};
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::group_vint_util::{GroupVIntUtil, IntReader};
use crate::core::util::{ReadableCursorExt, TryIntoInt};
/// An [`IndexInput`] that buffers reads from a [`BufferedIndexInputBase`].
pub struct BufferedIndexInput<T> {
  buffer_size: usize,
  resource_desc: Arc<str>,
  sub_index_input: T,
  state: Mutex<BufferedIndexInputState>,
}

// These fields describe one cache snapshot and must change together.
struct BufferedIndexInputState {
  buffer: Cursor<Vec<u8>>,
  /// Absolute file position of the first buffered byte.
  buffer_start: usize,
  /// File pointer for sequential reads; random cache repositioning also updates it.
  pos: usize,
  /// Number of valid bytes in the buffer.
  length: usize,
  bulk_scratch: Vec<u8>,
}

struct BufferedIndexInputAccess<'a, T> {
  buffer_size: usize,
  resource_desc: &'a Arc<str>,
  sub_index_input: &'a T,
  state: &'a mut BufferedIndexInputState,
}

impl<T> std::ops::Deref for BufferedIndexInputAccess<'_, T> {
  type Target = BufferedIndexInputState;

  fn deref(&self) -> &Self::Target {
    self.state
  }
}

impl<T> std::ops::DerefMut for BufferedIndexInputAccess<'_, T> {
  fn deref_mut(&mut self) -> &mut Self::Target {
    self.state
  }
}

impl<T> Display for BufferedIndexInputAccess<'_, T> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "BufferedIndexInput({})", self.resource_desc)
  }
}

impl<T> BufferedIndexInput<T> {
  /// Wraps `sub_index_input` with a buffer of `buffer_size` bytes and uses
  /// `resource_desc` to identify the input in diagnostics.
  pub fn with_buffer_size(
    sub_index_input: T,
    resource_desc: &str,
    buffer_size: usize,
  ) -> Result<BufferedIndexInput<T>> {
    Self::with_description(sub_index_input, resource_desc, buffer_size)
  }

  pub(crate) fn with_description(
    sub_index_input: T,
    resource_desc: impl Into<Arc<str>>,
    buffer_size: usize,
  ) -> Result<BufferedIndexInput<T>> {
    check_buffer_size(buffer_size)?;
    Ok(BufferedIndexInput {
      buffer_size,
      resource_desc: resource_desc.into(),
      sub_index_input,
      state: Mutex::new(BufferedIndexInputState {
        buffer: Cursor::new(Vec::new()),
        buffer_start: 0,
        pos: 0,
        length: 0,
        bulk_scratch: Vec::new(),
      }),
    })
  }
  /// Wraps an input using the default [`BUFFER_SIZE`].
  pub fn with_resource_desc(
    sub_index_input: T,
    resource_desc: &str,
  ) -> Result<BufferedIndexInput<T>> {
    Self::with_buffer_size(sub_index_input, resource_desc, BUFFER_SIZE)
  }

  /// Chooses a buffer size for the supplied I/O context.
  pub fn with_io_context(
    sub_index_input: T,
    resource_desc: &str,
    context: &IOContext,
  ) -> Result<BufferedIndexInput<T>> {
    Self::with_buffer_size(sub_index_input, resource_desc, buffer_size(context))
  }

  fn access_mut(&mut self) -> BufferedIndexInputAccess<'_, T> {
    BufferedIndexInputAccess {
      buffer_size: self.buffer_size,
      resource_desc: &self.resource_desc,
      sub_index_input: &self.sub_index_input,
      state: self.state.get_mut(),
    }
  }

  fn access_state<'a>(
    &'a self,
    state: &'a mut BufferedIndexInputState,
  ) -> BufferedIndexInputAccess<'a, T> {
    BufferedIndexInputAccess {
      buffer_size: self.buffer_size,
      resource_desc: &self.resource_desc,
      sub_index_input: &self.sub_index_input,
      state,
    }
  }
}

/// Returns default buffer sizes for the given [`IOContext`].
pub fn buffer_size(io_context: &IOContext) -> usize {
  match io_context.get_context() {
    Context::Merge => MERGE_BUFFER_SIZE,
    Context::Default | Context::Flush => BUFFER_SIZE,
  }
}

fn check_buffer_size(buffer_size: usize) -> Result<()> {
  if buffer_size < MIN_BUFFER_SIZE {
    return Err(LuceneError::illegal_argument(format!(
      "bufferSize must be at least MIN_BUFFER_SIZE (got {buffer_size})"
    )));
  }
  Ok(())
}

impl<T> BufferedIndexInputAccess<'_, T>
where
  T: BufferedIndexInputBase<Slice = BufferedIndexInput<T>>,
{
  /// Refills the cache with bytes starting at `start`, up to the end of the
  /// input. The caller has already moved `remain_unaligned_bytes` from the
  /// previous read to the beginning of the buffer. Fill only the space after
  /// that prefix so a partially buffered element can be decoded in one piece.
  ///
  /// The resulting range begins at `start - remain_unaligned_bytes` and
  /// includes the prefix and all newly read bytes. Returns an EOF error if
  /// no new bytes are available and propagates underlying read failures.
  fn refill(&mut self, remain_unaligned_bytes: usize, start: usize) -> Result<()> {
    // Cap the refill at EOF and leave room for any partial element retained from the previous
    // buffer.
    let new_length = self
      .sub_index_input
      .length()
      .saturating_sub(start)
      .min(self.buffer_size - remain_unaligned_bytes);
    if new_length == 0 {
      return Err(LuceneError::eof(format!("read past EOF: {self}")));
    }

    // Allocate the read buffer only on the first refill.
    if self.buffer.get_ref().is_empty() {
      *self.buffer.get_mut() = vec![0; self.buffer_size];
    }
    // Count both the retained prefix and the new bytes as valid.
    self.length = new_length + remain_unaligned_bytes;
    // The backend must write exactly new_length bytes after the retained prefix.
    self
      .buffer
      .set_position(remain_unaligned_bytes.try_convert()?);
    self
      .sub_index_input
      .read_internal(&mut self.buffer, new_length, start)?;
    // Adjust buffer_start to include unaligned bytes
    self.buffer_start = start - remain_unaligned_bytes;
    Ok(())
  }
  fn read_longs(
    &mut self,
    pos: usize,
    len: usize,
    output: &mut [i64],
    use_buffer: bool,
  ) -> Result<()> {
    self.read_buffer(
      pos,
      len,
      output,
      BitUtil::LONG_BYTES,
      LE::read_i64,
      use_buffer,
    )
  }
  fn read_bytes(
    &mut self,
    pos: usize,
    len: usize,
    output: &mut [u8],
    use_buffer: bool,
  ) -> Result<()> {
    // `read_buffer` copies byte-sized values directly, so this converter is
    // only a fallback for the generic path. Keeping it total avoids turning
    // an internal dispatch invariant into a panic if that path changes.
    self.read_buffer(pos, len, output, 1, |bytes| bytes[0], use_buffer)
  }
  fn read_ints(
    &mut self,
    pos: usize,
    len: usize,
    output: &mut [i32],
    use_buffer: bool,
  ) -> Result<()> {
    self.read_buffer(
      pos,
      len,
      output,
      BitUtil::INT_BYTES,
      LE::read_i32,
      use_buffer,
    )
  }
  fn read_shorts(
    &mut self,
    pos: usize,
    len: usize,
    output: &mut [i16],
    use_buffer: bool,
  ) -> Result<()> {
    self.read_buffer(
      pos,
      len,
      output,
      BitUtil::SHORT_BYTES,
      LE::read_i16,
      use_buffer,
    )
  }
  fn read_floats(
    &mut self,
    pos: usize,
    len: usize,
    output: &mut [f32],
    use_buffer: bool,
  ) -> Result<()> {
    self.read_buffer(
      pos,
      len,
      output,
      BitUtil::FLOAT_BYTES,
      LE::read_f32,
      use_buffer,
    )
  }
  /// Reads `len` elements starting at file position `pos` into `target`.
  /// Each element occupies `type_size` bytes. `converter` decodes multi-byte
  /// values from their raw bytes.
  ///
  /// Always consume the available cached prefix first. If it ends partway
  /// through an element, preserve the partial bytes at the start of the buffer.
  /// This moves at most `type_size - 1` bytes, or seven bytes for `i64`.
  ///
  /// When `use_buffer` is true and the remainder is smaller than the buffer,
  /// refill the cache. Otherwise read the remainder directly into temporary
  /// storage, avoiding an extra copy through the cache.
  ///
  /// Returns an EOF error if the input cannot supply every requested element.
  /// Propagates other errors from the underlying input.
  fn read_buffer<D, F>(
    &mut self,
    pos: usize,
    len: usize,
    target: &mut [D],
    type_size: usize,
    converter: F,
    use_buffer: bool,
  ) -> Result<()>
  where
    D: wide::bytemuck::Pod,
    F: Fn(&[u8]) -> D,
  {
    if len == 0 {
      return Ok(());
    }
    // Calculate the total bytes to read based on the number of elements and
    // the type size.
    let total_bytes = len * type_size;
    let mut elements_read = 0; // Tracks the number of elements read so far.
    let mut unaligned_bytes = 0; // Tracks bytes that cannot form a complete element.
    // Check if the position is within the current buffer range
    if pos >= self.buffer_start && pos < self.buffer_start + self.length {
      let buffer_offset = pos - self.buffer_start;
      // Determine the number of bytes available in the buffer from the
      // requested position.
      let available = self.buffer.remain_between(buffer_offset, self.length);
      // If the buffer contains all the data required for the request:
      if available >= total_bytes {
        let src = &self.buffer.get_ref()[buffer_offset..(buffer_offset + total_bytes)];
        Self::process_data(src, &mut target[0..len], len, type_size, &converter);
        return Ok(());
      }
      // Calculate the number of aligned bytes and elements that can be
      // fully read.
      let aligned_bytes = (available / type_size) * type_size;
      let aligned_elements = aligned_bytes / type_size;
      // Process aligned elements from the buffer.
      if aligned_elements > 0 {
        let src = &self.buffer.get_ref()[buffer_offset..(buffer_offset + aligned_bytes)];
        Self::process_data(
          src,
          &mut target[elements_read..elements_read + aligned_elements],
          aligned_elements,
          type_size,
          &converter,
        );
        elements_read += aligned_elements;
      }
      // Handle unaligned bytes that cannot form a complete element.
      unaligned_bytes = available - aligned_bytes;
      if unaligned_bytes > 0 {
        let buffer = self.buffer.get_mut();
        let unaligned_start = buffer_offset + aligned_bytes;
        // Copy unaligned bytes to the start of the buffer, we would
        // read these bytes later when buffer/temp_buffer was refilled
        // again
        buffer.copy_within(unaligned_start..unaligned_start + unaligned_bytes, 0);
      }
    }

    debug_assert!(self.buffer.position() <= u32::MAX as u64);
    // Calculate the remaining elements and bytes to read.
    let remaining_len = len - elements_read;
    let remaining_bytes = remaining_len * type_size;
    // If the buffer is used and the remaining bytes are less than the
    // buffer size, refill the buffer.
    if use_buffer && remaining_bytes < self.buffer_size {
      let start = self.buffer_start + self.length;
      self.refill(unaligned_bytes, start)?;

      let available = self.length;
      let readable_elements = (available / type_size).min(remaining_len);

      if readable_elements > 0 {
        let src = &self.buffer.get_ref()[0..readable_elements * type_size];
        Self::process_data(
          src,
          &mut target[elements_read..elements_read + readable_elements],
          readable_elements,
          type_size,
          &converter,
        );
      }
      // If there are still remaining elements, report EOF
      let remaining_elements = remaining_len - readable_elements;
      if remaining_elements > 0 {
        return Err(LuceneError::eof(format!(
          "read past EOF: expected {remaining_len}, got {readable_elements}"
        )));
      }

      return Ok(());
    }
    // If the buffer is not used or the remaining data exceeds the buffer
    // size, read directly from the underlying input
    let start = self.buffer_start + self.length;
    let read_length = remaining_bytes - unaligned_bytes;
    let Some(after) = start
      .checked_add(read_length)
      .filter(|&after| after <= self.sub_index_input.length())
    else {
      return Err(LuceneError::eof(format!("read past EOF: {self}")));
    };
    // Prepare a temporary buffer to handle unaligned and remaining bytes.
    let scratch_len = remaining_bytes + unaligned_bytes;
    let reuse_scratch = scratch_len <= 8192;
    let mut temp_vec = if reuse_scratch {
      let mut bytes = std::mem::take(&mut self.bulk_scratch);
      bytes.clear();
      if bytes.capacity() < scratch_len {
        bytes.reserve_exact(scratch_len);
      }
      bytes.resize(scratch_len, 0);
      bytes
    } else {
      vec![0; scratch_len]
    };
    if unaligned_bytes > 0 {
      // If there are unaligned bytes left from the previous buffer,
      // copy them into the beginning of the temporary vector
      // (`temp_vec`).
      //
      // These unaligned bytes are those that could not form a complete
      // element (e.g., a full integer or floating-point
      // value) in the previous buffer. They were left
      // unprocessed and must be handled before reading new data
      // from the underlying input.
      //
      // The unaligned bytes were moved to the start of the current buffer above.
      // Copy that prefix into the temporary vector. Reading the former tail is
      // incorrect when the in-place move overlaps it.
      let copy_source = &self.buffer.get_ref()[..unaligned_bytes];
      temp_vec[..copy_source.len()].copy_from_slice(copy_source);
    }
    let mut temp_buffer = Cursor::new(temp_vec);
    temp_buffer.set_position(unaligned_bytes as u64);
    let read_result = self
      .sub_index_input
      .read_internal(&mut temp_buffer, read_length, start);
    if let Err(error) = read_result {
      if reuse_scratch && temp_buffer.get_ref().capacity() <= 8192 {
        self.bulk_scratch = temp_buffer.into_inner();
      }
      return Err(error);
    }

    debug_assert!(temp_buffer.position() == remaining_bytes as u64);
    let src = temp_buffer.get_ref();
    Self::process_data(
      src,
      &mut target[elements_read..elements_read + remaining_len],
      remaining_len,
      type_size,
      &converter,
    );

    if reuse_scratch && temp_buffer.get_ref().capacity() <= 8192 {
      self.bulk_scratch = temp_buffer.into_inner();
    }
    self.buffer_start = after;
    // Direct reads bypassed the cache. Force a refill on the next buffered read.
    self.length = 0;
    Ok(())
  }
  /// Processes data by converting a source byte slice (`src`) into a
  /// destination slice (`dst`) of type `D`.
  ///
  /// # Parameters
  /// - `src`: A byte slice containing the source data to be processed.
  /// - `dst`: A mutable slice of type `D` where the converted data will be
  ///   stored.
  /// - `len`: The number of elements to process.
  /// - `type_size`: The size of each element in bytes in the source data.
  /// - `converter`: A conversion function that takes a byte slice and
  ///   converts it into type `D`.
  ///
  /// # Behavior
  /// - If `type_size` is 1, the function directly copies the data from `src`
  ///   to `dst` through a safe byte view.
  /// - Otherwise, it iterates over `src` in chunks of `type_size`, applies
  ///   the `converter` function to each chunk, and stores the resulting value
  ///   in `dst`.
  ///
  /// The `Pod` bound ensures that the destination has no padding and permits
  /// every bit pattern, so it can safely be viewed and written as bytes.
  fn process_data<D, F>(src: &[u8], dst: &mut [D], len: usize, type_size: usize, converter: &F)
  where
    D: wide::bytemuck::Pod,
    F: Fn(&[u8]) -> D,
  {
    if type_size == 1 {
      let dst_u8 = &mut wide::bytemuck::cast_slice_mut::<D, u8>(dst)[..len];
      dst_u8[..src.len()].copy_from_slice(src);
    } else {
      for (i, dst_item) in dst.iter_mut().enumerate().take(len) {
        let chunk_start = i * type_size;
        *dst_item = converter(&src[chunk_start..chunk_start + type_size]);
      }
    }
  }
  /// Makes room in the cache for a read of `width` bytes at absolute position
  /// `pos`. If the requested bytes are already present, leave the cache alone.
  ///
  /// Forward misses start a new buffer at `pos`. For backward misses, include
  /// as much of the previous page as possible while leaving room for the
  /// requested range. This avoids repeatedly loading the same bytes during
  /// successive backward reads. Propagates seek and refill errors.
  fn resolve_position_in_buffer(&mut self, pos: usize, width: usize) -> Result<()> {
    let index_opt = pos.checked_sub(self.buffer_start);
    if let Some(index) = index_opt
      && self.length.checked_sub(width).is_some_and(|v| index <= v)
    {
      return Ok(());
    }

    if index_opt.is_none() {
      // End the preceding page at the later of the old start and pos + width.
      // If the request exceeds the buffer size, start exactly at pos.
      let v = self.buffer_start.max(pos.saturating_add(width));
      self.buffer_start = v.saturating_sub(self.buffer_size);
      self.buffer_start = self.buffer_start.min(pos);
      self.pos = self.buffer_start;
    } else {
      // The request moves forward. Start the new buffer at pos.
      self.buffer_start = pos;
      self.pos = pos;
    }
    // Invalidate the old range before seeking and refilling.
    self.length = 0;
    self.sub_index_input.seek_internal(self.buffer_start)?;
    self.refill(0, self.buffer_start)?;
    Ok(())
  }
}

impl<T> crate::core::util::close::CloseableRef for BufferedIndexInput<T>
where
  T: BufferedIndexInputBase<Slice = BufferedIndexInput<T>>,
{
  fn close(&self) -> Result<()> {
    let _state = self.state.lock();
    self.sub_index_input.close()
  }
}

impl<T> DataInput for BufferedIndexInput<T>
where
  T: BufferedIndexInputBase<Slice = BufferedIndexInput<T>>,
{
  fn read_byte(&mut self) -> Result<u8> {
    let mut access = self.access_mut();
    let mut bytes = [0; 1];
    access.read_bytes(access.pos, 1, &mut bytes, true)?;
    access.pos += 1;
    Ok(bytes[0])
  }

  fn get_bytes<'a>(&'a mut self, len: usize) -> Result<std::borrow::Cow<'a, [u8]>> {
    let offset = {
      let state = self.state.get_mut();
      state.pos.checked_sub(state.buffer_start).filter(|&offset| {
        state
          .length
          .checked_sub(offset)
          .is_some_and(|remaining| len <= remaining)
      })
    };
    if let Some(offset) = offset {
      let state = self.state.get_mut();
      state.pos += len;
      return Ok(std::borrow::Cow::Borrowed(
        &state.buffer.get_ref()[offset..offset + len],
      ));
    }
    // A short request starting at the end of the cache can borrow from a single refill.
    let refill = {
      let state = self.state.get_mut();
      len > 0 && len < self.buffer_size && state.pos == state.buffer_start + state.length
    };
    if refill {
      let mut access = self.access_mut();
      debug_assert!(access.buffer.position() <= u32::MAX as u64);
      let start = access.buffer_start + access.length;
      access.refill(0, start)?;
      // The last refill may be shorter than requested if the file ends inside this range.
      if len > access.length {
        return Err(LuceneError::eof(format!(
          "read past EOF: expected {len}, got {}",
          access.length
        )));
      }
      access.pos += len;
      let state = self.state.get_mut();
      return Ok(std::borrow::Cow::Borrowed(&state.buffer.get_ref()[..len]));
    }
    let mut bytes = vec![0; len];
    let state = self.state.get_mut();
    let available =
      if state.pos >= state.buffer_start && state.pos < state.buffer_start + state.length {
        state.length - (state.pos - state.buffer_start)
      } else {
        0
      };
    let remaining = len - available;
    if len > 0 && remaining >= self.buffer_size {
      debug_assert!(state.buffer.position() <= u32::MAX as u64);
      let start = state.buffer_start + state.length;
      let Some(after) = start
        .checked_add(remaining)
        .filter(|&after| after <= self.sub_index_input.length())
      else {
        return Err(LuceneError::eof(format!(
          "read past EOF: BufferedIndexInput({})",
          self.resource_desc
        )));
      };
      // Read the suffix at its final offset so the cached prefix does not
      // require moving the newly read bytes after the input succeeds.
      let mut output = Cursor::new(bytes);
      output.set_position(available as u64);
      self
        .sub_index_input
        .read_internal(&mut output, remaining, start)?;
      debug_assert!(output.position() == len as u64);
      let mut bytes = output.into_inner();
      bytes.resize(len, 0);
      if available > 0 {
        let offset = state.pos - state.buffer_start;
        bytes[..available].copy_from_slice(&state.buffer.get_ref()[offset..offset + available]);
      }
      // The direct read bypassed the cache. Start the next refill just past the returned bytes.
      state.buffer_start = after;
      state.length = 0;
      state.pos += len;
      return Ok(std::borrow::Cow::Owned(bytes));
    }
    self.read_bytes(&mut bytes, 0, len)?;
    Ok(std::borrow::Cow::Owned(bytes))
  }

  fn read_bytes(&mut self, b: &mut [u8], offset: usize, len: usize) -> Result<()> {
    self.read_bytes_with_buffer(b, offset, len, true)
  }

  fn read_bytes_with_buffer(
    &mut self,
    b: &mut [u8],
    offset: usize,
    len: usize,
    use_buffer: bool,
  ) -> Result<()> {
    let mut access = self.access_mut();
    access.read_bytes(access.pos, len, &mut b[offset..(offset + len)], use_buffer)?;
    access.pos += len;
    Ok(())
  }

  fn read_short(&mut self) -> Result<i16> {
    let mut access = self.access_mut();
    let mut output = [0; 1];
    access.read_shorts(access.pos, 1, &mut output, true)?;
    access.pos += BitUtil::SHORT_BYTES;
    Ok(output[0])
  }

  fn read_int(&mut self) -> Result<i32> {
    let mut access = self.access_mut();
    let mut output = [0; 1];
    access.read_ints(access.pos, 1, &mut output, true)?;
    access.pos += BitUtil::INT_BYTES;
    Ok(output[0])
  }

  fn read_group_vint(&mut self, dst: &mut [i32], offset: usize) -> Result<()> {
    let (pos, remain) = {
      let state = self.state.get_mut();
      let pos = state.buffer.position().try_convert()?;
      let remain = state.buffer.remain_between(pos, state.length);
      debug_assert!(state.buffer.position() <= i64::MAX as u64);
      (pos, remain)
    };
    let len = GroupVIntUtil::read_group_vint_i32_with_reader(self, remain, pos, dst, offset)?;
    self.state.get_mut().pos += len;
    Ok(())
  }

  fn read_long(&mut self) -> Result<i64> {
    let mut access = self.access_mut();
    let mut output = [0; 1];
    access.read_longs(access.pos, 1, &mut output, true)?;
    access.pos += BitUtil::LONG_BYTES;
    Ok(output[0])
  }

  fn read_longs(&mut self, dst: &mut [i64], offset: usize, len: usize) -> Result<()> {
    let mut access = self.access_mut();
    access.read_longs(access.pos, len, &mut dst[offset..(offset + len)], true)?;
    access.pos += len * BitUtil::LONG_BYTES;
    Ok(())
  }

  fn read_ints(&mut self, dst: &mut [i32], offset: usize, len: usize) -> Result<()> {
    let mut access = self.access_mut();
    access.read_ints(access.pos, len, &mut dst[offset..(offset + len)], true)?;
    access.pos += len * BitUtil::INT_BYTES;
    Ok(())
  }

  fn read_floats(&mut self, dst: &mut [f32], offset: usize, len: usize) -> Result<()> {
    let mut access = self.access_mut();
    access.read_floats(access.pos, len, &mut dst[offset..(offset + len)], true)?;
    access.pos += len * BitUtil::FLOAT_BYTES;
    Ok(())
  }

  fn skip_bytes(&mut self, num_bytes: i64) -> Result<()> {
    IndexInput::skip_bytes(self, num_bytes)
  }
}

impl<T> DataInputExt for BufferedIndexInput<T>
where
  T: BufferedIndexInputBase<Slice = BufferedIndexInput<T>>,
{
  crate::core::store::data_input_ext::impl_index_input_ext!();
}

impl<T> Display for BufferedIndexInput<T> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "BufferedIndexInput({})", self.resource_desc)
  }
}

impl<T> crate::core::util::clone::TryClone for BufferedIndexInput<T>
where
  T: BufferedIndexInputBase<Slice = BufferedIndexInput<T>>,
{
  fn try_clone(&self) -> Result<Self> {
    let state = self.state.lock();
    let file_pointer = state.pos;
    let sub_index_input = self.sub_index_input.try_clone()?;
    Ok(Self {
      buffer_size: self.buffer_size,
      resource_desc: self.resource_desc.clone(),
      sub_index_input,
      state: Mutex::new(BufferedIndexInputState {
        buffer: Cursor::new(Vec::new()),
        buffer_start: file_pointer,
        pos: file_pointer,
        length: 0,
        bulk_scratch: Vec::new(),
      }),
    })
  }
}

impl<T> IndexInput for BufferedIndexInput<T>
where
  T: BufferedIndexInputBase<Slice = BufferedIndexInput<T>>,
{
  type IndexInput = Self;

  fn get_file_pointer(&self) -> Result<usize> {
    Ok(self.state.lock().pos)
  }

  fn seek(&mut self, pos: usize) -> Result<()> {
    let state = self.state.get_mut();
    if pos >= state.buffer_start && pos < (state.buffer_start + state.length) {
      // Seeking within the buffer needs no I/O.
      state.pos = pos;
    } else {
      // Invalidate the cache so the next read refills it at the new position.
      state.pos = pos;
      state.buffer_start = pos;
      state.length = 0;
      self.sub_index_input.seek_internal(pos)?;
    }
    Ok(())
  }

  fn length(&self) -> Result<usize> {
    Ok(self.sub_index_input.length())
  }

  fn slice(&self, slice_description: &str, offset: usize, length: usize) -> Result<Self> {
    self
      .sub_index_input
      .slice(slice_description, offset, length)
  }

  type RandomAccessSlice = Self;

  fn random_access_slice(&self, offset: usize, length: usize) -> Result<Self> {
    self.slice("random_access_slice", offset, length)
  }
}

impl<T> RandomAccessInput for BufferedIndexInput<T>
where
  T: BufferedIndexInputBase<Slice = BufferedIndexInput<T>>,
{
  fn length(&self) -> Result<usize> {
    Ok(self.sub_index_input.length())
  }

  fn read_byte(&self, pos: usize) -> Result<u8> {
    let mut guard = self.state.lock();
    let mut state = self.access_state(&mut guard);
    let mut bytes = [0; 1];
    state.resolve_position_in_buffer(pos, 1)?;
    state.read_bytes(pos, 1, &mut bytes, true)?;
    Ok(bytes[0])
  }

  fn read_bytes(&self, pos: usize, len: usize) -> Result<std::borrow::Cow<'_, [u8]>> {
    let mut guard = self.state.lock();
    if len == 0 {
      return Ok(std::borrow::Cow::Borrowed(&[]));
    }
    // Serve the entire range from the current buffer when it fits.
    if let Some(offset) = pos.checked_sub(guard.buffer_start)
      && guard
        .length
        .checked_sub(len)
        .is_some_and(|max| offset <= max)
    {
      return Ok(std::borrow::Cow::Owned(
        guard.buffer.get_ref()[offset..offset + len].to_vec(),
      ));
    }
    let mut state = self.access_state(&mut guard);
    state.resolve_position_in_buffer(pos, len)?;
    if let Some(offset) = pos.checked_sub(state.buffer_start)
      && state
        .length
        .checked_sub(len)
        .is_some_and(|max| offset <= max)
    {
      return Ok(std::borrow::Cow::Owned(
        state.buffer.get_ref()[offset..offset + len].to_vec(),
      ));
    }
    let mut bytes = vec![0; len];
    if len > state.buffer_size && len - state.length >= state.buffer_size {
      // A request wider than the cache resolves its start exactly to pos.
      debug_assert_eq!(pos, state.buffer_start);
      debug_assert!(state.buffer.position() <= u32::MAX as u64);
      let remaining = len - state.length;
      let start = state.buffer_start + state.length;
      let Some(after) = start
        .checked_add(remaining)
        .filter(|&after| after <= state.sub_index_input.length())
      else {
        return Err(LuceneError::eof(format!("read past EOF: {state}")));
      };
      // Keep the original underlying target shape, using the final owner.
      bytes.truncate(remaining);
      let mut output = Cursor::new(bytes);
      state
        .sub_index_input
        .read_internal(&mut output, remaining, start)?;
      debug_assert!(output.position() == (len - state.length) as u64);
      let mut bytes = output.into_inner();
      bytes.resize(len, 0);
      let available = state.length;
      if available > 0 {
        bytes.copy_within(..len - available, available);
        bytes[..available].copy_from_slice(&state.buffer.get_ref()[..available]);
      }
      state.buffer_start = after;
      state.length = 0;
      return Ok(std::borrow::Cow::Owned(bytes));
    }
    state.read_bytes(pos, len, &mut bytes, true)?;
    Ok(std::borrow::Cow::Owned(bytes))
  }

  fn read_short(&self, pos: usize) -> Result<i16> {
    let mut guard = self.state.lock();
    let mut state = self.access_state(&mut guard);
    let mut bytes = [0; BitUtil::SHORT_BYTES];
    state.resolve_position_in_buffer(pos, BitUtil::SHORT_BYTES)?;
    state.read_shorts(pos, 1, &mut bytes, true)?;
    Ok(bytes[0])
  }

  fn read_int(&self, pos: usize) -> Result<i32> {
    let mut guard = self.state.lock();
    let mut state = self.access_state(&mut guard);
    let mut bytes = [0; BitUtil::INT_BYTES];
    state.resolve_position_in_buffer(pos, BitUtil::INT_BYTES)?;
    state.read_ints(pos, 1, &mut bytes, true)?;
    Ok(bytes[0])
  }

  fn read_long(&self, pos: usize) -> Result<i64> {
    let mut guard = self.state.lock();
    let mut state = self.access_state(&mut guard);
    let mut bytes = [0; BitUtil::LONG_BYTES];
    state.resolve_position_in_buffer(pos, BitUtil::LONG_BYTES)?;
    state.read_longs(pos, 1, &mut bytes, true)?;
    Ok(bytes[0])
  }

  fn prefetch(&self, _pos: usize, _len: usize) -> Result<()> {
    Ok(())
  }
}

impl<T> IntReader for BufferedIndexInput<T>
where
  T: BufferedIndexInputBase<Slice = BufferedIndexInput<T>>,
{
  fn read(&mut self, pos: usize) -> Result<i32> {
    let mut access = self.access_mut();
    let mut bytes = [0; BitUtil::INT_BYTES];
    access.resolve_position_in_buffer(pos, BitUtil::INT_BYTES)?;
    access.read_ints(pos, 1, &mut bytes, true)?;
    Ok(bytes[0])
  }
}

/// Default read buffer size, in bytes.
pub const BUFFER_SIZE: usize = 1024;
/// Minimum allowed read buffer size, in bytes.
pub const MIN_BUFFER_SIZE: usize = 8;

/// Read buffer size for merges. Increasing the regular 1,024-byte buffer
/// improves merge throughput, but each merge can open many buffered inputs,
/// so keep the increase modest (LUCENE-888).
pub const MERGE_BUFFER_SIZE: usize = 4096;

#[cfg(test)]
impl<T> BufferedIndexInput<T>
where
  T: BufferedIndexInputBase<Slice = BufferedIndexInput<T>>,
{
  pub fn get_sub_index_input(&self) -> &T {
    &self.sub_index_input
  }
}
