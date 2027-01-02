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
use crate::core::analysis::standard::standard_tokenizer::{self, TOKEN_TYPES};
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, State};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

pub const HAN: i32 = 1;
pub const HIRAGANA: i32 = 2;
pub const KATAKANA: i32 = 4;
pub const HANGUL: i32 = 8;
pub const DOUBLE_TYPE: &str = "<DOUBLE>";
pub const SINGLE_TYPE: &str = "<SINGLE>";
const HAN_TYPE: &str = TOKEN_TYPES[standard_tokenizer::IDEOGRAPHIC as usize];
const HIRAGANA_TYPE: &str = TOKEN_TYPES[standard_tokenizer::HIRAGANA as usize];
const KATAKANA_TYPE: &str = TOKEN_TYPES[standard_tokenizer::KATAKANA as usize];
const HANGUL_TYPE: &str = TOKEN_TYPES[standard_tokenizer::HANGUL as usize];

#[derive(Clone, Copy)]
struct BufferedChar {
  ch: char,
  start_offset: i32,
  end_offset: i32,
}

/// Forms overlapping bigrams from contiguous CJK tokens. By default, an
/// isolated character is emitted as a unigram and other token types pass through.
pub struct CJKBigramFilter<T> {
  base: TokenFilterBase<T>,
  // Disabled scripts use None in place of the NO sentinel.
  do_han: Option<&'static str>,
  do_hiragana: Option<&'static str>,
  do_katakana: Option<&'static str>,
  do_hangul: Option<&'static str>,
  output_unigrams: bool,
  ngram_state: bool, // false for a unigram, true for a bigram
  // Code points and offsets move together. The length is the valid count.
  buffer: Vec<BufferedChar>,
  index: usize,
  last_end_offset: i32,
  exhausted: bool,
  lone_state: Option<State>,
}

impl<T: TokenStream> CJKBigramFilter<T> {
  pub fn new(input: T) -> Self {
    Self::with_flags(input, HAN | HIRAGANA | KATAKANA | HANGUL)
  }

  pub fn with_flags(input: T, flags: i32) -> Self {
    Self::with_options(input, flags, false)
  }

  pub fn with_options(mut input: T, flags: i32, output_unigrams: bool) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::CharTerm,
        AttributeKey::Type,
        AttributeKey::Offset,
        AttributeKey::PositionIncrement,
        AttributeKey::PositionLength,
      ]);
    Self {
      base: TokenFilterBase::new(input),
      do_han: (flags & HAN != 0).then_some(HAN_TYPE),
      do_hiragana: (flags & HIRAGANA != 0).then_some(HIRAGANA_TYPE),
      do_katakana: (flags & KATAKANA != 0).then_some(KATAKANA_TYPE),
      do_hangul: (flags & HANGUL != 0).then_some(HANGUL_TYPE),
      output_unigrams,
      ngram_state: false,
      buffer: Vec::with_capacity(8),
      index: 0,
      last_end_offset: 0,
      exhausted: false,
      lone_state: None,
    }
  }
}

impl<T: TokenStream> TokenStream for CJKBigramFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    loop {
      if self.has_buffered_bigram() {
        // With unigrams enabled, emit A first and rewind to emit AB next.
        if self.output_unigrams {
          if self.ngram_state {
            self.flush_bigram()?;
          } else {
            self.flush_unigram()?;
            self.index -= 1;
          }
          self.ngram_state = !self.ngram_state;
        } else {
          self.flush_bigram()?;
        }
        return Ok(true);
      } else if self.do_next()? {
        let att = self.base.get_attribute_source();
        // Only bigram the enabled scripts across contiguous offsets.
        let token_type = Some(att.type_()?);
        if token_type == self.do_han
          || token_type == self.do_hiragana
          || token_type == self.do_katakana
          || token_type == self.do_hangul
        {
          if att.start_offset()? != self.last_end_offset {
            // A gap breaks the current run. Save the new token while emitting a lone character.
            if self.has_buffered_unigram() {
              self.lone_state = att.capture_state()?;
              self.flush_unigram()?;
              return Ok(true);
            }
            self.index = 0;
            self.buffer.clear();
          }
          self.refill()?;
        } else {
          // Pass other tokens through after emitting any pending lone character.
          if self.has_buffered_unigram() {
            self.lone_state = att.capture_state()?;
            self.flush_unigram()?;
            return Ok(true);
          }
          return Ok(true);
        }
      } else {
        // At EOF only a final unigram may remain.
        if self.has_buffered_unigram() {
          self.flush_unigram()?;
          return Ok(true);
        }
        return Ok(false);
      }
    }
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.buffer.clear();
    self.index = 0;
    self.last_end_offset = 0;
    self.lone_state = None;
    self.exhausted = false;
    self.ngram_state = false;
    Ok(())
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
}

