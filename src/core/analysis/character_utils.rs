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
use std::fmt;

use crate::core::analysis::reader::Reader;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;

/// Internal utilities for writing tokenizers and token filters.
pub struct CharacterUtils;
impl CharacterUtils {
  /// Allocates a new [`CharacterBuffer`] of `buffer_size` characters. The size
  /// must be positive, or at least two for fills measured in UTF-16 units.
  pub fn new_character_buffer(buffer_size: usize) -> Result<CharacterBuffer> {
    if buffer_size == 0 {
      return Err(LuceneError::illegal_argument("buffer_size must be > 0"));
    }
    Ok(CharacterBuffer::new(vec!['\0'; buffer_size], 0, 0))
  }
  /// Lowercases `buffer[offset..limit]` in place, keeping the first scalar
  /// of each lowercase mapping. Each input character still occupies one
  /// slot, even when its full Unicode mapping would expand.
  pub fn convert_to_lower_case(buffer: &mut [char], offset: usize, limit: usize) {
    debug_assert!(buffer.len() >= limit);
    debug_assert!(offset <= buffer.len());

    for group in buffer[offset..limit].chunks_mut(8) {
      if group.len() == 8
        && (group[0] as u32
          | group[1] as u32
          | group[2] as u32
          | group[3] as u32
          | group[4] as u32
          | group[5] as u32
          | group[6] as u32
          | group[7] as u32)
          < 0x80
      {
        for ch in group {
          *ch = ch.to_ascii_lowercase();
        }
      } else {
        for ch in group {
          *ch = if *ch < '\u{C0}' {
            ch.to_ascii_lowercase()
          } else {
            ch.to_lowercase().next().unwrap_or(*ch)
          };
        }
      }
    }
  }
  /// Uppercases `buffer[offset..limit]` in place. Only the first scalar of
  /// each uppercase mapping is stored, so the slice length stays fixed.
  pub fn get_upper_case(buffer: &mut [char], offset: usize, limit: usize) {
    debug_assert!(buffer.len() >= limit);
    debug_assert!(offset <= buffer.len());

    for ch in &mut buffer[offset..limit] {
      *ch = ch.to_uppercase().next().unwrap_or(*ch);
    }
  }
  /// Copies Rust `char` values into an integer code point buffer.
  /// Returns the number of code points written to the destination.
  #[doc(alias = "toCodePoints")]
  pub fn get_code_points(
    src: &[char],
    src_off: usize,
    src_len: usize,
    dest: &mut [i32],
    dest_off: usize,
  ) -> Result<usize> {
    if src_len > src.len().saturating_sub(src_off) {
      return Err(LuceneError::illegal_argument(
        "src_off + src_len out of bounds",
      ));
    }
    if dest_off > dest.len() || src_len > dest.len().saturating_sub(dest_off) {
      return Err(LuceneError::illegal_argument(
        "dest_off + src_len out of bounds",
      ));
    }

    let mut count = 0;
    for i in 0..src_len {
      dest[dest_off + count] = src[src_off + i] as i32;
      count += 1;
    }
    Ok(count)
  }
  /// Converts integer Unicode scalar values to Rust `char` values.
  /// Returns the number of characters written to the destination.
  #[doc(alias = "toChars")]
  pub fn get_chars(
    src: &[i32],
    src_off: usize,
    src_len: usize,
    dest: &mut [char],
    dest_off: usize,
  ) -> Result<usize> {
    let mut written = 0;
    for &cp_i64 in &src[src_off..src_off + src_len] {
      let cp = u32::try_from(cp_i64)
        .map_err(|_| LuceneError::illegal_argument("code point must be >= 0"))?;
      let ch = std::char::from_u32(cp)
        .ok_or_else(|| LuceneError::illegal_argument("invalid Unicode code point"))?;
      dest[dest_off + written] = ch;
      written += 1;
    }

    Ok(written)
  }
  /// Reads up to `num_chars` Rust characters from `reader`, starting at buffer
  /// offset zero. A Rust `char` always holds a complete Unicode scalar value.
  ///
  /// Returns `false` exactly when a read reaches EOF during the fill. Check
  /// [`CharacterBuffer::get_length`] for data even when the result is `false`.
  /// Propagates I/O errors from the reader.
  pub fn fill_with_num<R>(
    buffer: &mut CharacterBuffer,
    reader: &mut R,
    num_chars: usize,
  ) -> Result<bool>
  where
    R: Reader,
  {
    if num_chars < 1 || num_chars > buffer.buffer.len() {
      return Err(LuceneError::illegal_argument(
        "num_chars must be >= 1 and <= buffer size",
      ));
    }
    let offset = 0;
    buffer.offset = 0;
    let read = Self::read_fully(reader, &mut buffer.buffer, offset, num_chars)?;
    buffer.length = read;
    Ok(read == num_chars)
  }

