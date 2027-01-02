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
use super::word_delimiter_iterator::{DEFAULT_WORD_DELIM_TABLE, DONE, WordDelimiterIterator};
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::State;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use std::cmp::Reverse;
use std::fmt::{self, Display, Formatter};
use std::ops::Range;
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

/// Splits each input token into a graph of word and number parts. Use a linear input stream, such
/// as a whitespace tokenizer that retains punctuation. This filter cannot reliably split an
/// incoming graph.
///
/// With [`GENERATE_WORD_PARTS`] and [`CATENATE_WORDS`], `wi-fi` yields a two-position path
/// through `wi` and `fi`. The alternative `wifi` starts at the first position and spans both. A
/// phrase query can therefore follow either path to the next word. Use [`PRESERVE_ORIGINAL`] to
/// keep `wi-fi` on another path spanning the same positions.
///
/// Protected terms pass through unchanged. Marked keywords bypass processing when
/// [`IGNORE_KEYWORDS`] is enabled.
pub struct WordDelimiterGraphFilter<T> {
  base: TokenFilterBase<T>,
  prot_words: Option<Arc<CharArraySet>>,
  flags: i32,
  // Collect all parts of one input token before emitting any of them. The last part determines
  // the final span of the original.
  buffered_parts: Vec<BufferedPart>,
  buffered_pos: usize,
  iterator: WordDelimiterIterator,
  // Accumulate a run of compatible types, independently of the all-parts concatenation.
  concat: WordDelimiterConcatenation,
  adjust_internal_offsets: bool,
  // How many parts the last run covered. Avoid emitting the same joined form twice.
  last_concat_count: usize,
  concat_all: WordDelimiterConcatenation,
  // Carry forward input gaps until a generated part consumes them.
  accum_pos_inc: i32,
  saved_term_buffer: Vec<char>,
  saved_start_offset: i32,
  saved_end_offset: i32,
  saved_state: Option<State>,
  last_start_offset: i32,
  // Offset adjustment can be disabled for just this token when its spelling has changed.
  adjusting_offsets: bool,
  // Next position while buffering, then the previous start position while emitting.
  word_pos: i32,
}

