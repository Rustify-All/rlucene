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
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes, default_attribute};
use crate::core::analysis::tokenizer::{Tokenizer, TokenizerBase};
use crate::core::util::attribute_source::{AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::test_framework::core::analysis::token::{Token, with_all};

#[allow(dead_code)] // for quick search
struct TestGraphTokenizers;

/// Graph syntax used by TestGraphTokenFilter. A slash separates alternatives
/// at one position. A colon followed by a number supplies the position length.
pub(super) struct GraphTokenizer {
  base: TokenizerBase,
  tokens: Option<Vec<Token>>,
  upto: usize,
  input_length: i32,
}
impl GraphTokenizer {
  pub(super) fn new() -> Result<Self> {
    Ok(Self {
      base: TokenizerBase::new(default_attribute()?),
      tokens: None,
      upto: 0,
      input_length: 0,
    })
  }
}
impl TokenStream for GraphTokenizer {
  type Attrs = Attributes;
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.tokens = None;
    self.upto = 0;
    Ok(())
  }
  fn increment_token(&mut self) -> Result<bool> {
    if self.tokens.is_none() {
      self.fill_tokens()?;
    }
    let tokens = self
      .tokens
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("graph tokens were not loaded"))?;
    if self.upto == tokens.len() {
      return Ok(false);
    }
    let t = &tokens[self.upto];
    self.upto += 1;
    let att = self.base.get_attribute_source_mut();
    att.clear_attributes()?;
    let (len, term) = t.char_term_buffer()?;
    att.copy_buffer(term, 0, len)?;
    att.set_offset(t.start_offset()?, t.end_offset()?)?;
    att.set_position_increment(t.get_position_increment()?)?;
    att.set_position_length(t.get_position_length()?)?;
    Ok(true)
  }
  fn end(&mut self) -> Result<()> {
    self.base.end()?;
    let last_offset = if let Some(t) = self.tokens.as_ref().and_then(|v| v.last()) {
      t.end_offset()?
    } else {
      0
    };
    let last = self.correct_offset(last_offset);
    let end = self.correct_offset(self.input_length);
    self.base.get_attribute_source_mut().set_offset(last, end)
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
impl Tokenizer for GraphTokenizer {
  fn get_tokenizer_base_mut(&mut self) -> &mut TokenizerBase {
    &mut self.base
  }
  fn get_tokenizer_base(&self) -> &TokenizerBase {
    &self.base
  }
}
impl Closeable for GraphTokenizer {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
impl GraphTokenizer {
  fn fill_tokens(&mut self) -> Result<()> {
    let mut sb = String::new();
    let mut buffer = ['\0'; 256];
    loop {
      let count = self.base.input.read_buf(&mut buffer)?;
      if count == -1 {
        break;
      }
      sb.extend(&buffer[..count as usize]);
    }
    self.input_length = sb.encode_utf16().count() as i32;
    let mut tokens = Vec::new();
    let mut pos = 0;
    let mut max_pos = -1;
    let mut offset = 0;
    for part in sb.trim_end_matches(' ').split(' ') {
      let mut first_at_pos = true;
      let mut min_pos_length = i32::MAX;
      for part2 in part.trim_end_matches('/').split('/') {
        let (token, pos_length) = if let Some((term, len)) = part2.split_once(':') {
          (
            term,
            len
              .parse::<i32>()
              .map_err(|_| LuceneError::number_format(len.to_owned()))?,
          )
        } else {
          (part2, 1)
        };
        max_pos = max_pos.max(pos + pos_length);
        min_pos_length = min_pos_length.min(pos_length);
        let t = with_all(
          token,
          i32::from(first_at_pos),
          offset,
          offset + 2 * pos_length - 1,
          pos_length,
        )?;
        first_at_pos = false;
        tokens.push(t);
      }
      pos += min_pos_length;
      offset = 2 * pos;
    }
    assert!(
      max_pos <= pos,
      "input string mal-formed: posLength>1 tokens hang over the end"
    );
    self.tokens = Some(tokens);
    Ok(())
  }
}