  /// Fills a buffer using a budget of UTF-16 code units. This determines
  /// which characters are buffered at each fill even though both the reader
  /// and the buffer use `char` values.
  ///
  /// Starting at offset zero, read up to `num_chars` UTF-16 units. A supplementary
  /// code point that would straddle the boundary is saved for the next fill,
  /// so the current fill may contain only `num_chars - 1` units even with input
  /// remaining. This preserves surrogate pairs across buffer boundaries.
  ///
  /// Returns `false` only when a read reaches EOF. The final buffer can still
  /// contain data. I/O errors propagate from the reader.
  pub(crate) fn fill_with_utf16_num<R: Reader>(
    buffer: &mut CharacterBuffer,
    reader: &mut R,
    num_chars: usize,
  ) -> Result<bool> {
    if num_chars < 2 || num_chars > buffer.buffer.len() {
      return Err(LuceneError::illegal_argument(
        "numChars must be >= 2 and <= the buffer size",
      ));
    }
    buffer.offset = 0;
    let mut length = 0;
    let mut units_left = num_chars;

    // Restore the previously saved trailing code point.
    if let Some(ch) = buffer.trailing_code_point.take() {
      buffer.buffer[0] = ch;
      length = 1;
      units_left -= 2;
    }
    while units_left > 0 {
      // Each scalar takes at most two units. Only the last single-unit
      // request can read a scalar that needs to be saved for the next fill.
      let to_read = (units_left / 2).max(1);
      let count = reader.read_range(&mut buffer.buffer, length, to_read)?;
      // The reader is exhausted. Keep all complete characters in the partial fill.
      if count == -1 {
        buffer.length = length;
        return Ok(false);
      }
      let count = count as usize;
      let units = buffer.buffer[length..length + count]
        .iter()
        .map(|ch| ch.len_utf16())
        .sum::<usize>();
      if units > units_left {
        buffer.trailing_code_point = Some(buffer.buffer[length]);
        break;
      }
      length += count;
      units_left -= units;
    }
    buffer.length = length;
    Ok(true)
  }
  /// Calls [`Self::fill_with_num`] with the full buffer length.
  pub fn fill<R>(buffer: &mut CharacterBuffer, reader: &mut R) -> Result<bool>
  where
    R: Reader,
  {
    Self::fill_with_num(buffer, reader, buffer.buffer.len())
  }
  pub fn read_fully<R>(
    reader: &mut R,
    dest: &mut [char],
    offset: usize,
    len: usize,
  ) -> Result<usize>
  where
    R: Reader,
  {
    let mut read = 0;
    while read < len {
      let r = reader.read_range(dest, offset + read, len - read)?;
      if r == -1 {
        break;
      }
      read += r as usize;
    }
    Ok(read)
  }
}

/// An I/O buffer for use with [`CharacterUtils::fill`].
pub struct CharacterBuffer {
  pub(crate) buffer: Vec<char>,
  pub(crate) offset: usize,
  pub(crate) length: usize,
  trailing_code_point: Option<char>,
}
impl CharacterBuffer {
  pub fn new<B>(buffer: B, offset: usize, length: usize) -> Self
  where
    B: Into<Vec<char>>,
  {
    CharacterBuffer {
      buffer: buffer.into(),
      offset,
      length,
      trailing_code_point: None,
    }
  }
  /// Returns the internal buffer
  pub fn get_buffer(&self) -> &[char] {
    &self.buffer
  }

  /// Returns the data offset in the internal buffer.
  pub fn get_offset(&self) -> usize {
    self.offset
  }
  /// Return the length of the data in the internal buffer starting at [`Self::get_offset`].
  pub fn get_length(&self) -> usize {
    self.length
  }

  /// Clears the offset, valid length and saved trailing character for
  /// reuse. The allocated buffer and its old contents are retained.
  pub fn reset(&mut self) {
    self.offset = 0;
    self.length = 0;
    self.trailing_code_point = None;
  }
}

impl fmt::Display for CharacterBuffer {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for ch in &self.buffer[self.offset..self.offset + self.length] {
      write!(f, "{ch}")?;
    }
    Ok(())
  }
}
