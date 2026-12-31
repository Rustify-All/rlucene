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

/// The grammar-based tokenizer used by StandardAnalyzer before Lucene 3.1.
pub struct ClassicTokenizer {
  base: TokenizerBase,
  state: ClassicTokenizerState,
}

struct ClassicTokenizerState {
  scanner: ClassicTokenizerImpl,
  skipped_positions: i32,
  max_token_length: usize,
}
pub const ALPHANUM: i32 = 0;
pub const APOSTROPHE: i32 = 1;
pub const ACRONYM: i32 = 2;
pub const COMPANY: i32 = 3;
pub const EMAIL: i32 = 4;
pub const HOST: i32 = 5;
pub const NUM: i32 = 6;
pub const CJ: i32 = 7;
pub const ACRONYM_DEP: i32 = 8;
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
  /// Tokens longer than this limit are skipped but still occupy positions.
  pub fn set_max_token_length(&mut self, length: usize) -> Result<()> {
    if length < 1 {
      return Err(LuceneError::illegal_argument(
        "maxTokenLength must be greater than zero",
      ));
    }
    self.state.max_token_length = length;
    Ok(())
  }
  pub fn get_max_token_length(&self) -> usize {
    self.state.max_token_length
  }
  pub fn new() -> Result<Self> {
    Ok(Self::with_att(default_attribute()?))
  }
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
        let start = self.scanner.yychar();
        let left = input.correct_offset(start);
        let right = input.correct_offset(start.wrapping_add(self.scanner.yylength() as i32));
        att.set_offset(left, right)?;
        if token_type == ACRONYM_DEP {
          set_type(att, TOKEN_TYPES[HOST as usize])?;
          att.set_length(att.length()? - 1)?; // Remove the extra '.' after setting the offsets.
        } else {
          set_type(att, TOKEN_TYPES[token_type as usize])?;
        }
        return Ok(true);
      }
      // A skipped long term still increments the position.
      self.skipped_positions += 1;
    }
  }

  fn end<A: AttributeSource>(&self, input: &ReaderEnum, att: &mut A) -> Result<()> {
    att.end_attributes();
    let offset = input.correct_offset(
      self
        .scanner
        .yychar()
        .wrapping_add(self.scanner.yylength() as i32),
    );
    att.set_offset(offset, offset)?;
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

// The owning tokenizer manages the reader and the scanner across resets.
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
