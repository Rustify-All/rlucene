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
use crate::core::analysis::standard::standard_analyzer::DEFAULT_MAX_TOKEN_LENGTH;
use crate::core::analysis::standard::standard_tokenizer_impl::{StandardTokenizerImpl, YYEOF};
use crate::core::analysis::token_attributes::packed_token_attribute_impl::PackedTokenAttribute;
#[cfg(not(test))]
use crate::core::analysis::token_stream::ConcreteTokenStream;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes, default_attribute};
use crate::core::analysis::tokenizer::{Tokenizer, TokenizerBase};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
/// A grammar-based tokenizer derived from Lucene's JFlex tokenizer.
///
/// This struct implements the Word Break rules from the Unicode Text
/// Segmentation algorithm, as specified in
/// [Unicode Standard Annex #29](http://unicode.org/reports/tr29/).
///
/// Many applications have specific tokenizer requirements. If this tokenizer
/// does not suit your application, consider copying this source code directory
/// into your project and maintaining your own grammar-based tokenizer.
pub struct StandardTokenizer<A: TokenStreamAttributes = Attributes> {
  state: StandardTokenizerState,
  tokenizer_base: TokenizerBase<A>,
}

struct StandardTokenizerState {
  /// The Rust port of Lucene's JFlex-generated scanner.
  scanner: StandardTokenizerImpl,
  skipped_positions: i32,
  max_token_length: usize,
}
/// Alpha/numeric token type.
pub const ALPHANUM: i32 = 0;

/// Numeric token type.
pub const NUM: i32 = 1;

/// Southeast Asian token type.
pub const SOUTHEAST_ASIAN: i32 = 2;

/// Ideographic token type.
pub const IDEOGRAPHIC: i32 = 3;

/// Hiragana token type.
pub const HIRAGANA: i32 = 4;

/// Katakana token type.
pub const KATAKANA: i32 = 5;

/// Hangul token type.
pub const HANGUL: i32 = 6;

/// Emoji token type.
pub const EMOJI: i32 = 7;

/// Absolute maximum sized token
pub const MAX_TOKEN_LENGTH_LIMIT: usize = 1024 * 1024;
/// String token types corresponding to `i32` token-type constants.
pub const TOKEN_TYPES: [&str; 8] = [
  "<ALPHANUM>",
  "<NUM>",
  "<SOUTHEAST_ASIAN>",
  "<IDEOGRAPHIC>",
  "<HIRAGANA>",
  "<KATAKANA>",
  "<HANGUL>",
  "<EMOJI>",
];

// This tokenizer produces term text, offsets, position increments and token types.
const REQUIRED_ATTRIBUTES: &[AttributeKey] = &[
  AttributeKey::CharTerm,
  AttributeKey::Offset,
  AttributeKey::PositionIncrement,
  AttributeKey::Type,
];

impl StandardTokenizer<Attributes> {
  /// Creates a new instance of [`StandardTokenizer`].
  ///
  /// Supply the input with [`TokenStream::set_reader`] before resetting the token stream.
  ///
  /// See <http://issues.apache.org/jira/browse/LUCENE-1068>
  pub fn new() -> Result<Self> {
    Ok(Self::with_att(default_attribute()?))
  }

  /// Creates a standard tokenizer using the supplied attributes.
  pub fn with_att(att: Attributes) -> Self {
    Self::with_attributes(att)
  }

  /// Borrows the default attributes for an already-reset stream.
  #[cfg(not(test))]
  pub(crate) fn packed_stream(
    &mut self,
  ) -> Option<impl ConcreteTokenStream<Attrs = PackedTokenAttribute> + '_> {
    let att = self
      .tokenizer_base
      .token_stream_base
      .att
      .packed_token_mut()?;
    Some(StandardPackedStream {
      state: &mut self.state,
      input: &self.tokenizer_base.input,
      att,
    })
  }
}

impl<A: TokenStreamAttributes> StandardTokenizer<A> {
  /// Creates the scanner and registers its required token attributes.
  pub fn with_attributes(mut att: A) -> Self {
    att.ensure_packed_token_attributes(REQUIRED_ATTRIBUTES);
    let tokenizer_base = TokenizerBase::new(att);
    let scanner = StandardTokenizerImpl::new(ReaderEnum::default());
    Self {
      state: StandardTokenizerState {
        scanner,
        skipped_positions: 0,
        max_token_length: DEFAULT_MAX_TOKEN_LENGTH,
      },
      tokenizer_base,
    }
  }
  /// Sets the maximum allowed token length.
  ///
  /// Tokens longer than this value will be split at this length and emitted as
  /// multiple tokens. To discard long tokens, increase this limit and then
  /// filter the resulting tokens by length. The default value
  /// is [`DEFAULT_MAX_TOKEN_LENGTH`].
  ///
  /// # Errors
  ///
  /// Returns an error if the given length is outside the range
  /// `[1, MAX_TOKEN_LENGTH_LIMIT]`.
  #[inline(always)]
  pub fn set_max_token_length(&mut self, length: usize) -> Result<()> {
    if length < 1 {
      return Err(LuceneError::illegal_argument(
        "maxTokenLength must be greater than zero",
      ));
    } else if length > MAX_TOKEN_LENGTH_LIMIT {
      return Err(LuceneError::illegal_argument(format!(
        "maxTokenLength may not exceed {MAX_TOKEN_LENGTH_LIMIT}"
      )));
    }
    if length != self.state.max_token_length {
      self.state.max_token_length = length;
      self.state.scanner.set_buffer_size(length);
    }
    Ok(())
  }
  /// Returns the current maximum token length. See [`Self::set_max_token_length`].
  pub fn get_max_token_length(&self) -> usize {
    self.state.max_token_length
  }
}

