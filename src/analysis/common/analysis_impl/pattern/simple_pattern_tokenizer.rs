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
use crate::core::analysis::token_stream::{TokenStream, default_attribute};
use crate::core::analysis::tokenizer::{Tokenizer, TokenizerBase};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::automation::automaton::Automaton;
use crate::core::util::automation::character_run_automaton::CharacterRunAutomaton;
use crate::core::util::automation::operations::Operations;
use crate::core::util::automation::reg_exp::RegExp;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::sync::Arc;

/// Uses Lucene’s more restricted `RegExp` syntax or a prebuilt deterministic automaton. The
/// expression describes tokens. At each possible start the longest nonempty match becomes the
/// next token.
pub struct SimplePatternTokenizer {
  base: TokenizerBase,
  run_dfa: Arc<CharacterRunAutomaton>,
  input: PatternInput,
}

impl SimplePatternTokenizer {
  /// Compiles a token expression that must already yield a deterministic automaton.
  pub fn new(regexp: &str) -> Result<Self> {
    Self::with_att(
      default_attribute()?,
      regexp,
      Operations::DEFAULT_DETERMINIZE_WORK_LIMIT,
    )
  }

  /// Uses a deterministic automaton with default token attributes.
  pub fn from_automaton(dfa: Automaton) -> Result<Self> {
    Self::with_att_and_automaton(default_attribute()?, dfa)
  }

  /// Uses the supplied attributes. This constructor checks determinism without applying the work
  /// limit. Use the factory to determinize a nondeterministic expression.
  pub fn with_att(att: Attributes, regexp: &str, _determinize_work_limit: usize) -> Result<Self> {
    // The string constructor also requires a deterministic automaton. The
    // factory performs determinization before it creates the tokenizer.
    Self::with_att_and_automaton(att, RegExp::from_string(regexp)?.to_automaton()?)
  }

  /// Uses the supplied attributes and rejects nondeterministic automata.
  pub fn with_att_and_automaton(att: Attributes, dfa: Automaton) -> Result<Self> {
    // Determinization can be expensive. Require it up front for supplied automata.
    if !dfa.is_deterministic() {
      return Err(LuceneError::illegal_argument(
        "please determinize the incoming automaton first",
      ));
    }
    Ok(Self::with_dfa(
      att,
      Arc::new(CharacterRunAutomaton::new(dfa)?),
    ))
  }

  pub(super) fn with_dfa(mut att: Attributes, run_dfa: Arc<CharacterRunAutomaton>) -> Self {
    att.ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::Offset]);
    Self {
      base: TokenizerBase::new(att),
      run_dfa,
      input: PatternInput::new(),
    }
  }
}

