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
use std::borrow::Cow;
use std::ops::Deref;
use std::sync::Arc;

use crate::analysis::common::analysis_impl::charfilter::html_strip_char_filter::HTMLStripCharFilter;
use crate::analysis::common::analysis_impl::charfilter::mapping_char_filter::MappingCharFilter;
use crate::analysis::common::analysis_impl::cjk::cjk_width_char_filter::CJKWidthCharFilter;
use crate::analysis::common::analysis_impl::pattern::pattern_replace_char_filter::PatternReplaceCharFilter;
use crate::core::analysis::char_filter::CharFilter;
#[cfg(test)]
use crate::test::core::analysis::test_delegating_analyzer_wrapper::DummyCharFilter;
#[cfg(test)]
use crate::test_framework::core::analysis::char_filter::{CharFilter1, CharFilter2};
#[cfg(test)]
use crate::test_framework::core::analysis::mock_char_filter::MockCharFilter;
#[cfg(test)]
use crate::test_framework::core::analysis::mock_reader_wrapper::MockReaderWrapper;
#[cfg(test)]
use crate::test_framework::core::analysis::standard::test_standard_analyzer::SpoonFeedMaxCharsReaderWrapper;

use crate::core::analysis::reusable_string_reader::ReusableStringReader;
use crate::core::analysis::tokenizer::IllegalStateReader;
use crate::core::util::error::lucene_error::{LuceneError, Result};

pub trait Reader {
  /// Returns the next Unicode scalar as an integer, or `-1` at EOF.
  fn read(&mut self) -> Result<i32> {
    let mut cb = [char::from(0); 1];
    if self.read_range(&mut cb, 0, 1)? == -1 {
      return Ok(-1);
    }
    Ok(cb[0] as i32)
  }
  fn read_buf(&mut self, cbuf: &mut [char]) -> Result<i32> {
    self.read_range(cbuf, 0, cbuf.len())
  }
  /// Reads up to `len` characters into `buf` starting at `off`. Returns
  /// the number of Rust `char` values written. A nonempty request must
  /// return a positive count, `-1` at EOF, or an error.
  fn read_range(&mut self, buf: &mut [char], off: usize, len: usize) -> Result<i32>;

  /// Reads UTF-16 code units, returning -1 at EOF or 0 for an empty slice.
  ///
  /// Keep `pending_low` with the destination stream, initially `None`. A pair
  /// split at the end of `buf` leaves its low surrogate for the next call.
  /// Clear it on reset and drain it before switching to scalar reads.
  fn read_utf16(&mut self, buf: &mut [u16], pending_low: &mut Option<u16>) -> Result<i32> {
    if buf.is_empty() {
      return Ok(0);
    }
    if let Some(low) = pending_low.take() {
      buf[0] = low;
      return Ok(1);
    }
    // Scalar-only readers may transform the input. Keep a single read per
    // batch and allow at most one trailing unit even for supplementary text.
    const MAX_CHARS: usize = 512;
    let requested = buf.len().div_ceil(2).min(MAX_CHARS);
    // Avoid initializing a full batch for a short tail.
    let chars: &mut [char] = if requested <= 64 {
      &mut ['\0'; 64]
    } else {
      &mut ['\0'; MAX_CHARS]
    };
    let count = self.read_range(chars, 0, requested)?;
    if count <= 0 {
      return Ok(-1);
    }
    Ok(encode_utf16(
      chars[..count as usize].iter().copied(),
      buf,
      pending_low,
    ))
  }
  /// Maps an output offset through the reader chain. Plain readers preserve offsets.
  fn correct_input_offset(&self, off: i32) -> i32 {
    off
  }
  /// Rewinds readers that support reset.
  fn reset(&mut self) -> Result<()> {
    Err(LuceneError::unsupported_operation("reset not supported"))
  }
  fn close(&mut self) -> Result<()>;
}

fn encode_utf16<I: Iterator<Item = char>>(
  chars: I,
  buf: &mut [u16],
  pending_low: &mut Option<u16>,
) -> i32 {
  let mut written = 0;
  for ch in chars {
    if ch.len_utf16() == 1 {
      buf[written] = ch as u16;
      written += 1;
    } else if written + 1 < buf.len() {
      ch.encode_utf16(&mut buf[written..]);
      written += 2;
    } else {
      let mut pair = [0; 2];
      ch.encode_utf16(&mut pair);
      buf[written] = pair[0];
      *pending_low = Some(pair[1]);
      written += 1;
    }
    if written == buf.len() {
      break;
    }
  }
  written as i32
}

