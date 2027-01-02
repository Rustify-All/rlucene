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
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::collections::VecDeque;

pub const MAX_GRAPH_STACK_SIZE: usize = 1000;
pub const MAX_TOKEN_CACHE_SIZE: usize = 100;

/// Shared traversal for token filters that take different routes through an
/// input graph. Advance the base, visit tokens on a route, then ask for the
/// next route from that base. Indices into the token cache stay valid when
/// its backing vector grows.
pub struct GraphTokenFilter<T: TokenStream> {
  pub base: TokenFilterBase<T>,
  token_pool: VecDeque<usize>,
  tokens: Vec<Token<T::Attrs>>,
  current_graph: Vec<usize>,
  base_token: Option<usize>,
  graph_depth: usize,
  graph_pos: usize,
  trailing_positions: i32,
  final_offsets: i32,
  stack_size: usize,
  cache_size: usize,
}

impl<T: TokenStream> GraphTokenFilter<T> {
  pub fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::PositionIncrement, AttributeKey::Offset]);
    Self {
      base: TokenFilterBase::new(input),
      token_pool: VecDeque::new(),
      tokens: Vec::new(),
      current_graph: Vec::new(),
      base_token: None,
      graph_depth: 0,
      graph_pos: 0,
      trailing_positions: -1,
      final_offsets: -1,
      stack_size: 0,
      cache_size: 0,
    }
  }
  /// Move the root to the next token in the wrapped stream.
  pub fn increment_base_token(&mut self) -> Result<bool> {
    self.stack_size = 0;
    self.graph_depth = 0;
    self.graph_pos = 0;
    let old_base = self.base_token;
    self.base_token = self.next_token_in_stream(self.base_token)?;
    let Some(base) = self.base_token else {
      return Ok(false);
    };
    self.current_graph.clear();
    self.current_graph.push(base);
    self.tokens[base]
      .att_source
      .copy_attributes_to(self.base.get_attribute_source_mut())?;
    self.recycle_token(old_base);
    Ok(true)
  }
  /// Advance on the current route through the graph.
  pub fn increment_graph_token(&mut self) -> Result<bool> {
    if self.graph_pos < self.graph_depth {
      self.graph_pos += 1;
      let token = self.current_graph[self.graph_pos];
      self.tokens[token]
        .att_source
        .copy_attributes_to(self.base.get_attribute_source_mut())?;
      return Ok(true);
    }
    let last = *self
      .current_graph
      .get(self.graph_depth)
      .ok_or_else(|| LuceneError::illegal_state("no base token"))?;
    let Some(token) = self.next_token_in_graph(last)? else {
      return Ok(false);
    };
    self.graph_depth += 1;
    self.graph_pos += 1;
    self.current_graph.push(token);
    self.tokens[token]
      .att_source
      .copy_attributes_to(self.base.get_attribute_source_mut())?;
    Ok(true)
  }
  /// Return to the root and choose the next route, if one exists.
  pub fn increment_graph(&mut self) -> Result<bool> {
    if self.base_token.is_none() {
      return Ok(false);
    }
    self.graph_pos = 0;
    for i in (1..=self.graph_depth).rev() {
      if !self.last_in_stack(self.current_graph[i])? {
        self.current_graph[i] = self
          .next_token_in_stream(Some(self.current_graph[i]))?
          .ok_or_else(|| LuceneError::illegal_state("missing stacked token"))?;
        // Preserve lookahead on the old suffix. Its slots are no longer part
        // of the route once the depth moves back to i.
        for j in i + 1..self.graph_depth {
          self.next_token_in_graph(self.current_graph[j])?;
        }
        let stack_size = self.stack_size;
        self.stack_size += 1;
        if stack_size > MAX_GRAPH_STACK_SIZE {
          return Err(LuceneError::illegal_state(format!(
            "Too many graph paths (> {MAX_GRAPH_STACK_SIZE})"
          )));
        }
        self.tokens[self.current_graph[0]]
          .att_source
          .copy_attributes_to(self.base.get_attribute_source_mut())?;
        self.graph_depth = i;
        self.current_graph.truncate(i + 1);
        return Ok(true);
      }
    }
    Ok(false)
  }
  /// Number of trailing positions once the current route is exhausted.
  pub fn get_trailing_positions(&self) -> i32 {
    self.trailing_positions
  }
  pub fn end(&mut self) -> Result<()> {
    if self.trailing_positions == -1 {
      self.base.input.end()?;
      let att = self.base.get_attribute_source();
      self.trailing_positions = att.get_position_increment()?;
      self.final_offsets = att.end_offset()?;
    } else {
      let att = self.base.get_attribute_source_mut();
      att.end_attributes();
      att.set_position_increment(self.trailing_positions)?;
      att.set_offset(self.final_offsets, self.final_offsets)?;
    }
    Ok(())
  }
  pub fn reset(&mut self) -> Result<()> {
    self.base.input.reset()?;
    // New attributes may have been added between resets. Do not reuse
    // token snapshots from a previous run.
    self.token_pool.clear();
    self.tokens.clear();
    self.current_graph.clear();
    self.cache_size = 0;
    self.graph_depth = 0;
    self.trailing_positions = -1;
    self.final_offsets = -1;
    self.base_token = None;
    Ok(())
  }
  pub fn cached_token_count(&self) -> usize {
    self.cache_size
  }
  fn new_token(&mut self) -> Result<usize> {
    let att = self.base.get_attribute_source();
    if let Some(index) = self.token_pool.pop_front() {
      self.tokens[index].reset(att)?;
      return Ok(index);
    }
    self.cache_size += 1;
    if self.cache_size > MAX_TOKEN_CACHE_SIZE {
      return Err(LuceneError::illegal_state(format!(
        "Too many cached tokens (> {MAX_TOKEN_CACHE_SIZE})"
      )));
    }
    let index = self.tokens.len();
    self.tokens.push(Token::new(att.clone_attributes()?));
    Ok(index)
  }
  fn recycle_token(&mut self, token: Option<usize>) {
    if let Some(index) = token {
      self.tokens[index].next_token = None;
      self.token_pool.push_back(index);
    }
  }
  fn next_token_in_graph(&mut self, mut token: usize) -> Result<Option<usize>> {
    let mut remaining = self.tokens[token].length()?;
    loop {
      let Some(next) = self.next_token_in_stream(Some(token))? else {
        return Ok(None);
      };
      token = next;
      remaining -= self.tokens[token].pos_inc()?;
      if remaining <= 0 {
        return Ok(Some(token));
      }
    }
  }
  // Check whether the next token is at the same position.
  fn last_in_stack(&mut self, token: usize) -> Result<bool> {
    let next = self.next_token_in_stream(Some(token))?;
    let Some(i) = next else {
      return Ok(true);
    };
    Ok(self.tokens[i].pos_inc()? != 0)
  }
  fn next_token_in_stream(&mut self, token: Option<usize>) -> Result<Option<usize>> {
    if let Some(index) = token
      && let Some(next) = self.tokens[index].next_token
    {
      return Ok(Some(next));
    }
    if self.trailing_positions != -1 {
      return Ok(None);
    }
    if !self.base.input.increment_token()? {
      self.base.input.end()?;
      let att = self.base.get_attribute_source();
      self.trailing_positions = att.get_position_increment()?;
      self.final_offsets = att.end_offset()?;
      return Ok(None);
    }
    let next = self.new_token()?;
    if let Some(index) = token {
      self.tokens[index].next_token = Some(next);
    }
    Ok(Some(next))
  }
}

struct Token<A> {
  att_source: A,
  has_length_att: bool,
  next_token: Option<usize>,
}
impl<A: TokenStreamAttributes> Token<A> {
  fn new(att_source: A) -> Self {
    let has_length_att = att_source.has_attribute(AttributeKey::PositionLength);
    Self {
      att_source,
      has_length_att,
      next_token: None,
    }
  }
  fn pos_inc(&self) -> Result<i32> {
    self.att_source.get_position_increment()
  }
  fn length(&self) -> Result<i32> {
    if !self.has_length_att {
      return Ok(1);
    }
    self.att_source.get_position_length()
  }
  fn reset(&mut self, att_source: &A) -> Result<()> {
    att_source.copy_attributes_to(&mut self.att_source)?;
    self.next_token = None;
    Ok(())
  }
}
