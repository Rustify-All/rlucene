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
use crate::core::analysis::character_utils::{CharacterBuffer, CharacterUtils};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_stream::{TokenStream, default_attribute};
use crate::core::analysis::tokenizer::{Tokenizer, TokenizerBase};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};

pub const DEFAULT_MIN_NGRAM_SIZE: i32 = 1;
pub const DEFAULT_MAX_NGRAM_SIZE: i32 = 2;

/// Tokenizes the input into n-grams of the given sizes.
///
/// Unlike Lucene's `NGramTokenFilter`, this tokenizer computes offsets
/// for each gram's own text. It counts UTF-16 code units in the input to
/// the tokenizer and applies the reader's offset correction to both ends.
///
/// For example, with `min_gram = 2` and `max_gram = 3`, the input `abcde` yields
/// the following tokens in order.
///
/// | Term | `ab` | `abc` | `bc` | `bcd` | `cd` | `cde` | `de` |
/// | --- | --- | --- | --- | --- | --- | --- | --- |
/// | Position increment | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
/// | Position length | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
/// | Offsets | `0..2` | `0..3` | `1..3` | `1..4` | `2..4` | `2..5` | `3..5` |
///
/// # Changes in Lucene 4.4
///
/// * Streaming allows inputs longer than the previous limit of 1024 characters.
/// * Gram sizes count Unicode code points, so a gram never splits a UTF-16
///   surrogate pair. Offsets still count UTF-16 code units.
/// * [`NGramTokenizerBase::is_token_char`] allows pre-tokenization before computing n-grams.
///
/// The tokenizer also preserves trailing whitespace and emits tokens in order of
/// increasing start offset. The previous ordering by increasing length prevented
/// streaming large inputs.
// Only is_token_char is customizable. The tokenizer fixes the rest of the algorithm.
pub struct NGramTokenizer<S = NGramTokenizerDefaults> {
  base: TokenizerBase,
  char_buffer: CharacterBuffer,
  buffer: Vec<char>, // Sliding window of code points from char_buffer.
  buffer_start: i32, // buffer_start..buffer_end is the remaining slice.
  buffer_end: i32,
  offset: i32,
  gram_size: i32,
  min_gram: i32,
  max_gram: i32,
  exhausted: bool,
  last_checked_char: i32,   // Rightmost checked code-point index.
  last_non_token_char: i32, // Rightmost known separator index in the code-point buffer.
  edges_only: bool,         // Leading edge n-grams only.
  sub: S,
}

impl<S: NGramTokenizerBase> NGramTokenizer<S> {
  pub(crate) fn with_edges_only(
    min_gram: i32,
    max_gram: i32,
    edges_only: bool,
    sub: S,
  ) -> Result<Self> {
    Self::init(default_attribute()?, min_gram, max_gram, edges_only, sub)
  }
}

impl NGramTokenizer {
  /// Creates a tokenizer that generates n-grams from `min_gram` (the smallest size)
  /// through `max_gram` (the largest size), inclusive.
  pub fn with_grams(min_gram: i32, max_gram: i32) -> Result<Self> {
    Self::with_edges_only(min_gram, max_gram, false, NGramTokenizerDefaults)
  }
}

impl<S: NGramTokenizerBase> NGramTokenizer<S> {
  pub(crate) fn with_att_and_edges_only(
    att: Attributes,
    min_gram: i32,
    max_gram: i32,
    edges_only: bool,
    sub: S,
  ) -> Result<Self> {
    Self::init(att, min_gram, max_gram, edges_only, sub)
  }
}

impl NGramTokenizer {
  /// Creates a tokenizer using `att` as its [`Attributes`]. It generates n-grams
  /// from `min_gram` (the smallest size) through `max_gram` (the largest size), inclusive.
  pub fn with_att(att: Attributes, min_gram: i32, max_gram: i32) -> Result<Self> {
    Self::with_att_and_edges_only(att, min_gram, max_gram, false, NGramTokenizerDefaults)
  }

  /// Creates a tokenizer with the default minimum and maximum sizes.
  pub fn new() -> Result<Self> {
    Self::with_grams(DEFAULT_MIN_NGRAM_SIZE, DEFAULT_MAX_NGRAM_SIZE)
  }
}