pub(super) fn read_utf16_from_str(
  source: &str,
  pos: &mut usize,
  buf: &mut [u16],
  pending_low: &mut Option<u16>,
) -> i32 {
  if buf.is_empty() {
    return 0;
  }
  if let Some(low) = pending_low.take() {
    buf[0] = low;
    return 1;
  }
  let remaining = &source[*pos..];
  if remaining.is_empty() {
    return -1;
  }
  let bytes = remaining.as_bytes();
  let len = bytes.len().min(buf.len());
  if len >= 16 && (bytes[0] | bytes[len - 1]) < 0x80 && bytes[..len].is_ascii() {
    for (dest, &byte) in buf[..len].iter_mut().zip(bytes) {
      *dest = u16::from(byte);
    }
    *pos += len;
    return len as i32;
  }
  let mut chars = remaining.chars();
  let written = encode_utf16(&mut chars, buf, pending_low);
  *pos = source.len() - chars.as_str().len();
  written
}

#[derive(Debug, Clone)]
pub enum ReaderEnum {
  ReusedString(ReusableStringReader),
  IllegalState(IllegalStateReader),
  String(StringReader),
  /// A string reader backed by one immutable shared text allocation.
  SharedText(StringReader<Arc<str>>),
  Mapping(Box<MappingCharFilter>),
  HtmlStrip(Box<HTMLStripCharFilter>),
  PatternReplace(Box<PatternReplaceCharFilter>),
  CJKWidth(Box<CJKWidthCharFilter>),
  #[cfg(test)]
  DummyCharFilter(DummyCharFilter),
  #[cfg(test)]
  CharFilter1(CharFilter1),
  #[cfg(test)]
  CharFilter2(CharFilter2),
  #[cfg(test)]
  MockCharFilter(MockCharFilter),
  #[cfg(test)]
  MockReaderWrapper(MockReaderWrapper),
  #[cfg(test)]
  SpoonFeedMaxCharsReaderWrapper(SpoonFeedMaxCharsReaderWrapper),
}
// for std::mem::take
impl Default for ReaderEnum {
  fn default() -> Self {
    ReaderEnum::IllegalState(IllegalStateReader)
  }
}

// Select the destination type at compile time and dispatch the reader once per batch.
trait ReadBuffer {
  fn read_from<R: Reader>(self, reader: &mut R) -> Result<i32>;
}

impl ReadBuffer for (&mut [char], usize, usize) {
  fn read_from<R: Reader>(self, reader: &mut R) -> Result<i32> {
    let (buf, off, len) = self;
    reader.read_range(buf, off, len)
  }
}

impl ReadBuffer for (&mut [u16], &mut Option<u16>) {
  fn read_from<R: Reader>(self, reader: &mut R) -> Result<i32> {
    let (buf, pending_low) = self;
    reader.read_utf16(buf, pending_low)
  }
}

impl ReaderEnum {
  pub fn correct_offset(&self, corrected: i32) -> i32 {
    match self {
      ReaderEnum::Mapping(r) => r.correct_offset(corrected),
      ReaderEnum::HtmlStrip(r) => r.correct_offset(corrected),
      ReaderEnum::PatternReplace(r) => r.correct_offset(corrected),
      ReaderEnum::CJKWidth(r) => r.correct_offset(corrected),
      #[cfg(test)]
      ReaderEnum::DummyCharFilter(r) => r.correct_offset(corrected),
      #[cfg(test)]
      ReaderEnum::CharFilter1(r) => r.correct_offset(corrected),
      #[cfg(test)]
      ReaderEnum::CharFilter2(r) => r.correct_offset(corrected),
      #[cfg(test)]
      ReaderEnum::MockCharFilter(r) => r.correct_offset(corrected),
      // not a CharFilter
      _ => corrected,
    }
  }
}
impl Reader for ReaderEnum {
  fn correct_input_offset(&self, off: i32) -> i32 {
    self.correct_offset(off)
  }