impl StandardTokenizerState {
  #[inline(always)]
  fn scan_token<A: AttributeSource>(
    &mut self,
    input: &ReaderEnum,
    att: &mut A,
    set_type: impl Fn(&mut A, &'static str) -> Result<()>,
  ) -> Result<bool> {
    self.skipped_positions = 0;
    loop {
      let token_type = self.scanner.get_next_token()?;
      if token_type == YYEOF {
        return Ok(false);
      }

      let length = self.scanner.match_length_units;
      if length <= self.max_token_length {
        att.set_position_increment(self.skipped_positions + 1)?;
        self.scanner.get_text(att)?;
        let start = self.scanner.yychar();
        let end = start + length as i32;
        att.set_offset(input.correct_offset(start), input.correct_offset(end))?;
        set_type(
          att,
          TOKEN_TYPES
            .get(token_type as usize)
            .ok_or_else(|| LuceneError::illegal_state("invalid token type"))?,
        )?;
        return Ok(true);
      }

      // A term skipped for being too long still contributes to the position increment.
      self.skipped_positions += 1;
    }
  }

  #[inline]
  fn finish<A: AttributeSource>(&self, input: &ReaderEnum, att: &mut A) -> Result<()> {
    att.end_attributes();
    // Set the final offset.
    let final_offset =
      input.correct_offset(self.scanner.yychar() + self.scanner.match_length_units as i32);
    att.set_offset(final_offset, final_offset)?;
    // Account for any tokens skipped at the end of the stream.
    let position_increment = att.get_position_increment()?;
    // Include positions skipped after the final emitted token.
    att.set_position_increment(position_increment + self.skipped_positions)
  }
}

#[cfg(not(test))]
struct StandardPackedStream<'a> {
  state: &'a mut StandardTokenizerState,
  input: &'a ReaderEnum,
  att: &'a mut PackedTokenAttribute,
}

// The owning tokenizer manages the reader's lifecycle.
#[cfg(not(test))]
impl Closeable for StandardPackedStream<'_> {}

#[cfg(not(test))]
impl ConcreteTokenStream for StandardPackedStream<'_> {}

#[cfg(not(test))]
impl TokenStream for StandardPackedStream<'_> {
  type Attrs = PackedTokenAttribute;

  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    self.att.clear_attributes()?;
    self
      .state
      .scan_token(self.input, self.att, PackedTokenAttribute::set_static_type)
  }

  fn end(&mut self) -> Result<()> {
    self.state.finish(self.input, self.att)
  }

  #[inline]
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.att
  }

  #[inline]
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.att
  }
}

impl<A: TokenStreamAttributes> Closeable for StandardTokenizer<A> {
  fn close(&mut self) -> Result<()> {
    self.tokenizer_base.close()?;
    self
      .state
      .scanner
      .yyreset(self.tokenizer_base.input.clone());
    Ok(())
  }
}

impl<A: TokenStreamAttributes> TokenStream for StandardTokenizer<A> {
  type Attrs = A;

  #[inline(always)]
  fn increment_token(&mut self) -> Result<bool> {
    // Select the registered implementations for this call, including after
    // a caller replaces the attribute source.
    let input = &self.tokenizer_base.input;
    let source = &mut self.tokenizer_base.token_stream_base.att;
    if let Some(att) = source.clear_and_get_packed_for_tokenizer(REQUIRED_ATTRIBUTES)? {
      self
        .state
        .scan_token(input, att, PackedTokenAttribute::set_static_type)
    } else {
      self
        .state
        .scan_token(input, source, |att, token_type| att.set_type(token_type))
    }
  }

  fn end(&mut self) -> Result<()> {
    self.state.finish(
      &self.tokenizer_base.input,
      &mut self.tokenizer_base.token_stream_base.att,
    )
  }

  fn reset(&mut self) -> Result<()> {
    self.tokenizer_base.reset()?;
    self
      .state
      .scanner
      .yyreset(self.tokenizer_base.input.clone());
    self.state.skipped_positions = 0;
    Ok(())
  }

  fn get_attribute_source(&self) -> &A {
    self.tokenizer_base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut A {
    self.tokenizer_base.get_attribute_source_mut()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.tokenizer_base.set_reader(input)
  }
}

impl<A: TokenStreamAttributes> Tokenizer for StandardTokenizer<A> {
  fn get_tokenizer_base_mut(&mut self) -> &mut TokenizerBase<A> {
    &mut self.tokenizer_base
  }

  fn get_tokenizer_base(&self) -> &TokenizerBase<A> {
    &self.tokenizer_base
  }
}
