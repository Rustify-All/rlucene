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
use crate::core::analysis::standard::standard_tokenizer::MAX_TOKEN_LENGTH_LIMIT;
#[cfg(not(test))]
use crate::core::analysis::token_attributes::packed_token_attribute_impl::PackedTokenAttribute;
#[cfg(not(test))]
use crate::core::analysis::token_stream::{BuiltinTokenStream, ConcreteTokenStream};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes, default_attribute};
use crate::core::analysis::tokenizer::{Tokenizer, TokenizerBase};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};

const REQUIRED_ATTRIBUTES: &[AttributeKey] = &[AttributeKey::CharTerm, AttributeKey::Offset];

pub struct CharTokenizer<S, A: TokenStreamAttributes = Attributes> {
  state: CharTokenizerState<S>,
  pub(crate) tokenizer_base: TokenizerBase<A>,
}

struct CharTokenizerState<S> {
  offset: i32,
  buffer_index: usize,
  data_len: usize,
  final_offset: i32,
  max_token_len: usize,
  io_buffer: CharacterBuffer,
  sub: S,
}
impl<S> CharTokenizer<S, Attributes>
where
  S: CharTokenizerBase,
{
  pub fn new(sub: S) -> Result<Self> {
    Self::with_max_token_len(default_attribute()?, DEFAULT_MAX_WORD_LEN, sub)
  }

  pub fn with_att(att: Attributes, sub: S) -> Result<Self> {
    Self::with_attributes(att, sub)
  }

  pub fn with_max_token_len(att: Attributes, max_token_len: usize, sub: S) -> Result<Self> {
    Self::with_max_token_len_and_attributes(att, max_token_len, sub)
  }
}

#[cfg(not(test))]
impl<S: CharTokenizerBase> BuiltinTokenStream for CharTokenizer<S> {
  fn concrete_stream(&mut self) -> Option<impl ConcreteTokenStream + '_> {
    let att = self
      .tokenizer_base
      .token_stream_base
      .att
      .packed_token_mut()?;
    Some(CharPackedStream {
      state: &mut self.state,
      input: &mut self.tokenizer_base.input,
      att,
    })
  }
}

impl<S, A> CharTokenizer<S, A>
where
  S: CharTokenizerBase,
  A: TokenStreamAttributes,
{
  pub fn with_attributes(att: A, sub: S) -> Result<Self> {
    Self::with_max_token_len_and_attributes(att, DEFAULT_MAX_WORD_LEN, sub)
  }

  pub fn with_max_token_len_and_attributes(
    mut att: A,
    max_token_len: usize,
    sub: S,
  ) -> Result<Self> {
    if max_token_len > MAX_TOKEN_LENGTH_LIMIT || max_token_len == 0 {
      return Err(LuceneError::illegal_argument(format!(
        "maxTokenLen must be greater than 0 and less than {}, passed: {}",
        MAX_TOKEN_LENGTH_LIMIT, max_token_len
      )));
    }
    att.ensure_packed_token_attributes(REQUIRED_ATTRIBUTES);
    Ok(CharTokenizer {
      state: CharTokenizerState {
        offset: 0,
        buffer_index: 0,
        data_len: 0,
        final_offset: 0,
        max_token_len,
        io_buffer: CharacterUtils::new_character_buffer(I_BUFFER_SIZE)?,
        sub,
      },
      tokenizer_base: TokenizerBase::new(att),
    })
  }
}

impl<S: CharTokenizerBase> CharTokenizerState<S> {
  #[inline]
  fn scan_token<A: AttributeSource>(
    &mut self,
    input: &mut ReaderEnum,
    att: &mut A,
  ) -> Result<bool> {
    let mut length: usize = 0;
    let mut start: i32 = -1;
    let mut end: i32 = -1;
    loop {
      if self.buffer_index >= self.data_len {
        CharacterUtils::fill(&mut self.io_buffer, input)?;
        if self.io_buffer.get_length() == 0 {
          self.data_len = 0;
          if length > 0 {
            break;
          } else {
            self.final_offset = input.correct_offset(self.offset);
            return Ok(false);
          }
        }
        self.data_len = self.io_buffer.get_length();
        self.buffer_index = 0;
      }
      let c = self.io_buffer.get_buffer()[self.buffer_index];
      self.buffer_index += 1;
      // Rust buffers contain scalar values; Lucene offsets count UTF-16 code units.
      let char_count = c.len_utf16() as i32;
      self.offset += char_count;
      if self.sub.is_token_char(&c) {
        let mut buffer = att.buffer_mut()?;
        if length == 0 {
          // start of token
          debug_assert_eq!(start, -1);
          start = self.offset - char_count;
          end = start;
        } else if length >= buffer.len() - 1 {
          buffer = att.resize_buffer(2 + length)?;
        }

        buffer[length] = c;
        length += 1;
        end += char_count;

        if end - start >= self.max_token_len as i32 {
          break;
        }
      } else if length > 0 {
        break;
      }
    }
    att.set_length(length)?;
    debug_assert_ne!(start, -1);
    self.final_offset = input.correct_offset(end);
    att.set_offset(input.correct_offset(start), self.final_offset)?;
    Ok(true)
  }

  #[inline]
  fn finish<A: AttributeSource>(&self, att: &mut A) -> Result<()> {
    att.end_attributes();
    att.set_offset(self.final_offset, self.final_offset)
  }
}

#[cfg(not(test))]
struct CharPackedStream<'a, S> {
  state: &'a mut CharTokenizerState<S>,
  input: &'a mut ReaderEnum,
  att: &'a mut PackedTokenAttribute,
}

