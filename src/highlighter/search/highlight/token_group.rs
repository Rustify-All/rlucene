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
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::error::lucene_error::Result;

const MAX_NUM_TOKENS_PER_GROUP: usize = 50;

/// One or several overlapping tokens, their scores and their range in the original text.
pub struct TokenGroup {
  scores: [f32; MAX_NUM_TOKENS_PER_GROUP],
  num_tokens: usize,
  start_offset: i32,
  end_offset: i32,
  tot: f32,
  match_start_offset: i32,
  match_end_offset: i32,
}

impl TokenGroup {
  pub fn new<TS: TokenStream + ?Sized>(token_stream: &mut TS) -> Self {
    let attributes = token_stream.get_attribute_source_mut();
    attributes.ensure_packed_token_attributes(&[AttributeKey::Offset]);
    attributes.ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      scores: [0.0; MAX_NUM_TOKENS_PER_GROUP],
      num_tokens: 0,
      start_offset: 0,
      end_offset: 0,
      tot: 0.0,
      match_start_offset: 0,
      match_end_offset: 0,
    }
  }

  pub(super) fn add_token<A: AttributeSource + ?Sized>(
    &mut self,
    score: f32,
    offset_att: &A,
  ) -> Result<()> {
    if self.num_tokens < MAX_NUM_TOKENS_PER_GROUP {
      let term_start_offset = offset_att.start_offset()?;
      let term_end_offset = offset_att.end_offset()?;
      if self.num_tokens == 0 {
        self.match_start_offset = term_start_offset;
        self.start_offset = self.match_start_offset;
        self.match_end_offset = term_end_offset;
        self.end_offset = self.match_end_offset;
        self.tot += score;
      } else {
        self.start_offset = self.start_offset.min(term_start_offset);
        self.end_offset = self.end_offset.max(term_end_offset);
        if score > 0.0 {
          if self.tot == 0.0 {
            self.match_start_offset = term_start_offset;
            self.match_end_offset = term_end_offset;
          } else {
            self.match_start_offset = self.match_start_offset.min(term_start_offset);
            self.match_end_offset = self.match_end_offset.max(term_end_offset);
          }
          self.tot += score;
        }
      }

      self.scores[self.num_tokens] = score;
      self.num_tokens += 1;
    }
    Ok(())
  }

  pub(super) fn is_distinct<A: AttributeSource + ?Sized>(&self, offset_att: &A) -> Result<bool> {
    Ok(offset_att.start_offset()? >= self.end_offset)
  }

  pub(super) fn clear(&mut self) {
    self.num_tokens = 0;
    self.tot = 0.0;
  }

  /// Returns the score of the token at `index`, which must be in `0..self.get_num_tokens()`.
  pub fn get_score(&self, index: usize) -> f32 {
    self.scores[index]
  }

  /// The earliest start offset in the original text of a matching token (score > 0) in this group,
  /// or the earliest offset of any token in the group if none match.
  pub fn get_start_offset(&self) -> i32 {
    self.match_start_offset
  }

  /// The latest end offset in the original text of a matching token (score > 0) in this group,
  /// or the first token's end offset if none match.
  pub fn get_end_offset(&self) -> i32 {
    self.match_end_offset
  }

  /// Returns the number of tokens in this group.
  pub fn get_num_tokens(&self) -> usize {
    self.num_tokens
  }

  /// Returns the sum of the token scores.
  pub fn get_total_score(&self) -> f32 {
    self.tot
  }
}
