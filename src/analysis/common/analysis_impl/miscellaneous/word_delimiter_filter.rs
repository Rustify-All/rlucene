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
pub use super::word_delimiter_iterator::{ALPHA, ALPHANUM, DIGIT, LOWER, SUBWORD_DELIM, UPPER};
use super::word_delimiter_iterator::{DEFAULT_WORD_DELIM_TABLE, DONE, WordDelimiterIterator};
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::State;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::cmp::Reverse;
use std::sync::Arc;
/// Emit individual word parts, such as `Power` and `Shot` from `PowerShot` when case splitting is
/// enabled.
pub const GENERATE_WORD_PARTS: i32 = 1;
/// Emit number parts, such as `500` and `42` from `500-42`.
pub const GENERATE_NUMBER_PARTS: i32 = 2;
/// Join each uninterrupted run of word parts, as in `wi-fi` to `wifi`.
pub const CATENATE_WORDS: i32 = 4;
/// Join each uninterrupted run of numeric parts, as in `500-42` to `50042`.
pub const CATENATE_NUMBERS: i32 = 8;
/// Join all parts regardless of type, as in `wi-fi-4000` to `wifi4000`.
pub const CATENATE_ALL: i32 = 16;
/// Emit the original token before the generated forms.
pub const PRESERVE_ORIGINAL: i32 = 32;
/// Start a part at a lowercase-to-uppercase transition. An uppercase letter followed by a
/// lowercase letter stays in the same part.
pub const SPLIT_ON_CASE_CHANGE: i32 = 64;
/// Split at transitions between letters and numbers, as in `SD500`.
pub const SPLIT_ON_NUMERICS: i32 = 128;
/// Remove a trailing English `'s` or `'S` from each eligible part before joining parts. For
/// example, `O'Neil's` yields `O` and `Neil` with the default character types.
pub const STEM_ENGLISH_POSSESSIVE: i32 = 256;
/// Pass tokens marked as keywords through unchanged.
pub const IGNORE_KEYWORDS: i32 = 512;

/// Splits a token into words and numbers using the legacy flat position rules. For example,
/// `Wi-Fi` can yield `Wi` and `Fi` plus the joined spelling `WiFi`. Leading and trailing
/// delimiters are discarded from generated parts.
///
/// Use a tokenizer that preserves punctuation within tokens, such as a whitespace tokenizer. The
/// generation flags select individual parts, and the concatenation flags independently select
/// joined forms.
///
/// This filter preserves historical offset and position behavior for existing indexes. For phrase
/// queries over alternative paths, use
/// [`WordDelimiterGraphFilter`](super::word_delimiter_graph_filter::WordDelimiterGraphFilter).
pub struct WordDelimiterFilter<T> {
  base: TokenFilterBase<T>,
  prot_words: Option<Arc<CharArraySet>>,
  flags: i32,
  iterator: WordDelimiterIterator,
  // Build the current run of compatible parts separately from the whole token.
  concat: WordDelimiterConcatenation,
  // Number of parts in the most recently flushed run, used to suppress a duplicate whole-token
  // form.
  last_concat_count: usize,
  concat_all: WordDelimiterConcatenation,
  // Position increments accumulated since the last output.
  accum_pos_inc: i32,
  saved_buffer: Vec<char>,
  saved_start_offset: i32,
  saved_end_offset: i32,
  saved_type: String,
  has_saved_state: bool,
  // A synonym or stem can have a source span that differs from its text length.
  has_illegal_offsets: bool,
  // Whether the current run has already emitted a part or concatenation.
  has_output_token: bool,
  // The first part following a preserved original must share its position.
  has_output_following_original: bool,
  buffered: Vec<BufferedToken>,
  buffered_pos: usize,
  first: bool,
}
/// Snapshot and sort keys for one pending output. Reordering uses offsets from the original
/// token.
struct BufferedToken {
  state: Option<State>,
  start_off: i32,
  pos_inc: i32,
}

