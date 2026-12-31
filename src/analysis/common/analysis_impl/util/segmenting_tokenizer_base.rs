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
use super::char_array_iterator::CharArrayIterator;
use crate::core::analysis::reader::{Reader, ReaderEnum};
use crate::core::analysis::token_stream::{TokenStream, default_attribute};
use crate::core::analysis::tokenizer::{Tokenizer, TokenizerBase};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use icu_segmenter::SentenceSegmenter;

pub const BUFFERMAX: usize = 1024;

/// Boundaries relative to the selected UTF-16 range. Each stream owns its cursor.
pub trait BreakIterator {
  fn set_text(&mut self, text: &CharArrayIterator<'_>);
  fn current(&self) -> Option<usize>;
  /// Borrows the array passed to `set_text` for this step only.
  fn next(&mut self, buffer: &[u16]) -> Option<usize>;
}

/// ICU4X sentence boundaries for the invariant locale.
#[derive(Default)]
pub struct IcuSentenceIterator {
  segmenter: SentenceSegmenter,
  start: usize,
  limit: usize,
  current: Option<usize>,
}

impl BreakIterator for IcuSentenceIterator {
  fn set_text(&mut self, text: &CharArrayIterator<'_>) {
    self.start = text.get_start();
    self.limit = self.start + text.get_length();
    self.current = Some(0);
  }

  fn current(&self) -> Option<usize> {
    self.current
  }

  fn next(&mut self, buffer: &[u16]) -> Option<usize> {
    let current = self.current?;
    let remaining = &buffer[self.start + current..self.limit];
    // ICU4X emits 0 first. Start at the last boundary so no consumed text
    // is scanned again and no borrow of the refillable buffer escapes.
    self.current = self
      .segmenter
      .segment_utf16(remaining)
      .nth(1)
      .map(|end| current + end);
    self.current
  }
}

/// Operations supplied by the word tokenizer used with [`SegmentingTokenizerBase`].
pub trait SentenceTokenizer {
  /// Returns true at an unambiguous sentence boundary.
  fn is_safe_end(&self, ch: u16) -> bool {
    ch == 0x000d || ch == 0x000a || ch == 0x0085 || ch == 0x2028 || ch == 0x2029
  }
  /// Selects a sentence from the current buffer for subsequent word extraction.
  fn set_next_sentence(&mut self, buffer: &[u16], sentence_start: usize, sentence_end: usize);
  /// Emits one word, or returns false when this sentence is exhausted.
  fn increment_word(
    &mut self,
    buffer: &[u16],
    offset: i32,
    input: &ReaderEnum,
    att: &mut Attributes,
  ) -> Result<bool>;
  fn reset(&mut self) {}
}

/// Splits input into sentences and delegates word extraction to a tokenizer that needs sentence
/// context, such as a CJK segmenter. The tokenizer can mark boundaries for downstream filters
/// with an attribute, an extra token or a position increment.
pub struct SegmentingTokenizerBase<I, S> {
  base: TokenizerBase,
  buffer: [u16; BUFFERMAX],
  // Number of UTF-16 units currently in the buffer.
  length: usize,
  // Portion of the buffer that can be evaluated safely.
  usable_length: usize,
  // Accumulated offset of previous buffers.
  offset: i32,
  iterator: I,
  pending_low: Option<u16>,
  sub: S,
}

impl<I: BreakIterator, S: SentenceTokenizer> SegmentingTokenizerBase<I, S> {
  /// Creates a tokenizer with default attributes. Give each stream its own sentence iterator.
  pub fn new(iterator: I, sub: S) -> Result<Self> {
    Ok(Self::with_att(default_attribute()?, iterator, sub))
  }
  /// Uses the supplied attributes and takes ownership of the sentence iterator and word
  /// tokenizer.
  pub fn with_att(mut att: Attributes, iterator: I, sub: S) -> Self {
    att.ensure_packed_token_attributes(&[AttributeKey::Offset]);
    Self {
      base: TokenizerBase::new(att),
      buffer: [0; BUFFERMAX],
      length: 0,
      usable_length: 0,
      offset: 0,
      iterator,
      pending_low: None,
      sub,
    }
  }
}

impl<I: BreakIterator, S: SentenceTokenizer> TokenStream for SegmentingTokenizerBase<I, S> {
  type Attrs = Attributes;
  fn increment_token(&mut self) -> Result<bool> {
    if self.length == 0 || !self.increment_word()? {
      while !self.increment_sentence()? {
        self.refill()?;
        if self.length == 0 {
          // No input remains after the refill.
          return Ok(false);
        }
      }
    }
    Ok(true)
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.pending_low = None;
    let mut wrapper = CharArrayIterator::new_sentence_instance();
    wrapper.set_text(&self.buffer, 0, 0);
    self.iterator.set_text(&wrapper);
    self.length = 0;
    self.usable_length = 0;
    self.offset = 0;
    self.sub.reset();
    Ok(())
  }
  fn end(&mut self) -> Result<()> {
    self.base.end()?;
    let final_offset = self.correct_offset(self.offset + self.length as i32);
    self
      .get_attribute_source_mut()
      .set_offset(final_offset, final_offset)
  }
  fn get_attribute_source(&self) -> &Attributes {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.get_attribute_source_mut()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
}

impl<I: BreakIterator, S: SentenceTokenizer> SegmentingTokenizerBase<I, S> {
  // Find the last unambiguous break and return the index immediately after it.
  fn find_safe_end(&self) -> Option<usize> {
    for i in (0..self.length).rev() {
      if self.sub.is_safe_end(self.buffer[i]) {
        return Some(i + 1);
      }
    }
    None
  }