impl<S: NGramTokenizerBase> NGramTokenizer<S> {
  fn init(att: Attributes, min_gram: i32, max_gram: i32, edges_only: bool, sub: S) -> Result<Self> {
    let mut base = TokenizerBase::new(att);
    let att = base.get_attribute_source_mut();
    att.ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    att.ensure_packed_token_attributes(&[AttributeKey::PositionIncrement]);
    att.ensure_packed_token_attributes(&[AttributeKey::PositionLength]);
    att.ensure_packed_token_attributes(&[AttributeKey::Offset]);
    if min_gram < 1 {
      return Err(LuceneError::illegal_argument(
        "minGram must be greater than zero",
      ));
    }
    if min_gram > max_gram {
      return Err(LuceneError::illegal_argument(
        "minGram must not be greater than maxGram",
      ));
    }
    // Lucene budgets two UTF-16 units per code point. Keep that capacity
    // for the UTF-16 read limit even though each Rust char occupies one
    // buffer slot. The extra 1024 units reduce calls to the reader.
    let term_buffer_size = max_gram.wrapping_mul(2);
    let size = term_buffer_size.wrapping_add(1024);
    if size < 2 {
      return Err(LuceneError::illegal_argument("buffersize must be >= 2"));
    }
    let char_buffer = CharacterUtils::new_character_buffer(size as usize)?;
    let buffer = vec!['\0'; char_buffer.get_buffer().len()];
    // Make the term attribute large enough.
    if let Ok(term_buffer_size) = usize::try_from(term_buffer_size) {
      att.resize_buffer(term_buffer_size)?;
    }
    Ok(Self {
      base,
      char_buffer,
      buffer,
      buffer_start: 0,
      buffer_end: 0,
      offset: 0,
      gram_size: 0,
      min_gram,
      max_gram,
      exhausted: false,
      last_checked_char: 0,
      last_non_token_char: 0,
      edges_only,
      sub,
    })
  }
}

impl<S: NGramTokenizerBase> TokenStream for NGramTokenizer<S> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    self.base.get_attribute_source_mut().clear_attributes()?;

    // The loop terminates because every iteration either advances the buffer
    // with consume() or increases gram_size.
    loop {
      // Move the unconsumed suffix to the front before refilling.
      // Shift both cached indices by the same amount as the characters.
      if self.buffer_start >= self.buffer_end - self.max_gram - 1 && !self.exhausted {
        self
          .buffer
          .copy_within(self.buffer_start as usize..self.buffer_end as usize, 0);
        self.buffer_end -= self.buffer_start;
        self.last_checked_char = self.last_checked_char.wrapping_sub(self.buffer_start);
        self.last_non_token_char = self.last_non_token_char.wrapping_sub(self.buffer_start);
        self.buffer_start = 0;

        // Fill in the remaining space.
        self.exhausted = !CharacterUtils::fill_with_utf16_num(
          &mut self.char_buffer,
          &mut self.base.input,
          self.buffer.len() - self.buffer_end as usize,
        )?;
        // Copy the code points.
        let length = self.char_buffer.get_length();
        let buffer_end = self.buffer_end as usize;
        self.buffer[buffer_end..buffer_end + length]
          .copy_from_slice(&self.char_buffer.get_buffer()[..length]);
        self.buffer_end += length as i32;
      }

      // If the next size cannot fit, restart at the minimum size one
      // code point later. Stop if even that gram would extend past EOF.
      if self.gram_size > self.max_gram
        || self.buffer_start.wrapping_add(self.gram_size) > self.buffer_end
      {
        if self
          .buffer_start
          .wrapping_add(1)
          .wrapping_add(self.min_gram)
          > self.buffer_end
        {
          debug_assert!(self.exhausted);
          return Ok(false);
        }
        self.consume()?;
        self.gram_size = self.min_gram;
      }

      self.update_last_non_token_char()?;

      // Skip starts whose gram contains a separator. In edge-only mode
      // also skip starts inside a run, even if the gram itself is valid.
      let term_contains_non_token_char = self.last_non_token_char >= self.buffer_start
        && self.last_non_token_char < self.buffer_start.wrapping_add(self.gram_size);
      let is_edge_and_previous_char_is_token_char =
        self.edges_only && self.last_non_token_char != self.buffer_start - 1;
      if term_contains_non_token_char || is_edge_and_previous_char_is_token_char {
        self.consume()?;
        self.gram_size = self.min_gram;
        continue;
      }

      let end = self.buffer_start.wrapping_add(self.gram_size);
      let gram = self
        .buffer
        .get(self.buffer_start as usize..end as usize)
        .ok_or_else(|| {
          LuceneError::array_index_out_of_bounds("n-gram exceeds the character buffer size")
        })?;
      let attrs = self.base.get_attribute_source_mut();
      let term_buffer = attrs.buffer_mut()?.get_mut(..gram.len()).ok_or_else(|| {
        LuceneError::array_index_out_of_bounds("n-gram exceeds the term buffer size")
      })?;
      term_buffer.copy_from_slice(gram);
      let length: i32 = gram.iter().map(|ch| ch.len_utf16() as i32).sum();
      attrs.set_length(gram.len())?;
      attrs.set_position_increment(1)?;
      attrs.set_position_length(1)?;
      let start = self.correct_offset(self.offset);
      let end = self.correct_offset(self.offset.wrapping_add(length));
      self
        .base
        .get_attribute_source_mut()
        .set_offset(start, end)?;
      self.gram_size = self.gram_size.wrapping_add(1);
      return Ok(true);
    }
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()?;
    debug_assert!(self.buffer_start <= self.buffer_end);
    let mut end_offset = self.offset;
    for i in self.buffer_start..self.buffer_end {
      end_offset = end_offset.wrapping_add(self.buffer[i as usize].len_utf16() as i32);
    }
    end_offset = self.correct_offset(end_offset);
    // Include the unconsumed suffix even when it was too short for a gram.
    self
      .base
      .get_attribute_source_mut()
      .set_offset(end_offset, end_offset)
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.buffer_end = self.buffer.len() as i32;
    self.buffer_start = self.buffer_end;
    self.last_checked_char = self.buffer_start - 1;
    self.last_non_token_char = self.last_checked_char;
    self.offset = 0;
    self.gram_size = self.min_gram;
    self.exhausted = false;
    self.char_buffer.reset();
    Ok(())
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