impl<T: TokenStream> WordDelimiterFilter<T> {
  /// Uses a custom table of character type masks. Combine the flags with bitwise OR and supply a
  /// set of whole tokens to protect from splitting, if needed.
  pub fn with_table(
    mut input: T,
    char_type_table: Arc<[u8]>,
    flags: i32,
    prot_words: Option<Arc<CharArraySet>>,
  ) -> Self {
    let att = input.get_attribute_source_mut();
    att.ensure_packed_token_attributes(&[
      AttributeKey::CharTerm,
      AttributeKey::Offset,
      AttributeKey::PositionIncrement,
      AttributeKey::Type,
    ]);
    att.ensure_keyword_attribute();
    let iterator = WordDelimiterIterator::new(
      char_type_table,
      flags & SPLIT_ON_CASE_CHANGE != 0,
      flags & SPLIT_ON_NUMERICS != 0,
      flags & STEM_ENGLISH_POSSESSIVE != 0,
    );
    Self {
      base: TokenFilterBase::new(input),
      prot_words,
      flags,
      iterator,
      concat: WordDelimiterConcatenation::default(),
      last_concat_count: 0,
      concat_all: WordDelimiterConcatenation::default(),
      accum_pos_inc: 0,
      saved_buffer: Vec::new(),
      saved_start_offset: 0,
      saved_end_offset: 0,
      saved_type: String::new(),
      has_saved_state: false,
      has_illegal_offsets: false,
      has_output_token: false,
      has_output_following_original: false,
      buffered: Vec::with_capacity(8),
      buffered_pos: 0,
      first: false,
    }
  }
  /// Uses the default character type table. Protected terms pass through regardless of the
  /// splitting and concatenation flags.
  pub fn new(input: T, flags: i32, prot_words: Option<Arc<CharArraySet>>) -> Self {
    Self::with_table(input, DEFAULT_WORD_DELIM_TABLE.clone(), flags, prot_words)
  }
}
impl<T: TokenStream> TokenStream for WordDelimiterFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    loop {
      if !self.has_saved_state {
        if !self.base.input.increment_token()? {
          return Ok(false);
        }
        let att = self.base.get_attribute_source_mut();
        if self.flags & IGNORE_KEYWORDS != 0 && att.is_keyword()? {
          return Ok(true);
        }
        let (length, buffer) = att.char_term_buffer()?;
        let term = &buffer[..length];
        self.accum_pos_inc = self
          .accum_pos_inc
          .wrapping_add(att.get_position_increment()?);
        self.iterator.set_text(term);
        self.iterator.next(term);
        // A single unbroken word or a protected token passes through unchanged.
        if (self.iterator.current == 0 && self.iterator.end == length)
          || self
            .prot_words
            .as_ref()
            .is_some_and(|words| words.contains_key(term, 0, length))
        {
          att.set_position_increment(self.accum_pos_inc)?;
          self.accum_pos_inc = 0;
          self.first = false;
          return Ok(true);
        }
        if self.iterator.end == DONE && self.flags & PRESERVE_ORIGINAL == 0 {
          // Ignore a delimiter-only token with increment one after the first word.
          if att.get_position_increment()? == 1 && !self.first {
            self.accum_pos_inc = self.accum_pos_inc.wrapping_sub(1);
          }
          continue;
        }
        // The shared attributes will be overwritten by generated terms. Save the text, offsets
        // and type before returning any preserved original.
        self.save_state()?;
        self.has_output_token = false;
        self.has_output_following_original = !self.has(PRESERVE_ORIGINAL);
        self.last_concat_count = 0;
        if self.has(PRESERVE_ORIGINAL) {
          self
            .base
            .get_attribute_source_mut()
            .set_position_increment(self.accum_pos_inc)?;
          self.accum_pos_inc = 0;
          self.first = false;
          return Ok(true);
        }
      }
      if self.iterator.end == DONE {
        // At the end of the word, output any pending concatenations.
        if !self.concat.is_empty() && self.flush_concatenation()? {
          self.buffer()?;
          continue;
        }
        if !self.concat_all.is_empty() {
          // The whole-token concatenation adds a spelling only if it covers more parts than the
          // last run.
          if self.concat_all.subword_count > self.last_concat_count {
            self.write_and_clear::<true>()?;
            self.buffer()?;
            continue;
          }
          self.concat_all.clear();
        }
        if self.buffered_pos < self.buffered.len() {
          if self.buffered_pos == 0 {
            // Emit earlier starts first. For equal starts, the largest increment must precede
            // stacked alternatives.
            self
              .buffered
              .sort_by_key(|token| (token.start_off, Reverse(token.pos_inc)));
          }
          let att = self.base.get_attribute_source_mut();
          att.clear_attributes()?;
          let token = &self.buffered[self.buffered_pos];
          self.buffered_pos += 1;
          att.restore_state(token.state.as_ref())?;
          // With some combinations of generation and concatenation flags, the first buffered item
          // can be an injected token. A stream must start with a positive increment.
          if self.first && att.get_position_increment()? == 0 {
            att.set_position_increment(1)?;
          }
          self.first = false;
          return Ok(true);
        }
        self.buffered_pos = 0;
        self.buffered.clear();
        self.has_saved_state = false;
        continue;
      }
      // A single word surrounded by delimiters is always output.
      if self.iterator.is_single_word() {
        self.generate_part(true)?;
        self.iterator.next(&self.saved_buffer);
        self.first = false;
        return Ok(true);
      }
      let word_type = self.iterator.type_();
      // Flush the previous run before consuming a part of a different type. If a token was
      // buffered, revisit this same part on the next iteration.
      if !self.concat.is_empty() && self.concat.ty & word_type == 0 {
        let flushed = self.flush_concatenation()?;
        self.has_output_token = false;
        if flushed {
          self.buffer()?;
          continue;
        }
      }
      if self.should_concatenate(word_type) {
        if self.concat.is_empty() {
          self.concat.ty = word_type;
        }
        Self::concatenate(
          &mut self.concat,
          &self.iterator,
          &self.saved_buffer,
          self.saved_start_offset,
        );
      }
      // The whole-token form crosses type boundaries, even for parts omitted as individual
      // tokens.
      if self.has(CATENATE_ALL) {
        Self::concatenate(
          &mut self.concat_all,
          &self.iterator,
          &self.saved_buffer,
          self.saved_start_offset,
        );
      }
      if self.should_generate_parts(word_type) {
        self.generate_part(false)?;
        self.buffer()?;
      }
      self.iterator.next(&self.saved_buffer);
    }
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.has_saved_state = false;
    self.concat.clear();
    self.concat_all.clear();
    self.accum_pos_inc = 0;
    self.buffered_pos = 0;
    self.buffered.clear();
    self.first = true;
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
impl<T: TokenStream> TokenFilter for WordDelimiterFilter<T> {}
impl<T: TokenStream> Closeable for WordDelimiterFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
impl<T: TokenStream> WordDelimiterFilter<T> {
  // Capture the current attributes before another generated token reuses them.
  fn buffer(&mut self) -> Result<()> {
    let att = self.base.get_attribute_source();
    self.buffered.push(BufferedToken {
      start_off: att.start_offset()?,
      pos_inc: att.get_position_increment()?,
      state: att.capture_state()?,
    });
    Ok(())
  }
  fn save_state(&mut self) -> Result<()> {
    let att = self.base.get_attribute_source();
    self.saved_start_offset = att.start_offset()?;
    self.saved_end_offset = att.end_offset()?;
    let (length, buffer) = att.char_term_buffer()?;
    // Offsets are measured in UTF-16 units. When the source span differs from that width, slicing
    // it by the new term text could produce invalid offsets.
    self.has_illegal_offsets = self.saved_end_offset - self.saved_start_offset
      != buffer[..length]
        .iter()
        .map(|c| c.len_utf16() as i32)
        .sum::<i32>();
    self.saved_type.clear();
    self.saved_type.push_str(att.type_()?);
    self.saved_buffer.clear();
    self.saved_buffer.extend_from_slice(&buffer[..length]);
    self.has_saved_state = true;
    Ok(())
  }
  // Suppress a one-part concatenation only if the same part was already generated individually.
  fn flush_concatenation(&mut self) -> Result<bool> {
    self.last_concat_count = self.concat.subword_count;
    if self.concat.subword_count != 1 || !self.should_generate_parts(self.concat.ty) {
      self.write_and_clear::<false>()?;
      return Ok(true);
    }
    self.concat.clear();
    Ok(false)
  }
  fn should_concatenate(&self, word_type: u8) -> bool {
    (self.has(CATENATE_WORDS) && WordDelimiterIterator::is_alpha(word_type))
      || (self.has(CATENATE_NUMBERS) && WordDelimiterIterator::is_digit(word_type))
  }
  fn should_generate_parts(&self, word_type: u8) -> bool {
    (self.has(GENERATE_WORD_PARTS) && WordDelimiterIterator::is_alpha(word_type))
      || (self.has(GENERATE_NUMBER_PARTS) && WordDelimiterIterator::is_digit(word_type))
  }
  // Take the start offset from the first part and extend the end through each appended part.
  fn concatenate(
    concat: &mut WordDelimiterConcatenation,
    it: &WordDelimiterIterator,
    text: &[char],
    saved_start_offset: i32,
  ) {
    if concat.is_empty() {
      concat.start_offset = saved_start_offset.wrapping_add(it.start_offset);
    }
    concat.append(&text[it.current..it.end]);
    concat.end_offset = saved_start_offset.wrapping_add(it.end_offset);
  }
  // Copy the part from the saved text and restore the input type. For incompatible offsets, keep
  // the original span except for the legacy single-word adjustment.
  fn generate_part(&mut self, is_single_word: bool) -> Result<()> {
    let att = self.base.get_attribute_source_mut();
    att.clear_attributes()?;
    att.copy_buffer(
      &self.saved_buffer,
      self.iterator.current,
      self.iterator.end - self.iterator.current,
    )?;
    let start_offset = self
      .saved_start_offset
      .wrapping_add(self.iterator.start_offset);
    let end_offset = self
      .saved_start_offset
      .wrapping_add(self.iterator.end_offset);
    if self.has_illegal_offsets {
      // Historically a single word kept the adjusted start. Check that the span is still legal.
      if is_single_word && start_offset <= self.saved_end_offset {
        att.set_offset(start_offset, self.saved_end_offset)?;
      } else {
        att.set_offset(self.saved_start_offset, self.saved_end_offset)?;
      }
    } else {
      att.set_offset(start_offset, end_offset)?;
    }
    let increment = self.position(false);
    let att = self.base.get_attribute_source_mut();
    att.set_position_increment(increment)?;
    att.set_type(&self.saved_type)
  }
  // Consume the pending position gap once. Additional parts advance, while an injected
  // concatenation can share a position.
  fn position(&mut self, inject: bool) -> i32 {
    let pos_inc = self.accum_pos_inc;
    if self.has_output_token {
      self.accum_pos_inc = 0;
      return if inject { 0 } else { 1.max(pos_inc) };
    }
    self.has_output_token = true;
    // The first token following the original is always at the same position.
    if !self.has_output_following_original {
      self.has_output_following_original = true;
      return 0;
    }
    self.accum_pos_inc = 0;
    1.max(pos_inc)
  }
  #[inline]
  fn has(&self, flag: i32) -> bool {
    self.flags & flag != 0
  }
  // Write the selected concatenation into the attributes and clear just that accumulator for
  // reuse.
  fn write_and_clear<const ALL: bool>(&mut self) -> Result<()> {
    let concat = if ALL { &self.concat_all } else { &self.concat };
    let att = self.base.get_attribute_source_mut();
    att.clear_attributes()?;
    att.copy_buffer(&concat.buffer, 0, concat.buffer.len())?;
    if self.has_illegal_offsets {
      att.set_offset(self.saved_start_offset, self.saved_end_offset)?;
    } else {
      att.set_offset(concat.start_offset, concat.end_offset)?;
    }
    let increment = self.position(true);
    let att = self.base.get_attribute_source_mut();
    att.set_position_increment(increment)?;
    att.set_type(&self.saved_type)?;
    self.accum_pos_inc = 0;
    if ALL {
      self.concat_all.clear()
    } else {
      self.concat.clear()
    }
    Ok(())
  }
}
/// Text and original offsets for a run of compatible parts or for all parts of the token.
#[derive(Default)]
struct WordDelimiterConcatenation {
  buffer: Vec<char>,
  start_offset: i32,
  end_offset: i32,
  ty: u8,
  subword_count: usize,
}
impl WordDelimiterConcatenation {
  fn append(&mut self, text: &[char]) {
    self.buffer.extend_from_slice(text);
    self.subword_count += 1;
  }
  fn is_empty(&self) -> bool {
    self.buffer.is_empty()
  }
  fn clear(&mut self) {
    self.buffer.clear();
    self.start_offset = 0;
    self.end_offset = 0;
    self.ty = 0;
    self.subword_count = 0;
  }
}
