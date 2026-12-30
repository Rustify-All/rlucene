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
use crate::core::store::Checksum;

/// Buffers small updates to a [`Checksum`]. Reading the value flushes pending
/// bytes. Resetting discards pending bytes and resets the wrapped checksum.
pub struct BufferedChecksum<T> {
  buffer: Box<[u8]>,
  buffer_size: usize,
  upto: usize,
  checksum: T,
}

impl<T: Checksum> BufferedChecksum<T> {
  /// Default buffer size: 1024
  pub const DEFAULT_BUFFER_SIZE: usize = 1024;
  /// Wraps `checksum` with a buffer of [`Self::DEFAULT_BUFFER_SIZE`] bytes.
  pub fn new(checksum: T) -> Self {
    Self::with_buffer_size(checksum, Self::DEFAULT_BUFFER_SIZE)
  }
  /// Wraps `checksum` and allocates the buffer lazily. Use a positive `buffer_size`
  /// for single-byte updates. Updates at least as large as the buffer go directly
  /// to the checksum after flushing pending bytes.
  pub fn with_buffer_size(checksum: T, buffer_size: usize) -> Self {
    Self {
      buffer: Box::default(),
      buffer_size,
      upto: 0,
      checksum,
    }
  }
  fn ensure_buffer(&mut self) {
    if self.buffer.is_empty() {
      self.buffer = vec![0; self.buffer_size].into_boxed_slice();
    }
  }

  fn flush(&mut self) {
    if self.upto > 0 {
      self.checksum.update_bytes(&self.buffer, 0, self.upto);
      self.upto = 0;
    }
  }

  pub(crate) fn update_short(&mut self, value: i16) {
    let bytes = value.to_le_bytes();
    self.update_bytes(&bytes, 0, bytes.len());
  }

  pub(crate) fn update_int(&mut self, value: i32) {
    let bytes = value.to_le_bytes();
    self.update_bytes(&bytes, 0, bytes.len());
  }

  pub(crate) fn update_long(&mut self, value: i64) {
    let bytes = value.to_le_bytes();
    self.update_bytes(&bytes, 0, bytes.len());
  }

  pub(crate) fn update_longs(&mut self, values: &[i64], mut offset: usize, mut len: usize) {
    // Validate the same source slice before changing the checksum buffer.
    let longs = &values[offset..offset + len];
    #[cfg(target_endian = "little")]
    if self.buffer_size >= size_of::<i64>() && len >= self.buffer_size.div_ceil(size_of::<i64>()) {
      // The checksum consumes little-endian bytes. A full buffer's worth
      // can bypass staging after any pending prefix has been flushed.
      let bytes = wide::bytemuck::cast_slice(longs);
      self.update_bytes(bytes, 0, bytes.len());
      return;
    }
    // Preserve the existing direct-update path for buffers smaller than a long.
    if self.buffer_size < size_of::<i64>() {
      for value in longs {
        self.update_long(*value);
      }
      return;
    }
    if self.upto > 0 {
      let remaining = ((self.buffer.len() - self.upto) / size_of::<i64>()).min(len);
      for _ in 0..remaining {
        self.update_long(values[offset]);
        offset += 1;
        len -= 1;
      }
      if len == 0 {
        return;
      }
    }
    if len != 0 {
      self.ensure_buffer();
    }
    let capacity = self.buffer_size / size_of::<i64>();
    while len > 0 {
      self.flush();
      let count = capacity.min(len);
      for (bytes, value) in self.buffer[..count * size_of::<i64>()]
        .as_chunks_mut::<{ size_of::<i64>() }>()
        .0
        .iter_mut()
        .zip(&values[offset..offset + count])
      {
        bytes.copy_from_slice(&value.to_le_bytes());
      }
      self.upto += count * size_of::<i64>();
      offset += count;
      len -= count;
    }
  }
}
impl<T: Checksum> Checksum for BufferedChecksum<T> {
  fn update(&mut self, b: u8) {
    debug_assert!(self.buffer_size <= i32::MAX as usize);
    if self.upto == self.buffer_size {
      self.flush();
    }
    self.ensure_buffer();
    self.buffer[self.upto] = b;
    self.upto += 1;
  }

  fn update_bytes(&mut self, bytes: &[u8], offset: usize, len: usize) {
    if len >= self.buffer_size {
      self.flush();
      self
        .checksum
        .update_bytes(&bytes[offset..offset + len], 0, len);
    } else {
      if self.upto + len > self.buffer_size {
        self.flush();
      }
      let bytes = &bytes[offset..offset + len];
      if !bytes.is_empty() {
        self.ensure_buffer();
        self.buffer[self.upto..][..bytes.len()].copy_from_slice(bytes);
      }
      self.upto += len;
    }
  }

  fn get_value(&mut self) -> i64 {
    self.flush();
    self.checksum.get_value()
  }

  fn reset(&mut self) {
    self.checksum.reset();
    self.upto = 0;
  }
}