  fn reset(&mut self) -> Result<()> {
    match self {
      Self::String(r) => r.reset(),
      Self::SharedText(r) => r.reset(),
      Self::Mapping(r) => r.reset(),
      _ => Err(LuceneError::unsupported_operation("reset not supported")),
    }
  }

  fn read(&mut self) -> Result<i32> {
    match self {
      ReaderEnum::ReusedString(r) => r.read(),
      ReaderEnum::IllegalState(r) => r.read(),
      ReaderEnum::String(r) => r.read(),
      ReaderEnum::SharedText(r) => r.read(),
      ReaderEnum::Mapping(r) => r.read(),
      ReaderEnum::HtmlStrip(r) => r.read(),
      ReaderEnum::PatternReplace(r) => r.read(),
      ReaderEnum::CJKWidth(r) => r.read(),
      #[cfg(test)]
      ReaderEnum::DummyCharFilter(r) => r.read(),
      #[cfg(test)]
      ReaderEnum::CharFilter1(r) => r.read(),
      #[cfg(test)]
      ReaderEnum::CharFilter2(r) => r.read(),
      #[cfg(test)]
      ReaderEnum::MockCharFilter(r) => r.read(),
      #[cfg(test)]
      ReaderEnum::MockReaderWrapper(r) => r.read(),
      #[cfg(test)]
      ReaderEnum::SpoonFeedMaxCharsReaderWrapper(r) => r.read(),
    }
  }

  fn read_range(&mut self, buf: &mut [char], off: usize, len: usize) -> Result<i32> {
    self.read_into((buf, off, len))
  }

  fn read_utf16(&mut self, buf: &mut [u16], pending_low: &mut Option<u16>) -> Result<i32> {
    self.read_into((buf, pending_low))
  }

  fn close(&mut self) -> Result<()> {
    match self {
      ReaderEnum::ReusedString(r) => r.close(),
      ReaderEnum::IllegalState(r) => r.close(),
      ReaderEnum::String(r) => r.close(),
      ReaderEnum::SharedText(r) => r.close(),
      ReaderEnum::Mapping(r) => Reader::close(r.as_mut()),
      ReaderEnum::HtmlStrip(r) => Reader::close(r.as_mut()),
      ReaderEnum::PatternReplace(r) => Reader::close(r.as_mut()),
      ReaderEnum::CJKWidth(r) => Reader::close(r.as_mut()),
      #[cfg(test)]
      ReaderEnum::DummyCharFilter(r) => CharFilter::close(r),
      #[cfg(test)]
      ReaderEnum::CharFilter1(r) => CharFilter::close(r),
      #[cfg(test)]
      ReaderEnum::CharFilter2(r) => CharFilter::close(r),
      #[cfg(test)]
      ReaderEnum::MockCharFilter(r) => CharFilter::close(r),
      #[cfg(test)]
      ReaderEnum::MockReaderWrapper(r) => r.close(),
      #[cfg(test)]
      ReaderEnum::SpoonFeedMaxCharsReaderWrapper(r) => r.close(),
    }
  }
}

impl ReaderEnum {
  #[inline]
  fn read_into<B: ReadBuffer>(&mut self, buf: B) -> Result<i32> {
    match self {
      ReaderEnum::ReusedString(r) => buf.read_from(r),
      ReaderEnum::IllegalState(r) => buf.read_from(r),
      ReaderEnum::String(r) => buf.read_from(r),
      ReaderEnum::SharedText(r) => buf.read_from(r),
      ReaderEnum::Mapping(r) => buf.read_from(r.as_mut()),
      ReaderEnum::HtmlStrip(r) => buf.read_from(r.as_mut()),
      ReaderEnum::PatternReplace(r) => buf.read_from(r.as_mut()),
      ReaderEnum::CJKWidth(r) => buf.read_from(r.as_mut()),
      #[cfg(test)]
      ReaderEnum::DummyCharFilter(r) => buf.read_from(r),
      #[cfg(test)]
      ReaderEnum::CharFilter1(r) => buf.read_from(r),
      #[cfg(test)]
      ReaderEnum::CharFilter2(r) => buf.read_from(r),
      #[cfg(test)]
      ReaderEnum::MockCharFilter(r) => buf.read_from(r),
      #[cfg(test)]
      ReaderEnum::MockReaderWrapper(r) => buf.read_from(r),
      #[cfg(test)]
      ReaderEnum::SpoonFeedMaxCharsReaderWrapper(r) => buf.read_from(r),
    }
  }
}

