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
use super::simple_pattern_tokenizer::{PatternInput, compile_dfa};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_stream::{TokenStream, default_attribute};
use crate::core::analysis::tokenizer::{Tokenizer, TokenizerBase};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::automation::automaton::Automaton;
use crate::core::util::automation::character_run_automaton::CharacterRunAutomaton;
use crate::core::util::automation::operations::Operations;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::sync::Arc;

/// Uses Lucene’s more restricted `RegExp` syntax or a prebuilt deterministic automaton. At each
/// start, the longest nonempty match is a separator. Leading and adjacent separators never
/// produce empty tokens.
pub struct SimplePatternSplitTokenizer {
  base: TokenizerBase,
  run_dfa: Arc<CharacterRunAutomaton>,
  input: PatternInput,
}

impl SimplePatternSplitTokenizer {
  /// Compiles a separator expression with the default determinization work limit.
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

  /// Compiles the expression with the given work limit and uses the supplied token attributes.
  pub fn with_att(att: Attributes, regexp: &str, determinize_work_limit: usize) -> Result<Self> {
    Self::with_att_and_automaton(att, compile_dfa(regexp, determinize_work_limit)?)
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

  fn fill_token(&mut self, start: i32, end: i32) -> Result<()> {
    let att = &mut self.base.token_stream_base.att;
    att.set_length(self.input.token_upto)?;
    att.set_offset(
      self.base.input.correct_offset(start),
      self.base.input.correct_offset(end),
    )
  }
}

impl TokenStream for SimplePatternSplitTokenizer {
  type Attrs = Attributes;
  fn increment_token(&mut self) -> Result<bool> {
    let mut offset_start = self.input.offset;
    self.base.get_attribute_source_mut().clear_attributes()?;
    self.input.token_upto = 0;
    loop {
      let sep_start = self.input.token_upto;
      let sep_offset = self.input.offset;
      let mut ch = self.input.next_code_point(&mut self.base)?;
      if ch == -1 {
        // At EOF the text accumulated since the last separator is the final token.
        if self.input.token_upto > 0 {
          self.fill_token(offset_start, self.input.offset)?;
          return Ok(true);
        }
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
          // Return any lookahead beyond the last accepted separator to the input.
          let extra = self.input.token_upto - length;
          if extra != 0 {
            self
              .input
              .push_back(self.base.get_attribute_source(), extra, end)?;
          }
          // Discard the separator from the token buffer, keeping the text before it.
          self.input.token_upto = sep_start;
          if self.input.token_upto > 0 {
            self.fill_token(offset_start, sep_offset)?;
            return Ok(true);
          }
          // A leading or adjacent separator advances the start of the next token.
          offset_start = self.input.offset;
        } else if ch == -1 {
          if self.input.token_upto > 0 {
            self.fill_token(offset_start, self.input.offset)?;
            return Ok(true);
          }
          return Ok(false);
        } else {
          // False alarm. Retry from the next code point.
          self.input.push_back(
            self.base.get_attribute_source(),
            self.input.token_upto - sep_start - 1,
            first_end,
          )?;
        }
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

impl Tokenizer for SimplePatternSplitTokenizer {
  fn get_tokenizer_base_mut(&mut self) -> &mut TokenizerBase {
    &mut self.base
  }

  fn get_tokenizer_base(&self) -> &TokenizerBase {
    &self.base
  }
}

impl Closeable for SimplePatternSplitTokenizer {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
