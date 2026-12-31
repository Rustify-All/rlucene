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
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

const NOMARKER: char = '\u{ffff}';
/// Start of heading.
pub const START_OF_HEADING_MARKER: char = '\u{0001}';
/// Information separator one.
pub const INFORMATION_SEPARATOR_MARKER: char = '\u{001f}';
/// Private use marker U+EC00.
pub const PUA_EC00_MARKER: char = '\u{ec00}';
/// Right-to-left mark.
pub const RTL_DIRECTION_MARKER: char = '\u{200f}';

/// Reverses terms by Unicode code point while preserving offsets and positions. For example,
/// `country` becomes `yrtnuoc`. Supplying `START_OF_HEADING_MARKER` prefixes the result with
/// U+0001, allowing reversed terms to be distinguished for leading wildcard searches.
pub struct ReverseStringFilter<T> {
  base: TokenFilterBase<T>,
  marker: char,
}
impl<T: TokenStream> ReverseStringFilter<T> {
  /// Reverses the input terms without a marker.
  pub fn new(input: T) -> Self {
    Self::with_marker(input, NOMARKER)
  }
  /// Appends the marker before reversal so it becomes the first character. U+FFFF disables
  /// marking.
  pub fn with_marker(mut input: T, marker: char) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      base: TokenFilterBase::new(input),
      marker,
    }
  }
}
impl<T: TokenStream> TokenStream for ReverseStringFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    let mut len = att.length()?;
    if self.marker != NOMARKER {
      len += 1;
      att.resize_buffer(len)?[len - 1] = self.marker;
    }
    // Each element is one Unicode scalar, including supplementary characters.
    att.buffer_mut()?[..len].reverse();
    att.set_length(len)?;
    Ok(true)
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }
  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
}
impl<T: TokenStream> TokenFilter for ReverseStringFilter<T> {}
impl<T: TokenStream> Closeable for ReverseStringFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

/// Returns the characters in reverse code point order.
pub fn reverse(input: &str) -> String {
  let mut output = String::with_capacity(input.len());
  output.extend(input.chars().rev());
  output
}

/// Reverses a UTF-16 buffer while keeping surrogate pairs intact.
pub fn reverse_buffer(buffer: &mut [u16]) {
  reverse_range(buffer, 0, buffer.len())
}

/// Reverses the first len UTF-16 units.
pub fn reverse_prefix(buffer: &mut [u16], len: usize) {
  reverse_range(buffer, 0, len)
}

/// Reverses a range measured in UTF-16 units. A pair crossing a boundary is split.
pub fn reverse_range(buffer: &mut [u16], start: usize, len: usize) {
  // Adapted from Apache Harmony’s AbstractStringBuilder.reverse0.
  if len < 2 {
    return;
  }
  let mut end = start + len - 1;
  let mut front_high = buffer[start];
  let mut end_low = buffer[end];
  let mut allow_front_sur = true;
  let mut allow_end_sur = true;
  let mid = start + (len >> 1);
  let mut i = start;
  while i < mid {
    let front_low = buffer[i + 1];
    let end_high = buffer[end - 1];
    let sur_at_front = allow_front_sur && is_surrogate_pair(front_high, front_low);
    if sur_at_front && len < 3 {
      // A single complete pair is already in order.
      return;
    }
    let sur_at_end = allow_end_sur && is_surrogate_pair(end_high, end_low);
    allow_front_sur = true;
    allow_end_sur = true;
    if sur_at_front == sur_at_end {
      if sur_at_front {
        // Swap two pairs without reversing the units inside either pair.
        buffer[end] = front_low;
        end -= 1;
        buffer[end] = front_high;
        buffer[i] = end_high;
        i += 1;
        buffer[i] = end_low;
        front_high = buffer[i + 1];
        end_low = buffer[end - 1];
      } else {
        // Both ends hold single units.
        buffer[end] = front_high;
        buffer[i] = end_low;
        front_high = front_low;
        end_low = end_high;
      }
    } else if sur_at_front {
      // Only the front holds a pair. Move its low surrogate now and carry the high one.
      buffer[end] = front_low;
      buffer[i] = end_low;
      end_low = end_high;
      allow_front_sur = false;
    } else {
      // Only the back holds a pair. Move its high surrogate now and carry the low one.
      buffer[end] = front_high;
      buffer[i] = end_high;
      front_high = front_low;
      allow_end_sur = false;
    }
    i += 1;
    end -= 1;
  }
  // An odd-length range may still have a carried unit for the middle slot.
  if len & 1 == 1 && !(allow_front_sur && allow_end_sur) {
    buffer[end] = if allow_front_sur { end_low } else { front_high };
  }
}
fn is_surrogate_pair(high: u16, low: u16) -> bool {
  (0xd800..=0xdbff).contains(&high) && (0xdc00..=0xdfff).contains(&low)
}