impl<'a> From<&'a str> for ReaderEnum {
  fn from(text: &'a str) -> Self {
    let mut reader = ReusableStringReader::new();
    reader.set_value(text);
    ReaderEnum::ReusedString(reader)
  }
}

impl From<&String> for ReaderEnum {
  fn from(text: &String) -> Self {
    ReaderEnum::from(text.as_str())
  }
}

impl From<String> for ReaderEnum {
  fn from(text: String) -> Self {
    ReaderEnum::String(StringReader::from(text))
  }
}

impl From<Arc<String>> for ReaderEnum {
  fn from(text: Arc<String>) -> Self {
    ReaderEnum::String(StringReader::from(text))
  }
}
impl From<ReusableStringReader> for ReaderEnum {
  fn from(reader: ReusableStringReader) -> Self {
    ReaderEnum::ReusedString(reader)
  }
}
impl From<IllegalStateReader> for ReaderEnum {
  fn from(reader: IllegalStateReader) -> Self {
    ReaderEnum::IllegalState(reader)
  }
}
impl From<StringReader> for ReaderEnum {
  fn from(reader: StringReader) -> Self {
    ReaderEnum::String(reader)
  }
}

/// A character stream whose source is a string.
///
/// Input is stored as UTF-8. Scalar and UTF-16 reads share a byte position.
#[derive(Debug, Clone)]
pub struct StringReader<S = Arc<String>> {
  pub(crate) source: Option<S>,
  pub(crate) next: usize,
}

impl StringReader {
  pub fn new<'a, T>(s: T) -> Self
  where
    T: Into<Cow<'a, str>>,
  {
    Self::from(s.into().into_owned())
  }

  fn check_range(buf_len: usize, off: usize, len: usize) -> Result<usize> {
    let end = off
      .checked_add(len)
      .ok_or_else(|| LuceneError::illegal_argument("IndexOutOfBounds: off+len overflow"))?;
    if off > buf_len || end > buf_len {
      return Err(LuceneError::illegal_argument(
        "IndexOutOfBounds: off+len exceeds buffer length",
      ));
    }
    Ok(end)
  }

  #[inline(never)]
  fn read_utf8<const COUNT_UTF16: bool>(source: &str, buf: &mut [char]) -> (i32, usize, usize) {
    let bytes = source.as_bytes();
    let to_read = buf.len().min(bytes.len());
    let ascii_prefix = if to_read >= 64 && (bytes[0] | bytes[15]) < 0x80 {
      bytes[..to_read]
        .as_chunks::<16>()
        .0
        .iter()
        .take_while(|&&block| wide::u8x16::from_array(block).to_bitmask() == 0)
        .count()
        * 16
    } else {
      0
    };
    for (dest, &byte) in buf[..ascii_prefix].iter_mut().zip(bytes) {
      *dest = byte as char;
    }
    if ascii_prefix != 0 && buf.len() - ascii_prefix >= 16 {
      let (read, units, consumed) =
        Self::read_ascii_runs::<COUNT_UTF16>(&source[ascii_prefix..], &mut buf[ascii_prefix..]);
      return (
        (ascii_prefix + read) as i32,
        ascii_prefix + units,
        ascii_prefix + consumed,
      );
    }
    let mut read = ascii_prefix;
    let mut supplementary = 0;
    // The prefix consists of ASCII bytes, so the suffix starts on a character boundary.
    let mut chars = source[ascii_prefix..].chars();
    for (dest, ch) in buf[ascii_prefix..].iter_mut().zip(chars.by_ref()) {
      *dest = ch;
      read += 1;
      if COUNT_UTF16 {
        supplementary += usize::from(ch.len_utf16() == 2);
      }
    }
    let consumed = source.len() - chars.as_str().len();
    (read as i32, read + supplementary, consumed)
  }
  #[inline(never)]
  fn read_ascii_runs<const COUNT_UTF16: bool>(
    source: &str,
    buf: &mut [char],
  ) -> (usize, usize, usize) {
    let mut chars = source.chars();
    let mut read = 0;
    let mut supplementary = 0;
    let (groups, tail) = buf.as_chunks_mut::<16>();
    for group in groups {
      let rest = chars.as_str();
      if rest.is_empty() {
        break;
      }
      if let Some(&bytes) = rest.as_bytes().first_chunk::<16>()
        && wide::u8x16::from_array(bytes).to_bitmask() == 0
      {
        *group = bytes.map(char::from);
        chars = rest[16..].chars();
        read += 16;
      } else {
        for (dest, ch) in group.iter_mut().zip(chars.by_ref()) {
          *dest = ch;
          read += 1;
          if COUNT_UTF16 {
            supplementary += usize::from(ch.len_utf16() == 2);
          }
        }
      }
    }
    for (dest, ch) in tail.iter_mut().zip(chars.by_ref()) {
      *dest = ch;
      read += 1;
      if COUNT_UTF16 {
        supplementary += usize::from(ch.len_utf16() == 2);
      }
    }
    (
      read,
      read + supplementary,
      source.len() - chars.as_str().len(),
    )
  }
}