  fn refill(&mut self) -> Result<()> {
    // Advance past the processed prefix and preserve any incomplete sentence for the next read.
    self.offset += self.usable_length as i32;
    let leftover = self.length - self.usable_length;
    self.buffer.copy_within(self.usable_length..self.length, 0);
    let requested = self.buffer.len() - leftover;
    let returned = Self::read(
      &mut self.base.input,
      &mut self.buffer,
      leftover,
      requested,
      &mut self.pending_low,
    )?;
    self.length = returned + leftover;
    self.usable_length = if returned < requested {
      // Reader has been emptied, process the rest.
      self.length
    } else {
      // Stop at a safe boundary if possible. A full buffer without one may truncate a token.
      self.find_safe_end().unwrap_or(self.length)
    };
    let mut wrapper = CharArrayIterator::new_sentence_instance();
    wrapper.set_text(&self.buffer, 0, self.usable_length);
    self.iterator.set_text(&wrapper);
    Ok(())
  }

  /// Read fully starting at a possibly nonzero offset.
  fn read<R: Reader>(
    input: &mut R,
    buffer: &mut [u16],
    offset: usize,
    length: usize,
    pending_low: &mut Option<u16>,
  ) -> Result<usize> {
    let mut remaining = length;
    while remaining > 0 {
      let location = length - remaining;
      let count = input.read_utf16(&mut buffer[offset + location..offset + length], pending_low)?;
      if count == -1 {
        break;
      }
      remaining -= count as usize;
    }
    Ok(length - remaining)
  }

  // Try successive sentences until one supplies a word or the buffer needs refilling.
  fn increment_sentence(&mut self) -> Result<bool> {
    if self.length == 0 {
      return Ok(false);
    }
    loop {
      let Some(start) = self.iterator.current() else {
        return Ok(false);
      };
      // The current boundary starts the sentence. The next boundary, if any, ends it.
      let Some(end) = self.iterator.next(&self.buffer) else {
        return Ok(false);
      };
      self.sub.set_next_sentence(&self.buffer, start, end);
      if self.increment_word()? {
        return Ok(true);
      }
    }
  }

  fn increment_word(&mut self) -> Result<bool> {
    self.sub.increment_word(
      &self.buffer,
      self.offset,
      &self.base.input,
      &mut self.base.token_stream_base.att,
    )
  }
}

impl<I: BreakIterator, S: SentenceTokenizer> Tokenizer for SegmentingTokenizerBase<I, S> {
  fn get_tokenizer_base_mut(&mut self) -> &mut TokenizerBase {
    &mut self.base
  }
  fn get_tokenizer_base(&self) -> &TokenizerBase {
    &self.base
  }
}
impl<I, S> Closeable for SegmentingTokenizerBase<I, S> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
