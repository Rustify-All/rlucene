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
use crate::core::analysis::reader::{Reader, ReaderEnum};
use crate::core::analysis::standard::standard_tokenizer::MAX_TOKEN_LENGTH_LIMIT;
#[cfg(not(test))]
use crate::core::analysis::token_attributes::packed_token_attribute_impl::PackedTokenAttribute;
#[cfg(not(test))]
use crate::core::analysis::token_stream::{BuiltinTokenStream, ConcreteTokenStream};
use crate::core::analysis::token_stream::{TokenStream, default_attribute};
use crate::core::analysis::tokenizer::{Tokenizer, TokenizerBase};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Emits the complete input, including empty text, as one token.
pub struct KeywordTokenizer {
  base: TokenizerBase,
  state: KeywordTokenizerState,
}

#[derive(Default)]
struct KeywordTokenizerState {
  done: bool,
  final_offset: i32,
}

impl KeywordTokenizer {
  /// Default initial size of the term buffer.
  pub const DEFAULT_BUFFER_SIZE: i32 = 256;

  /// Creates a tokenizer using the default term buffer size.
  pub fn new() -> Result<Self> {
    Self::with_buffer_size(Self::DEFAULT_BUFFER_SIZE)
  }

  /// Sets the initial term buffer size in characters. The size must be in `1..=1_048_576`. The
  /// buffer grows as needed, so even a longer input produces one token.
  pub fn with_buffer_size(buffer_size: i32) -> Result<Self> {
    Self::with_att_and_buffer_size(default_attribute()?, buffer_size)
  }

  /// Uses the supplied attributes and initial buffer size.
  pub fn with_att_and_buffer_size(att: Attributes, buffer_size: i32) -> Result<Self> {
    let mut base = TokenizerBase::new(att);
    let att = base.get_attribute_source_mut();
    att.ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::Offset]);
    if buffer_size > MAX_TOKEN_LENGTH_LIMIT as i32 || buffer_size <= 0 {
      return Err(LuceneError::illegal_argument(format!(
        "maxTokenLen must be greater than 0 and less than {MAX_TOKEN_LENGTH_LIMIT} passed: {buffer_size}"
      )));
    }
    att.resize_buffer(buffer_size as usize)?;
    Ok(Self {
      base,
      state: KeywordTokenizerState::default(),
    })
  }
}

impl KeywordTokenizerState {
  fn increment_token<A: AttributeSource>(
    &mut self,
    input: &mut ReaderEnum,
    att: &mut A,
  ) -> Result<bool> {
    if !self.done {
      att.clear_attributes()?;
      self.done = true;
      let mut upto = 0;
      let mut buffer = att.buffer_mut()?;
      loop {
        let length = input.read_range(buffer, upto, buffer.len() - upto)?;
        if length == -1 {
          break;
        }
        upto += length as usize;
        if upto == buffer.len() {
          let new_size = 1 + buffer.len();
          buffer = att.resize_buffer(new_size)?;
        }
      }
      // The term buffer stores scalar values, but offsets count UTF-16 units.
      let offset = buffer[..upto].iter().map(|ch| ch.len_utf16() as i32).sum();
      att.set_length(upto)?;
      self.final_offset = input.correct_offset(offset);
      let start = input.correct_offset(0);
      att.set_offset(start, self.final_offset)?;
      return Ok(true);
    }
    Ok(false)
  }

  fn end<A: AttributeSource>(&self, att: &mut A) -> Result<()> {
    att.end_attributes();
    // Set both final offsets to the corrected end of the complete input.
    att.set_offset(self.final_offset, self.final_offset)
  }
}

impl TokenStream for KeywordTokenizer {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    self
      .state
      .increment_token(&mut self.base.input, &mut self.base.token_stream_base.att)
  }

  fn end(&mut self) -> Result<()> {
    self.state.end(self.base.get_attribute_source_mut())
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.state.done = false;
    Ok(())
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

impl Tokenizer for KeywordTokenizer {
  fn get_tokenizer_base_mut(&mut self) -> &mut TokenizerBase {
    &mut self.base
  }

  fn get_tokenizer_base(&self) -> &TokenizerBase {
    &self.base
  }
}

impl Closeable for KeywordTokenizer {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

#[cfg(not(test))]
impl BuiltinTokenStream for KeywordTokenizer {
  fn concrete_stream(&mut self) -> Option<impl ConcreteTokenStream + '_> {
    Some(KeywordPackedStream {
      state: &mut self.state,
      input: &mut self.base.input,
      att: self.base.token_stream_base.att.packed_token_mut()?,
    })
  }
}

#[cfg(not(test))]
struct KeywordPackedStream<'a> {
  state: &'a mut KeywordTokenizerState,
  input: &'a mut ReaderEnum,
  att: &'a mut PackedTokenAttribute,
}

// The owning tokenizer manages the reader's lifecycle.
#[cfg(not(test))]
impl Closeable for KeywordPackedStream<'_> {}

#[cfg(not(test))]
impl ConcreteTokenStream for KeywordPackedStream<'_> {}

#[cfg(not(test))]
impl TokenStream for KeywordPackedStream<'_> {
  type Attrs = PackedTokenAttribute;

  fn increment_token(&mut self) -> Result<bool> {
    self.state.increment_token(self.input, self.att)
  }

  fn end(&mut self) -> Result<()> {
    self.state.end(self.att)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.att
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.att
  }
}
