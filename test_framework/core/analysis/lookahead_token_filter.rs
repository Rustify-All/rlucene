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
use crate::core::analysis::token_filter::TokenFilterBase;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, State};
use crate::core::util::error::lucene_error::Result;
use crate::core::util::rolling_buffer::{Resettable, RollingBuffer};

/// Shared lookahead and position storage for filters that insert test tokens.
pub(crate) struct LookaheadTokenFilter<T> {
  pub(crate) base: TokenFilterBase<T>,
  pub(crate) input_pos: i32,
  pub(crate) output_pos: i32,
  pub(crate) end: bool,
  token_pending: bool,
  insert_pending: bool,
  pub(crate) positions: RollingBuffer<Position>,
}
pub(crate) struct Position {
  input_tokens: Vec<Option<State>>,
  next_read: usize,
  pub(crate) start_offset: i32,
  pub(crate) end_offset: i32,
}
impl Default for Position {
  fn default() -> Self {
    Self {
      input_tokens: Vec::new(),
      next_read: 0,
      start_offset: -1,
      end_offset: -1,
    }
  }
}
impl Resettable for Position {
  fn reset(&mut self) {
    self.input_tokens.clear();
    self.next_read = 0;
    self.start_offset = -1;
    self.end_offset = -1;
  }
}
impl Position {
  fn add(&mut self, state: Option<State>) {
    self.input_tokens.push(state);
  }
  fn next_state(&mut self) -> Option<&State> {
    debug_assert!(self.next_read < self.input_tokens.len());
    let index = self.next_read;
    self.next_read += 1;
    self.input_tokens[index].as_ref()
  }
}
impl<T: TokenStream> LookaheadTokenFilter<T> {
  pub(crate) fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::PositionIncrement,
        AttributeKey::PositionLength,
        AttributeKey::Offset,
      ]);
    Self {
      base: TokenFilterBase::new(input),
      input_pos: -1,
      output_pos: 0,
      end: false,
      token_pending: false,
      insert_pending: false,
      positions: RollingBuffer::new(),
    }
  }
  pub(crate) fn insert_token(&mut self) -> Result<()> {
    if self.token_pending {
      self
        .positions
        .get(self.input_pos)?
        .add(self.base.get_attribute_source().capture_state()?);
      self.token_pending = false;
    }
    debug_assert!(!self.insert_pending);
    self.insert_pending = true;
    Ok(())
  }
  pub(crate) fn peek_token(&mut self) -> Result<bool> {
    debug_assert!(!self.end);
    debug_assert!(self.input_pos == -1 || self.output_pos <= self.input_pos);
    if self.token_pending {
      self
        .positions
        .get(self.input_pos)?
        .add(self.base.get_attribute_source().capture_state()?);
      self.token_pending = false;
    }
    let got_token = self.base.input.increment_token()?;
    if got_token {
      let att = self.base.get_attribute_source();
      self.input_pos += att.get_position_increment()?;
      debug_assert!(self.input_pos >= 0);
      let end_pos = self.input_pos + att.get_position_length()?;
      let start_pos_data = self.positions.get(self.input_pos)?;
      let start_offset = att.start_offset()?;
      if start_pos_data.start_offset == -1 {
        start_pos_data.start_offset = start_offset;
      } else {
        debug_assert_eq!(start_pos_data.start_offset, start_offset);
      }
      let end_pos_data = self.positions.get(end_pos)?;
      let end_offset = att.end_offset()?;
      if end_pos_data.end_offset == -1 {
        end_pos_data.end_offset = end_offset;
      } else {
        debug_assert_eq!(end_pos_data.end_offset, end_offset);
      }
      self.token_pending = true;
    } else {
      self.end = true;
    }
    Ok(got_token)
  }
  pub(crate) fn next_token<F: FnMut(&mut Self) -> Result<()>>(
    &mut self,
    mut after_position: F,
  ) -> Result<bool> {
    loop {
      let pos_data = self.positions.get(self.output_pos)?;
      if pos_data.next_read < pos_data.input_tokens.len() {
        if self.token_pending {
          self
            .positions
            .get(self.input_pos)?
            .add(self.base.get_attribute_source().capture_state()?);
          self.token_pending = false;
        }
        self
          .base
          .get_attribute_source_mut()
          .restore_state(self.positions.get(self.output_pos)?.next_state())?;
        return Ok(true);
      }
      if self.input_pos == -1 || self.output_pos == self.input_pos {
        if self.token_pending {
          self.token_pending = false;
          return Ok(true);
        }
        if self.end || !self.peek_token()? {
          after_position(self)?;
          if self.insert_pending {
            debug_assert!(self.inserted_token_consistent()?);
            self.insert_pending = false;
            return Ok(true);
          }
          return Ok(false);
        }
      } else {
        if pos_data.start_offset != -1 {
          after_position(self)?;
          if self.insert_pending {
            debug_assert!(self.inserted_token_consistent()?);
            self.insert_pending = false;
            return Ok(true);
          }
        }
        self.output_pos += 1;
        self.positions.free_before(self.output_pos)?;
      }
    }
  }
  fn inserted_token_consistent(&mut self) -> Result<bool> {
    let att = self.base.get_attribute_source();
    let pos_len = att.get_position_length()?;
    let end_pos_data = self.positions.get(self.output_pos + pos_len)?;
    debug_assert_ne!(end_pos_data.end_offset, -1);
    debug_assert_eq!(att.end_offset()?, end_pos_data.end_offset);
    Ok(true)
  }
  pub(crate) fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.positions.reset();
    self.input_pos = -1;
    self.output_pos = 0;
    self.token_pending = false;
    self.end = false;
    Ok(())
  }
}