// Keep each slice and its positions together while sorting. Only a concatenation owns text.
struct BufferedPart {
  start_pos: i32,
  end_pos: i32,
  start_part: usize,
  end_part: usize,
  start_offset: i32,
  end_offset: i32,
  term_part: Option<Box<[char]>>,
}
impl<T: TokenStream> WordDelimiterGraphFilter<T> {
  /// Combines the supplied character type table, splitting flags and optional protected terms.
  /// Unknown flag bits return an error. With `adjust_internal_offsets` enabled, offsets follow
  /// the subword boundaries only when the term's UTF-16 length agrees with its input span.
  pub fn with_options(
    input: T,
    adjust_internal_offsets: bool,
    char_type_table: Arc<[u8]>,
    configuration_flags: i32,
    prot_words: Option<Arc<CharArraySet>>,
  ) -> Result<Self> {
    const ALL_FLAGS: i32 = GENERATE_WORD_PARTS
      | GENERATE_NUMBER_PARTS
      | CATENATE_WORDS
      | CATENATE_NUMBERS
      | CATENATE_ALL
      | PRESERVE_ORIGINAL
      | SPLIT_ON_CASE_CHANGE
      | SPLIT_ON_NUMERICS
      | STEM_ENGLISH_POSSESSIVE
      | IGNORE_KEYWORDS;
    if configuration_flags & !ALL_FLAGS != 0 {
      return Err(LuceneError::illegal_argument(format!(
        "flags contains unrecognized flag: {configuration_flags}"
      )));
    }
    Ok(Self::with_validated_options(
      input,
      adjust_internal_offsets,
      char_type_table,
      configuration_flags,
      prot_words,
    ))
  }
  pub(super) fn with_validated_options(
    mut input: T,
    adjust_internal_offsets: bool,
    char_type_table: Arc<[u8]>,
    flags: i32,
    prot_words: Option<Arc<CharArraySet>>,
  ) -> Self {
    let att = input.get_attribute_source_mut();
    att.ensure_packed_token_attributes(&[
      AttributeKey::CharTerm,
      AttributeKey::Offset,
      AttributeKey::PositionIncrement,
      AttributeKey::PositionLength,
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
      buffered_parts: Vec::with_capacity(4),
      buffered_pos: 0,
      iterator,
      concat: WordDelimiterConcatenation::default(),
      adjust_internal_offsets,
      last_concat_count: 0,
      concat_all: WordDelimiterConcatenation::default(),
      accum_pos_inc: 0,
      saved_term_buffer: Vec::new(),
      saved_start_offset: 0,
      saved_end_offset: 0,
      saved_state: None,
      last_start_offset: 0,
      adjusting_offsets: false,
      word_pos: 0,
    }
  }
  /// Uses the default character type table and retains the input offsets for each part. Use
  /// [`Self::with_options`] to enable internal offset adjustment.
  pub fn new(
    input: T,
    configuration_flags: i32,
    prot_words: Option<Arc<CharArraySet>>,
  ) -> Result<Self> {
    Self::with_options(
      input,
      false,
      DEFAULT_WORD_DELIM_TABLE.clone(),
      configuration_flags,
      prot_words,
    )
  }
  // Scan the entire token, recording text slices and graph spans before replaying them in
  // position order.
  fn buffer_word_parts(&mut self) -> Result<()> {
    self.save_state()?;
    // A synonym or stem can cover more or less input than its spelling suggests. Retain the full
    // span in that case, even if offset adjustment was requested.
    self.adjusting_offsets = self.adjust_internal_offsets
      && self.saved_end_offset - self.saved_start_offset
        == self
          .saved_term_buffer
          .iter()
          .map(|c| c.len_utf16() as i32)
          .sum::<i32>();
    self.buffered_parts.clear();
    self.last_concat_count = 0;
    self.word_pos = 0;
    let preserve = self.has(PRESERVE_ORIGINAL);
    if preserve {
      // Emit the original first. Its position length is filled in after buffering all parts.
      self.buffer_slice(
        0,
        1,
        0..self.saved_term_buffer.len(),
        0..self.saved_end_offset - self.saved_start_offset,
      );
    }
    // A single word surrounded by delimiters still produces one part after trimming.
    if self.iterator.is_single_word() {
      self.buffer_slice(
        self.word_pos,
        self.word_pos + 1,
        self.iterator.current..self.iterator.end,
        self.iterator.start_offset..self.iterator.end_offset,
      );
      self.word_pos += 1;
      self.iterator.next(&self.saved_term_buffer);
    } else {
      while self.iterator.end != DONE {
        let word_type = self.iterator.type_();
        // Finish the run when its type mask no longer overlaps the current part.
        if !self.concat.is_empty() && self.concat.ty & word_type == 0 {
          self.flush_concatenation();
        }
        if self.should_concatenate(word_type) {
          Self::concatenate(
            &mut self.concat,
            &self.iterator,
            &self.saved_term_buffer,
            self.word_pos,
          );
        }
        // This accumulator includes both letter and number runs, regardless of the individual
        // generation flags.
        if self.has(CATENATE_ALL) {
          Self::concatenate(
            &mut self.concat_all,
            &self.iterator,
            &self.saved_term_buffer,
            self.word_pos,
          );
        }
        if self.should_generate_parts(word_type) {
          self.buffer_slice(
            self.word_pos,
            self.word_pos + 1,
            self.iterator.current..self.iterator.end,
            self.iterator.start_offset..self.iterator.end_offset,
          );
          self.word_pos += 1;
        }
        self.iterator.next(&self.saved_term_buffer);
      }
      if !self.concat.is_empty() {
        self.flush_concatenation();
      }
      if !self.concat_all.is_empty() {
        // Avoid duplicating a concatenation already emitted, e.g. PowerShot with CATENATE_WORDS.
        if self.concat_all.subword_count > self.last_concat_count {
          // A concatenation needs a positive span even when no individual part advanced the
          // position.
          if self.word_pos == self.concat_all.start_pos {
            self.word_pos += 1;
          }
          self.buffer(self.concat_all.write(self.word_pos));
        }
        self.concat_all.clear();
      }
    }
    if preserve {
      // The original can be the only output when no generation flag applies. It must still span
      // at least one position.
      if self.word_pos == 0 {
        self.word_pos += 1;
      }
      self.buffered_parts[0].end_pos = self.word_pos;
    }
    // Keep a preserved original first. Order the remainder by source start, with the longest span
    // first for tied starts.
    self.buffered_parts[usize::from(preserve)..]
      .sort_by_key(|p| (p.start_part, Reverse(p.end_part)));
    // Switch from assigning positions to measuring increments between successive starts.
    self.word_pos = 0;
    self.buffered_pos = 0;
    Ok(())
  }
}
impl<T: TokenStream> TokenStream for WordDelimiterGraphFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    loop {
      if self.saved_state.is_none() {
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

          return Ok(true);
        }
        // A token containing only delimiters leaves a hole unless preserved.
        if self.iterator.end == DONE {
          if !self.has(PRESERVE_ORIGINAL) {
            continue;
          }
          self.accum_pos_inc = 0;
          return Ok(true);
        }
        self.buffer_word_parts()?;
      }
      if self.buffered_pos < self.buffered_parts.len() {
        let att = self.base.get_attribute_source_mut();
        // Restore the input attributes for each alternative, then replace the text, offsets and
        // graph coordinates of this part.
        att.clear_attributes()?;
        att.restore_state(self.saved_state.as_ref())?;
        let part = &self.buffered_parts[self.buffered_pos];
        self.buffered_pos += 1;
        let (start, end) = if !self.adjusting_offsets {
          (self.saved_start_offset, self.saved_end_offset)
        } else {
          (
            self.saved_start_offset + part.start_offset,
            self.saved_start_offset + part.end_offset,
          )
        };
        // Never let offsets go backwards.
        let start = start.max(self.last_start_offset);
        att.set_offset(start, end.max(self.last_start_offset))?;
        self.last_start_offset = start;
        if let Some(term) = &part.term_part {
          att.copy_buffer(term, 0, term.len())?;
        } else {
          att.copy_buffer(
            &self.saved_term_buffer,
            part.start_part,
            part.end_part - part.start_part,
          )?;
        }
        // Only the first part receives the accumulated input gap. Identical starts give an
        // increment of zero and each end determines its own position length.
        att.set_position_increment(
          self
            .accum_pos_inc
            .wrapping_add(part.start_pos)
            .wrapping_sub(self.word_pos),
        )?;
        self.accum_pos_inc = 0;
        att.set_position_length(part.end_pos - part.start_pos)?;
        self.word_pos = part.start_pos;
        return Ok(true);
      }
      self.saved_state = None;
    }
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.accum_pos_inc = 0;
    self.saved_state = None;
    self.last_start_offset = 0;
    self.concat.clear();
    self.concat_all.clear();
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
impl<T: TokenStream> TokenFilter for WordDelimiterGraphFilter<T> {}
impl<T: TokenStream> Closeable for WordDelimiterGraphFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream> WordDelimiterGraphFilter<T> {
  // A slice uses char indices for the saved text and UTF-16 offsets for the output.
  fn buffer_slice(
    &mut self,
    start_pos: i32,
    end_pos: i32,
    part: Range<usize>,
    offsets: Range<i32>,
  ) {
    self.buffer(BufferedPart {
      start_pos,
      end_pos,
      start_part: part.start,
      end_part: part.end,
      start_offset: offsets.start,
      end_offset: offsets.end,
      term_part: None,
    });
  }