impl<S: NGramTokenizerBase> NGramTokenizer<S> {
  fn update_last_non_token_char(&mut self) -> Result<()> {
    let term_end = self
      .buffer_start
      .wrapping_add(self.gram_size)
      .wrapping_sub(1);
    if term_end > self.last_checked_char {
      // Scan the newly covered range backwards. Only the rightmost
      // separator can affect the next gram or its leading edge.
      for i in (self.last_checked_char + 1..=term_end).rev() {
        let &ch = self.buffer.get(i as usize).ok_or_else(|| {
          LuceneError::array_index_out_of_bounds("n-gram exceeds the character buffer size")
        })?;
        if !self.sub.is_token_char(ch) {
          self.last_non_token_char = i;
          break;
        }
      }
      self.last_checked_char = term_end;
    }
    Ok(())
  }

  /// Advance one buffer slot and add that character's UTF-16 width
  /// to the input offset.
  fn consume(&mut self) -> Result<()> {
    let ch = self.buffer.get(self.buffer_start as usize);
    self.buffer_start = self.buffer_start.wrapping_add(1);
    let &ch = ch.ok_or_else(|| {
      LuceneError::array_index_out_of_bounds("n-gram exceeds the character buffer size")
    })?;
    self.offset = self.offset.wrapping_add(ch.len_utf16() as i32);
    Ok(())
  }
}

pub trait NGramTokenizerBase {
  /// Only collect characters that satisfy this condition.
  fn is_token_char(&self, _chr: char) -> bool {
    true
  }
}

pub struct NGramTokenizerDefaults;
impl NGramTokenizerBase for NGramTokenizerDefaults {}

impl<S: NGramTokenizerBase> Tokenizer for NGramTokenizer<S> {
  fn get_tokenizer_base_mut(&mut self) -> &mut TokenizerBase {
    &mut self.base
  }

  fn get_tokenizer_base(&self) -> &TokenizerBase {
    &self.base
  }
}

impl<S> Closeable for NGramTokenizer<S> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