impl<T: TokenStream> TokenFilter for CJKBigramFilter<T> {}

impl<T: TokenStream> Closeable for CJKBigramFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream> CJKBigramFilter<T> {
  fn do_next(&mut self) -> Result<bool> {
    if let Some(state) = &self.lone_state {
      self
        .base
        .get_attribute_source_mut()
        .restore_state(Some(state))?;
      self.lone_state = None;
      return Ok(true);
    }
    if self.exhausted {
      return Ok(false);
    }
    if self.base.input.increment_token()? {
      return Ok(true);
    }
    self.exhausted = true;
    Ok(false)
  }

  fn refill(&mut self) -> Result<()> {
    // Only the last character can participate in the next bigram.
    if self.buffer.len() > 64 {
      let last = self.buffer.len() - 1;
      self.buffer[0] = self.buffer[last];
      self.buffer.truncate(1);
      self.index -= last;
    }
    let att = self.base.get_attribute_source();
    let term_buffer = att.buffer()?;
    let len = att.length()?;
    let mut start = att.start_offset()?;
    let end = att.end_offset()?;
    self.buffer.reserve(len);
    self.last_end_offset = end;
    // A changed term length (for example, after width folding) means the
    // original offsets cannot be split. Preserve the full token span.
    let term = &term_buffer[..len];
    let utf16_len = term.iter().map(|ch| ch.len_utf16() as i32).sum::<i32>();
    if end - start != utf16_len {
      for &ch in term {
        self.buffer.push(BufferedChar {
          ch,
          start_offset: start,
          end_offset: end,
        });
      }
    } else {
      for &ch in term {
        let next = start + ch.len_utf16() as i32;
        self.buffer.push(BufferedChar {
          ch,
          start_offset: start,
          end_offset: next,
        });
        start = next;
      }
    }
    Ok(())
  }

  fn flush_bigram(&mut self) -> Result<()> {
    let att = self.base.get_attribute_source_mut();
    att.clear_attributes()?;
    // Two Rust chars hold the whole bigram, including supplementary characters.
    let term_buffer = att.resize_buffer(2)?;
    let first = self.buffer[self.index];
    let second = self.buffer[self.index + 1];
    term_buffer[0] = first.ch;
    term_buffer[1] = second.ch;
    att.set_length(2)?;
    att.set_offset(first.start_offset, second.end_offset)?;
    att.set_type(DOUBLE_TYPE)?;
    // Each bigram spans two unigrams at the same starting position.
    if self.output_unigrams {
      att.set_position_increment(0)?;
      att.set_position_length(2)?;
    }
    self.index += 1;
    Ok(())
  }

  fn flush_unigram(&mut self) -> Result<()> {
    let att = self.base.get_attribute_source_mut();
    att.clear_attributes()?;
    let term_buffer = att.resize_buffer(1)?;
    let single = self.buffer[self.index];
    term_buffer[0] = single.ch;
    att.set_length(1)?;
    att.set_offset(single.start_offset, single.end_offset)?;
    att.set_type(SINGLE_TYPE)?;
    self.index += 1;
    Ok(())
  }

  fn has_buffered_bigram(&self) -> bool {
    self.buffer.len() > self.index + 1
  }

  fn has_buffered_unigram(&self) -> bool {
    if self.output_unigrams {
      self.buffer.len() == self.index + 1
    } else {
      self.buffer.len() == 1 && self.index == 0
    }
  }
}
