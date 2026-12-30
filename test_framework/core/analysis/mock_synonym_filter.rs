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
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::collections::VecDeque;

/// Adds `dog` at the position of `dogs` and `cavy` across the two positions
/// of `guinea pig`. Both synonyms have a zero position increment and span
/// the source offsets of the text they replace.
pub struct MockSynonymFilter<T> {
  base: TokenFilterBase<T>,
  token_queue: VecDeque<Attributes>,
  end_of_input: bool,
}

impl<T: TokenStream<Attrs = Attributes>> MockSynonymFilter<T> {
  pub fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::CharTerm,
        AttributeKey::PositionIncrement,
        AttributeKey::Offset,
        AttributeKey::PositionLength,
        AttributeKey::Type,
      ]);
    Self {
      base: TokenFilterBase::new(input),
      token_queue: VecDeque::new(),
      end_of_input: false,
    }
  }

  fn term_equals(&self, term: &str) -> Result<bool> {
    let attributes = self.get_attribute_source();
    let term_chars = &attributes.buffer()?[..attributes.length()?];
    Ok(term_chars.iter().copied().eq(term.chars()))
  }

  fn add_synonym(&mut self, synonym_text: &str, pos_len: i32, end_offset: i32) -> Result<()> {
    let attributes = self.get_attribute_source_mut();
    attributes.set_empty()?.append_str(Some(synonym_text))?;
    attributes.set_position_increment(0)?;
    attributes.set_position_length(pos_len)?;
    let start_offset = attributes.start_offset()?;
    attributes.set_offset(start_offset, end_offset)?;
    attributes.set_type("SYNONYM")?;
    let synonym = attributes.clone_attributes()?;
    self.token_queue.push_back(synonym);
    Ok(())
  }

  fn add_synonym_and_restore_orig_token(
    &mut self,
    synonym_text: &str,
    pos_len: i32,
    end_offset: i32,
  ) -> Result<()> {
    let orig_token = self.get_attribute_source().clone_attributes()?;
    self.add_synonym(synonym_text, pos_len, end_offset)?;
    orig_token.copy_to(self.get_attribute_source_mut())
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenStream for MockSynonymFilter<T> {
  type Attrs = Attributes;

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.token_queue.clear();
    self.end_of_input = false;
    Ok(())
  }

  fn increment_token(&mut self) -> Result<bool> {
    if let Some(token) = self.token_queue.pop_front() {
      let attributes = self.get_attribute_source_mut();
      attributes.clear_attributes()?;
      token.copy_to(attributes)?;
      return Ok(true);
    }
    if self.end_of_input || !self.base.input.increment_token()? {
      self.end_of_input = true;
      return Ok(false);
    }

    if self.term_equals("dogs")? {
      let end_offset = self.get_attribute_source().end_offset()?;
      self.add_synonym_and_restore_orig_token("dog", 1, end_offset)?;
    } else if self.term_equals("guinea")? {
      let first_saved_token = self.get_attribute_source().clone_attributes()?;
      if self.base.input.increment_token()? {
        if self.term_equals("pig")? {
          let second_saved_token = self.get_attribute_source().clone_attributes()?;
          let second_end_offset = self.get_attribute_source().end_offset()?;
          first_saved_token.copy_to(self.get_attribute_source_mut())?;
          // The caller receives "guinea" first. Queue "cavy" at that position,
          // extending through "pig", then replay the saved second token.
          self.add_synonym("cavy", 2, second_end_offset)?;
          self.token_queue.push_back(second_saved_token);
        } else if self.term_equals("dogs")? {
          let token = self.get_attribute_source().clone_attributes()?;
          self.token_queue.push_back(token);
          let end_offset = self.get_attribute_source().end_offset()?;
          self.add_synonym("dog", 1, end_offset)?;
        }
      } else {
        self.end_of_input = true;
      }
      first_saved_token.copy_to(self.get_attribute_source_mut())?;
    }
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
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

impl<T: TokenStream<Attrs = Attributes>> Closeable for MockSynonymFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenFilter for MockSynonymFilter<T> {}