  // A missing term_part denotes a slice of the original term.
  fn buffer(&mut self, part: BufferedPart) {
    debug_assert!(
      part.end_pos > part.start_pos,
      "startPos={} endPos={}",
      part.start_pos,
      part.end_pos
    );
    debug_assert!(
      part.end_part > part.start_part
        || (part.end_part == 0 && part.start_part == 0 && self.saved_term_buffer.is_empty()),
      "startPart={} endPart={}",
      part.start_part,
      part.end_part
    );
    self.buffered_parts.push(part);
  }

  // Take one attribute snapshot for the whole group and keep the text available while the output
  // attributes are rewritten.
  fn save_state(&mut self) -> Result<()> {
    let att = self.base.get_attribute_source();
    let length = att.length()?;
    self.saved_start_offset = att.start_offset()?;
    self.saved_end_offset = att.end_offset()?;
    self.saved_state = att.capture_state()?;
    self.saved_term_buffer.clear();
    self
      .saved_term_buffer
      .extend_from_slice(&att.buffer()?[..length]);
    Ok(())
  }
  fn flush_concatenation(&mut self) {
    // Move to the next position if individual parts were not generated.
    if self.word_pos == self.concat.start_pos {
      self.word_pos += 1;
    }
    self.last_concat_count = self.concat.subword_count;
    // A single part already emitted on its own needs no second path with the same spelling.
    if self.concat.subword_count != 1 || !self.should_generate_parts(self.concat.ty) {
      self.buffer(self.concat.write(self.word_pos));
    }
    self.concat.clear();
  }
  fn should_concatenate(&self, word_type: u8) -> bool {
    (self.has(CATENATE_WORDS) && WordDelimiterIterator::is_alpha(word_type))
      || (self.has(CATENATE_NUMBERS) && WordDelimiterIterator::is_digit(word_type))
  }
  fn should_generate_parts(&self, word_type: u8) -> bool {
    (self.has(GENERATE_WORD_PARTS) && WordDelimiterIterator::is_alpha(word_type))
      || (self.has(GENERATE_NUMBER_PARTS) && WordDelimiterIterator::is_digit(word_type))
  }
  // The first part fixes the start position, type and source coordinates. Later parts extend the
  // spelling and the end of its source span.
  fn concatenate(
    concat: &mut WordDelimiterConcatenation,
    it: &WordDelimiterIterator,
    text: &[char],
    word_pos: i32,
  ) {
    if concat.is_empty() {
      concat.ty = it.type_();
      concat.start_part = it.current;
      concat.start_offset = it.start_offset;
      concat.start_pos = word_pos;
    }
    concat.append(&text[it.current..it.end]);
    concat.end_part = it.end;
    concat.end_offset = it.end_offset;
  }
  #[inline]
  fn has(&self, flag: i32) -> bool {
    self.flags & flag != 0
  }
}

