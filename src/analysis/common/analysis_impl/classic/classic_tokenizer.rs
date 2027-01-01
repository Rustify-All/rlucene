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
use super::classic_tokenizer_impl::{ClassicTokenizerImpl, YYEOF};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::standard::standard_analyzer::DEFAULT_MAX_TOKEN_LENGTH;

#[cfg(not(test))]
use crate::core::analysis::token_attributes::packed_token_attribute_impl::PackedTokenAttribute;
#[cfg(not(test))]
use crate::core::analysis::token_stream::{BuiltinTokenStream, ConcreteTokenStream};
use crate::core::analysis::token_stream::{TokenStream, default_attribute};
use crate::core::analysis::tokenizer::{Tokenizer, TokenizerBase};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Tokenizes text with the JFlex grammar used by Lucene's `StandardTokenizer` before version 3.1.
///
/// The grammar splits most European-language text at punctuation. It keeps dots in host names and
/// recognizes email addresses as single tokens. A hyphen usually separates words, but a product
/// number such as `978-0-94045043-1` stays intact.
///
/// Use [`ClassicFilter`](super::classic_filter::ClassicFilter) to remove possessive suffixes and
/// dots in acronyms. For Unicode word boundaries, see
/// [`StandardTokenizer`](crate::core::analysis::standard::standard_tokenizer::StandardTokenizer).
///
/// The scanner tables encode fixed rules. Applications that need other token boundaries can use
/// this tokenizer as a starting point for a custom grammar.
pub struct ClassicTokenizer {
  base: TokenizerBase,
  state: ClassicTokenizerState,
}

/// Scanner state shared by the general attribute path and the borrowed packed stream.
struct ClassicTokenizerState {
  scanner: ClassicTokenizerImpl,
  // Positions to carry to the next emitted token or to the end of the stream.
  skipped_positions: i32,
  max_token_length: usize,
}
/// A run of letters or digits. The classic grammar also includes Thai characters here.
pub const ALPHANUM: i32 = 0;
/// A word with internal apostrophes, such as `O'Reilly's`. The tokenizer retains the suffix.
pub const APOSTROPHE: i32 = 1;
/// A sequence of single letters followed by dots, such as `U.S.A.`.
pub const ACRONYM: i32 = 2;
/// Two groups of letters joined by `&` or `@`, as in `AT&T` or `Excite@Home`.
pub const COMPANY: i32 = 3;
/// An email address with a dotted domain.
pub const EMAIL: i32 = 4;
/// A dotted name such as `www.example.org`. A dotted IP address can also match this rule.
pub const HOST: i32 = 5;
/// A punctuated number or product code. Every other segment must contain a digit.
pub const NUM: i32 = 6;
/// One character from the Chinese and Japanese ranges in the classic grammar. Korean letters
/// participate in [`ALPHANUM`] runs.
pub const CJ: i32 = 7;
/// Legacy scanner match for a dotted name ending in a period. The tokenizer emits it as [`HOST`]
/// and drops the last period from the term.
pub const ACRONYM_DEP: i32 = 8;
/// Type attribute names indexed by the numeric token constants. [`ACRONYM_DEP`] is used only
/// inside the tokenizer.
pub const TOKEN_TYPES: [&str; 9] = [
  "<ALPHANUM>",
  "<APOSTROPHE>",
  "<ACRONYM>",
  "<COMPANY>",
  "<EMAIL>",
  "<HOST>",
  "<NUM>",
  "<CJ>",
  "<ACRONYM_DEP>",
];

impl ClassicTokenizer {
  /// Sets the maximum match length in UTF-16 code units. Zero is invalid.
  ///
  /// The tokenizer skips each longer match and counts it as one position. The check precedes any
  /// shortening of the term, including removal of a host name's trailing period.
  pub fn set_max_token_length(&mut self, length: usize) -> Result<()> {
    if length < 1 {
      return Err(LuceneError::illegal_argument(
        "maxTokenLength must be greater than zero",
      ));
    }
    self.state.max_token_length = length;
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
      state: ClassicTokenizerState {
        scanner: ClassicTokenizerImpl::new(),
        skipped_positions: 0,
        max_token_length: DEFAULT_MAX_TOKEN_LENGTH,
      },
    }
  }
}

impl ClassicTokenizerState {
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
        // A trailing dot makes a host such as `www.example.org.` look like an acronym. Preserve
        // its internal dots by reporting it as a host (LUCENE-1068).
        if token_type == ACRONYM_DEP {
          set_type(att, TOKEN_TYPES[HOST as usize])?;
          att.set_length(att.length()? - 1)?; // Remove the extra '.' after setting the offsets.
        } else {
          set_type(att, TOKEN_TYPES[token_type as usize])?;
        }
        return Ok(true);
      }
      // Count one position for the whole match, regardless of its length.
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

impl TokenStream for ClassicTokenizer {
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
impl Tokenizer for ClassicTokenizer {
  fn get_tokenizer_base_mut(&mut self) -> &mut TokenizerBase {
    &mut self.base
  }
  fn get_tokenizer_base(&self) -> &TokenizerBase {
    &self.base
  }
}
impl Closeable for ClassicTokenizer {
  fn close(&mut self) -> Result<()> {
    self.base.close()?;
    self.state.scanner.yyreset();
    Ok(())
  }
}

#[cfg(not(test))]
impl BuiltinTokenStream for ClassicTokenizer {
  fn concrete_stream(&mut self) -> Option<impl ConcreteTokenStream + '_> {
    Some(ClassicPackedStream {
      state: &mut self.state,
      input: &mut self.base.input,
      att: self.base.token_stream_base.att.packed_token_mut()?,
    })
  }
}

// Borrow the scanner, reader and packed attributes after reset. The owning tokenizer still
// handles reader changes, resets and closing.
#[cfg(not(test))]
struct ClassicPackedStream<'a> {
  state: &'a mut ClassicTokenizerState,
  input: &'a mut ReaderEnum,
  att: &'a mut PackedTokenAttribute,
}

#[cfg(not(test))]
impl Closeable for ClassicPackedStream<'_> {}

#[cfg(not(test))]
impl ConcreteTokenStream for ClassicPackedStream<'_> {}

#[cfg(not(test))]
impl TokenStream for ClassicPackedStream<'_> {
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