// The owning tokenizer manages the reader's lifecycle.
#[cfg(not(test))]
impl<S> Closeable for CharPackedStream<'_, S> {}

#[cfg(not(test))]
impl<S: CharTokenizerBase> ConcreteTokenStream for CharPackedStream<'_, S> {}

#[cfg(not(test))]
impl<S: CharTokenizerBase> TokenStream for CharPackedStream<'_, S> {
  type Attrs = PackedTokenAttribute;

  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    self.att.clear_attributes()?;
    self.state.scan_token(self.input, self.att)
  }

  fn end(&mut self) -> Result<()> {
    self.state.finish(self.att)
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

impl<S, A: TokenStreamAttributes> Drop for CharTokenizer<S, A> {
  fn drop(&mut self) {
    let _ = self.tokenizer_base.close();
  }
}

impl<S, A> Closeable for CharTokenizer<S, A>
where
  S: CharTokenizerBase,
  A: TokenStreamAttributes,
{
  fn close(&mut self) -> Result<()> {
    self.tokenizer_base.close()
  }
}

impl<S, A> TokenStream for CharTokenizer<S, A>
where
  S: CharTokenizerBase,
  A: TokenStreamAttributes,
{
  type Attrs = A;

  fn increment_token(&mut self) -> Result<bool> {
    // A caller may replace attributes between calls. Select for this call,
    // then keep the original character/token body concrete.
    let input = &mut self.tokenizer_base.input;
    let source = &mut self.tokenizer_base.token_stream_base.att;
    if let Some(att) = source.clear_and_get_packed_for_tokenizer(REQUIRED_ATTRIBUTES)? {
      self.state.scan_token(input, att)
    } else {
      self.state.scan_token(input, source)
    }
  }

  fn end(&mut self) -> Result<()> {
    self
      .state
      .finish(&mut self.tokenizer_base.token_stream_base.att)
  }

  fn reset(&mut self) -> Result<()> {
    self.tokenizer_base.reset()?;
    self.state.buffer_index = 0;
    self.state.offset = 0;
    self.state.data_len = 0;
    self.state.final_offset = 0;
    self.state.io_buffer.reset();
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

impl<S, A> Tokenizer for CharTokenizer<S, A>
where
  S: CharTokenizerBase,
  A: TokenStreamAttributes,
{
  fn get_tokenizer_base_mut(&mut self) -> &mut TokenizerBase<A> {
    &mut self.tokenizer_base
  }

  fn get_tokenizer_base(&self) -> &TokenizerBase<A> {
    &self.tokenizer_base
  }
}
/// An trait for simple, character-oriented tokenizers.
pub trait CharTokenizerBase {
  fn is_token_char(&self, c: &char) -> bool;
}
/// Creates a new instance of [`CharTokenizer`] using a custom predicate, supplied as a method
/// reference or lambda expression.
/// The predicate should return `true` for all valid token characters.
/// Function pointers and closures with captured state are both accepted.
pub fn from_token_char_predicate<P>(
  token_char_predicate: P,
) -> Result<CharTokenizer<CharTokenizerImpl<P>>>
where
  P: Fn(i32) -> bool,
{
  from_token_char_predicate_with_attr(default_attribute()?, token_char_predicate)
}

/// Creates a new instance of CharTokenizer with the supplied attribute factory using a custom predicate, supplied as method reference or lambda expression. The predicate should return true for all valid token characters.
pub fn from_token_char_predicate_with_attr<P>(
  att: Attributes,
  f: P,
) -> Result<CharTokenizer<CharTokenizerImpl<P>>>
where
  P: Fn(i32) -> bool,
{
  CharTokenizerImpl::new(att, f)
}
/// Creates a new instance of CharTokenizer using a custom predicate,
/// supplied as method reference or lambda expression.
/// The predicate should return true for all valid token separator characters.
/// This method is provided for convenience to easily use predicates that are negated (they match the separator characters, not the token characters).
pub fn from_separator_char_predicate<P>(
  separator_char_predicate: P,
) -> Result<CharTokenizer<CharTokenizerImpl<P>>>
where
  P: Fn(i32) -> bool,
{
  from_separator_char_predicate_with_attr(default_attribute()?, separator_char_predicate)
}
/// Creates a new instance of CharTokenizer with the supplied attribute factory using a custom predicate,
/// supplied as method reference or lambda expression.
/// The predicate should return true for all valid token separator characters.
pub fn from_separator_char_predicate_with_attr<P>(
  att: Attributes,
  separator_char_predicate: P,
) -> Result<CharTokenizer<CharTokenizerImpl<P>>>
where
  P: Fn(i32) -> bool,
{
  from_token_char_predicate_with_attr(att, separator_char_predicate)
}

pub const DEFAULT_MAX_WORD_LEN: usize = 255;
const I_BUFFER_SIZE: usize = 4096;

pub struct CharTokenizerImpl<P = fn(i32) -> bool> {
  token_char_predicate: P,
}
impl<P> CharTokenizerImpl<P>
where
  P: Fn(i32) -> bool,
{
  fn new(att: Attributes, token_char_predicate: P) -> Result<CharTokenizer<CharTokenizerImpl<P>>> {
    let v = CharTokenizerImpl {
      token_char_predicate,
    };
    CharTokenizer::with_att(att, v)
  }
}
impl<P> CharTokenizerBase for CharTokenizerImpl<P>
where
  P: Fn(i32) -> bool,
{
  fn is_token_char(&self, c: &char) -> bool {
    (self.token_char_predicate)(*c as i32)
  }
}