/// Accumulates the text of a joined path together with its start position and source boundaries.
#[derive(Default)]
struct WordDelimiterConcatenation {
  buffer: Vec<char>,
  start_part: usize,
  end_part: usize,
  start_offset: i32,
  end_offset: i32,
  start_pos: i32,
  ty: u8,
  subword_count: usize,
}
impl WordDelimiterConcatenation {
  fn append(&mut self, text: &[char]) {
    self.buffer.extend_from_slice(text);
    self.subword_count += 1;
  }
  // Freeze the joined text for the output queue before clearing the reusable accumulator.
  fn write(&self, word_pos: i32) -> BufferedPart {
    BufferedPart {
      start_pos: self.start_pos,
      end_pos: word_pos,
      start_part: self.start_part,
      end_part: self.end_part,
      start_offset: self.start_offset,
      end_offset: self.end_offset,
      term_part: Some(self.buffer.as_slice().into()),
    }
  }
  fn is_empty(&self) -> bool {
    self.buffer.is_empty()
  }
  fn clear(&mut self) {
    self.buffer.clear();
    self.start_part = 0;
    self.end_part = 0;
    self.ty = 0;
    self.subword_count = 0;
  }
}

/// Formats the part, concatenation, splitting and possessive flags for diagnostics. The keyword
/// bypass flag is omitted.
pub fn flags_to_string(flags: i32) -> String {
  let mut names = String::new();
  for (flag, name) in [
    (GENERATE_WORD_PARTS, "GENERATE_WORD_PARTS"),
    (GENERATE_NUMBER_PARTS, "GENERATE_NUMBER_PARTS"),
    (CATENATE_WORDS, "CATENATE_WORDS"),
    (CATENATE_NUMBERS, "CATENATE_NUMBERS"),
    (CATENATE_ALL, "CATENATE_ALL"),
    (PRESERVE_ORIGINAL, "PRESERVE_ORIGINAL"),
    (SPLIT_ON_CASE_CHANGE, "SPLIT_ON_CASE_CHANGE"),
    (SPLIT_ON_NUMERICS, "SPLIT_ON_NUMERICS"),
    (STEM_ENGLISH_POSSESSIVE, "STEM_ENGLISH_POSSESSIVE"),
  ] {
    if flags & flag != 0 {
      if !names.is_empty() {
        names.push_str(" | ")
      }
      names.push_str(name);
    }
  }
  names
}
impl<T> Display for WordDelimiterGraphFilter<T> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "WordDelimiterGraphFilter(flags={})",
      flags_to_string(self.flags)
    )
  }
}