impl<S> StringReader<S>
where
  S: Deref,
  S::Target: AsRef<str>,
{
  #[inline]
  pub(crate) fn read_range_with_units<const COUNT_UTF16: bool>(
    &mut self,
    buf: &mut [char],
    off: usize,
    len: usize,
  ) -> Result<(i32, usize)> {
    let s: &str = self
      .source
      .as_deref()
      .map(AsRef::as_ref)
      .ok_or_else(|| LuceneError::illegal_state("Stream closed"))?;
    StringReader::check_range(buf.len(), off, len)?;
    if self.next >= s.len() {
      return Ok((if len == 0 { 0 } else { -1 }, 0));
    }
    let bytes = &s.as_bytes()[self.next..];
    let to_read = len.min(bytes.len());
    if to_read >= 16 && (bytes[0] | bytes[to_read - 1]) < 0x80 && bytes[..to_read].is_ascii() {
      for (dest, &byte) in buf[off..off + to_read].iter_mut().zip(bytes) {
        *dest = byte as char;
      }
      self.next += to_read;
      return Ok((to_read as i32, to_read));
    }
    let (read, units, consumed) =
      StringReader::read_utf8::<COUNT_UTF16>(&s[self.next..], &mut buf[off..off + len]);
    self.next += consumed;
    Ok((read, units))
  }
}

impl From<Arc<String>> for StringReader {
  fn from(text: Arc<String>) -> Self {
    Self {
      source: Some(text),
      next: 0,
    }
  }
}

impl From<String> for StringReader {
  fn from(text: String) -> Self {
    Self::from(Arc::new(text))
  }
}

impl<S> Reader for StringReader<S>
where
  S: Deref,
  S::Target: AsRef<str>,
{
  fn read(&mut self) -> Result<i32> {
    let s: &str = self
      .source
      .as_deref()
      .map(AsRef::as_ref)
      .ok_or_else(|| LuceneError::illegal_state("Stream closed"))?;
    if self.next >= s.len() {
      return Ok(-1);
    }
    let ch = s
      .get(self.next..)
      .and_then(|tail| tail.chars().next())
      .ok_or_else(|| {
        LuceneError::illegal_state("Reader position is not a UTF-8 character boundary")
      })?;
    self.next += ch.len_utf8();
    Ok(ch as i32)
  }

  fn read_range(&mut self, buf: &mut [char], off: usize, len: usize) -> Result<i32> {
    Ok(self.read_range_with_units::<false>(buf, off, len)?.0)
  }

  fn read_utf16(&mut self, buf: &mut [u16], pending_low: &mut Option<u16>) -> Result<i32> {
    let s = self
      .source
      .as_deref()
      .map(AsRef::as_ref)
      .ok_or_else(|| LuceneError::illegal_state("Stream closed"))?;
    Ok(read_utf16_from_str(s, &mut self.next, buf, pending_low))
  }

  fn reset(&mut self) -> Result<()> {
    if self.source.is_none() {
      return Err(LuceneError::illegal_state("Stream closed"));
    }
    self.next = 0;
    Ok(())
  }

  fn close(&mut self) -> Result<()> {
    self.source = None;
    Ok(())
  }
}