impl TokenStream for SimplePatternTokenizer {
  type Attrs = Attributes;
  fn increment_token(&mut self) -> Result<bool> {
    self.base.get_attribute_source_mut().clear_attributes()?;
    self.input.token_upto = 0;
    loop {
      let offset_start = self.input.offset;
      let mut ch = self.input.next_code_point(&mut self.base)?;
      if ch == -1 {
        return Ok(false);
      }
      let mut state = self.run_dfa.base.step(0, ch);
      if state != -1 {
        let first_end = self.input.offset;
        let mut last_accept = None;
        loop {
          // Record the last accept but keep looking for a longer match.
          if self.run_dfa.base.is_accept(state)? {
            last_accept = Some((self.input.token_upto, self.input.offset));
          }
          ch = self.input.next_code_point(&mut self.base)?;
          if ch == -1 {
            break;
          }
          state = self.run_dfa.base.step(state, ch);
          if state == -1 {
            break;
          }
        }
        if let Some((length, end)) = last_accept {
          // Return lookahead beyond the longest match before exposing the term.
          let extra = self.input.token_upto - length;
          if extra != 0 {
            self
              .input
              .push_back(self.base.get_attribute_source(), extra, end)?;
          }
          let att = &mut self.base.token_stream_base.att;
          att.set_length(length)?;
          att.set_offset(
            self.base.input.correct_offset(offset_start),
            self.base.input.correct_offset(end),
          )?;
          return Ok(true);
        } else if ch == -1 {
          return Ok(false);
        } else {
          // False alarm. Retry from the next code point.
          self.input.push_back(
            self.base.get_attribute_source(),
            self.input.token_upto - 1,
            first_end,
          )?;
          self.input.token_upto = 0;
        }
      } else {
        self.input.token_upto = 0;
      }
    }
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()?;
    let offset = self.correct_offset(self.input.end_offset());
    self
      .base
      .get_attribute_source_mut()
      .set_offset(offset, offset)
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.input.reset();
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

impl Tokenizer for SimplePatternTokenizer {
  fn get_tokenizer_base_mut(&mut self) -> &mut TokenizerBase {
    &mut self.base
  }

  fn get_tokenizer_base(&self) -> &TokenizerBase {
    &self.base
  }
}

impl Closeable for SimplePatternTokenizer {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

// Both SimplePattern tokenizers read code points while reporting UTF-16
// offsets. Keep lookahead in the term buffer and copy only across refills.
pub(super) struct PatternInput {
  pending: Vec<char>,
  pending_upto: usize,
  pub(super) offset: i32,
  pub(super) token_upto: usize,
  buffer: Box<[char; 1024]>,
  buffer_limit: i32,
  buffer_next_read: usize,
}

impl PatternInput {
  pub(super) fn new() -> Self {
    Self {
      pending: Vec::new(),
      pending_upto: 0,
      offset: 0,
      token_upto: 0,
      buffer: Box::new(['\0'; 1024]),
      buffer_limit: 0,
      buffer_next_read: 0,
    }
  }

  pub(super) fn end_offset(&self) -> i32 {
    self.offset
      + self.pending[self.pending_upto..]
        .iter()
        .map(|ch| ch.len_utf16() as i32)
        .sum::<i32>()
  }

  pub(super) fn reset(&mut self) {
    self.offset = 0;
    self.pending.clear();
    self.pending_upto = 0;
    self.token_upto = 0;
    self.buffer_limit = 0;
    self.buffer_next_read = 0;
  }

  // Rewind by a count of scalar values and restore the corresponding UTF-16 offset.
  pub(super) fn push_back(&mut self, att: &Attributes, count: usize, offset: i32) -> Result<()> {
    if self.pending.is_empty() {
      // Usually the lookahead still fits in the current input buffer.
      if self.buffer_limit != -1 && self.buffer_next_read >= count {
        self.buffer_next_read -= count;
      } else {
        // Lookahead crossed a refill. Save the tail of the term buffer for replay.
        self
          .pending
          .extend_from_slice(&att.buffer()?[self.token_upto - count..self.token_upto]);
      }
    } else {
      // These characters are still in the pending buffer.
      self.pending_upto -= count;
    }
    self.token_upto -= count;
    self.offset = offset;
    Ok(())
  }

  fn append_to_token(&mut self, att: &mut Attributes, ch: char) -> Result<()> {
    att.resize_buffer(self.token_upto + 1)?[self.token_upto] = ch;
    self.token_upto += 1;
    Ok(())
  }

  pub(super) fn next_code_point(&mut self, base: &mut TokenizerBase) -> Result<i32> {
    let ch = if self.pending_upto < self.pending.len() {
      let ch = self.pending[self.pending_upto];
      self.pending_upto += 1;
      if self.pending_upto == self.pending.len() {
        // The pending characters are exhausted. Resume reading the main buffer.
        self.pending.clear();
        self.pending_upto = 0;
      }
      ch
    } else {
      if self.buffer_limit < 0 {
        return Ok(-1);
      }
      if self.buffer_next_read == self.buffer_limit as usize {
        self.buffer_limit = base.input.read_buf(self.buffer.as_mut())?;
        if self.buffer_limit < 0 {
          return Ok(-1);
        }
        if self.buffer_limit == 0 {
          return Err(LuceneError::illegal_state("Reader returned no characters"));
        }
        self.buffer_next_read = 0;
      }
      let ch = self.buffer[self.buffer_next_read];
      self.buffer_next_read += 1;
      ch
    };
    self.offset += ch.len_utf16() as i32;
    self.append_to_token(base.get_attribute_source_mut(), ch)?;
    Ok(ch as i32)
  }
}

pub(super) fn compile_dfa(regexp: &str, limit: usize) -> Result<Automaton> {
  let automaton = RegExp::from_string(regexp)?.to_automaton()?;
  if automaton.is_deterministic() {
    return Ok(automaton);
  }
  Ok(Operations::determinize(&automaton, limit)?.into_owned())
}
