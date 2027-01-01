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
use super::uax29_url_email_tokenizer_impl::{UAX29URLEmailTokenizerImpl, YYEOF};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::standard::standard_analyzer::DEFAULT_MAX_TOKEN_LENGTH;
use crate::core::analysis::standard::standard_tokenizer as standard;
#[cfg(not(test))]
use crate::core::analysis::token_attributes::packed_token_attribute_impl::PackedTokenAttribute;
#[cfg(not(test))]
use crate::core::analysis::token_stream::{BuiltinTokenStream, ConcreteTokenStream};
use crate::core::analysis::token_stream::{TokenStream, default_attribute};
use crate::core::analysis::tokenizer::{Tokenizer, TokenizerBase};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Segments Unicode 12.1 text using the word break rules of [Unicode Standard Annex
/// #29](https://www.unicode.org/reports/tr29/) and additional rules for URLs and email addresses.
///
/// The grammar recognizes HTTP, HTTPS, FTP and file URLs. A domain name without a scheme needs a
/// recognized top-level domain. The scanner also accepts IP addresses as hosts.
///
/// For example, `mailto:Test@example.org` yields the word `mailto` followed by the email address
/// `Test@example.org`. The tokenizer preserves case.
pub struct UAX29URLEmailTokenizer {
  base: TokenizerBase,
  state: UAX29URLEmailTokenizerState,
}

/// Scanner state shared by the general attribute path and the borrowed packed stream.
struct UAX29URLEmailTokenizerState {
  scanner: UAX29URLEmailTokenizerImpl,
  // Positions to carry to the next emitted token or to the end of the stream.
  skipped_positions: i32,
  max_token_length: usize,
}
/// A word containing letters, possibly mixed with digits.
pub const ALPHANUM: i32 = 0;
/// A numeric sequence, which may include separators between digits.
pub const NUM: i32 = 1;
/// A run of characters with the Unicode `Complex_Context` line break property, as in Thai, Lao,
/// Myanmar or Khmer text.
pub const SOUTHEAST_ASIAN: i32 = 2;
/// A single Han ideograph with any attached marks.
pub const IDEOGRAPHIC: i32 = 3;
/// A single Hiragana character with any attached marks.
pub const HIRAGANA: i32 = 4;
/// A run of Katakana characters.
pub const KATAKANA: i32 = 5;
/// A run of Hangul letters.
pub const HANGUL: i32 = 6;
/// A URL, including a recognized host name without a scheme.
pub const URL: i32 = 7;
/// An email address.
pub const EMAIL: i32 = 8;
/// An emoji character or sequence, including flags and sequences joined by zero width joiners.
pub const EMOJI: i32 = 9;
/// Type attribute names indexed by this tokenizer's constants. Word and emoji types use the same
/// names as the standard tokenizer.
pub const TOKEN_TYPES: [&str; 10] = [
  standard::TOKEN_TYPES[standard::ALPHANUM as usize],
  standard::TOKEN_TYPES[standard::NUM as usize],
  standard::TOKEN_TYPES[standard::SOUTHEAST_ASIAN as usize],
  standard::TOKEN_TYPES[standard::IDEOGRAPHIC as usize],
  standard::TOKEN_TYPES[standard::HIRAGANA as usize],
  standard::TOKEN_TYPES[standard::KATAKANA as usize],
  standard::TOKEN_TYPES[standard::HANGUL as usize],
  "<URL>",
  "<EMAIL>",
  standard::TOKEN_TYPES[standard::EMOJI as usize],
];
/// Largest supported scan window, in UTF-16 code units.
pub const MAX_TOKEN_LENGTH_LIMIT: usize = 1024 * 1024;

impl UAX29URLEmailTokenizer {
  /// Sets the scan window in UTF-16 code units. A word longer than the window can produce several
  /// tokens. To skip long words, allow them to fit in the window and apply a length filter
  /// afterwards.
  ///
  /// Returns an error if `length` is outside `1..=MAX_TOKEN_LENGTH_LIMIT` or if shrinking the
  /// window would discard buffered input. Close the current stream before reducing the limit.
  pub fn set_max_token_length(&mut self, length: usize) -> Result<()> {
    if length < 1 {
      return Err(LuceneError::illegal_argument(
        "maxTokenLength must be greater than zero",
      ));
    }
    if length > MAX_TOKEN_LENGTH_LIMIT {
      return Err(LuceneError::illegal_argument(format!(
        "maxTokenLength may not exceed {MAX_TOKEN_LENGTH_LIMIT}"
      )));
    }
    if length != self.state.max_token_length {
      self.state.scanner.set_buffer_size(length)?;
      self.state.max_token_length = length;
    }
    Ok(())
  }
  /// Returns the current limit in UTF-16 code units.
  pub fn get_max_token_length(&self) -> usize {
    self.state.max_token_length
  }
  /// Uses the default token attributes and a limit of 255 UTF-16 code units. Set the reader
  /// before resetting the stream.
  pub fn new() -> Result<Self> {
    Ok(Self::with_att(default_attribute()?))
  }
  /// Uses the supplied attributes, adding term text, offsets, position increment and token type
  /// as needed.
  pub fn with_att(mut att: Attributes) -> Self {
    att.ensure_packed_token_attributes(&[
      AttributeKey::CharTerm,
      AttributeKey::Offset,
      AttributeKey::PositionIncrement,
      AttributeKey::Type,
    ]);
    Self {
      base: TokenizerBase::new(att),
      state: UAX29URLEmailTokenizerState {
        scanner: UAX29URLEmailTokenizerImpl::new(),
        skipped_positions: 0,
        max_token_length: DEFAULT_MAX_TOKEN_LENGTH,
      },
    }
  }
}

impl UAX29URLEmailTokenizerState {
  fn increment_token<A: AttributeSource>(
    &mut self,
    input: &mut ReaderEnum,
    att: &mut A,
    set_type: impl Fn(&mut A, &'static str) -> Result<()>,
  ) -> Result<bool> {
    att.clear_attributes()?;
    self.skipped_positions = 0;
    loop {
      let token_type = self.scanner.get_next_token(input)?;
      if token_type == YYEOF {
        return Ok(false);
      }
      if self.scanner.yylength() <= self.max_token_length {
        att.set_position_increment(self.skipped_positions + 1)?;
        self.scanner.get_text(att)?;
        // Correct both ends of the match in UTF-16 units. The term buffer counts Rust `char`
        // values.
        let start = self.scanner.yychar();
        let left = input.correct_offset(start);
        let right = input.correct_offset(start.wrapping_add(self.scanner.yylength() as i32));
        att.set_offset(left, right)?;
        set_type(att, TOKEN_TYPES[token_type as usize])?;
        return Ok(true);
      }
      // If a match exceeds the limit, carry its position to the next token or to `end`.
      self.skipped_positions += 1;
    }
  }

  fn end<A: AttributeSource>(&self, input: &ReaderEnum, att: &mut A) -> Result<()> {
    att.end_attributes();
    // The final offset includes trailing separators and any skipped input.
    let offset = input.correct_offset(
      self
        .scanner
        .yychar()
        .wrapping_add(self.scanner.yylength() as i32),
    );
    att.set_offset(offset, offset)?;
    // At end of input there is no following token to carry the remaining positions.
    att.set_position_increment(att.get_position_increment()? + self.skipped_positions)
  }
}

impl TokenStream for UAX29URLEmailTokenizer {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    self.state.increment_token(
      &mut self.base.input,
      &mut self.base.token_stream_base.att,
      |att, type_| att.set_type(type_),
    )
  }

  fn end(&mut self) -> Result<()> {
    self
      .state
      .end(&self.base.input, &mut self.base.token_stream_base.att)
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.state.scanner.yyreset();
    self.state.skipped_positions = 0;
    Ok(())
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Attributes {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.get_attribute_source_mut()
  }
}
impl Tokenizer for UAX29URLEmailTokenizer {
  fn get_tokenizer_base_mut(&mut self) -> &mut TokenizerBase {
    &mut self.base
  }
  fn get_tokenizer_base(&self) -> &TokenizerBase {
    &self.base
  }
}
impl Closeable for UAX29URLEmailTokenizer {
  fn close(&mut self) -> Result<()> {
    self.base.close()?;
    self.state.scanner.yyreset();
    Ok(())
  }
}

#[cfg(not(test))]
impl BuiltinTokenStream for UAX29URLEmailTokenizer {
  fn concrete_stream(&mut self) -> Option<impl ConcreteTokenStream + '_> {
    Some(UAX29URLEmailPackedStream {
      state: &mut self.state,
      input: &mut self.base.input,
      att: self.base.token_stream_base.att.packed_token_mut()?,
    })
  }
}

// Borrow the scanner, reader and packed attributes after reset. The owning tokenizer still
// handles reader changes, resets and closing.
#[cfg(not(test))]
struct UAX29URLEmailPackedStream<'a> {
  state: &'a mut UAX29URLEmailTokenizerState,
  input: &'a mut ReaderEnum,
  att: &'a mut PackedTokenAttribute,
}

#[cfg(not(test))]
impl Closeable for UAX29URLEmailPackedStream<'_> {}

#[cfg(not(test))]
impl ConcreteTokenStream for UAX29URLEmailPackedStream<'_> {}

#[cfg(not(test))]
impl TokenStream for UAX29URLEmailPackedStream<'_> {
  type Attrs = PackedTokenAttribute;

  fn increment_token(&mut self) -> Result<bool> {
    self
      .state
      .increment_token(self.input, self.att, PackedTokenAttribute::set_static_type)
  }

  fn end(&mut self) -> Result<()> {
    self.state.end(self.input, self.att)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.att
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.att
  }
}
