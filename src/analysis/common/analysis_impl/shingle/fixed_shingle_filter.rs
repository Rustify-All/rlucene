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
use crate::core::analysis::graph_token_filter::GraphTokenFilter;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::TokenFilter;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use smallvec::SmallVec;

const MAX_SHINGLE_SIZE: i32 = 4;

/// Emits only shingles of the requested size. Stacked input tokens create
/// alternative shingles, and holes are filled using the configured filler.
pub struct FixedShingleFilter<T: TokenStream> {
  pub(in super::super) graph: GraphTokenFilter<T>,
  shingle_size: i32,
  token_separator: SmallVec<char, 1>,
  filler_token: SmallVec<char, 1>,
  buffer: Vec<char>,
}
impl<T: TokenStream> FixedShingleFilter<T> {
  pub fn new(input: T, shingle_size: i32) -> Result<Self> {
    Self::with_options(input, shingle_size, " ", "_")
  }
  pub fn with_options(
    input: T,
    shingle_size: i32,
    token_separator: &str,
    filler_token: &str,
  ) -> Result<Self> {
    let graph = GraphTokenFilter::new(input);
    check_shingle_size(shingle_size)?;
    Ok(Self::with_validated_options(
      graph,
      shingle_size,
      token_separator.chars().collect(),
      filler_token.chars().collect(),
    ))
  }
  pub(super) fn with_validated_options(
    mut graph: GraphTokenFilter<T>,
    shingle_size: i32,
    token_separator: SmallVec<char, 1>,
    filler_token: SmallVec<char, 1>,
  ) -> Self {
    graph
      .base
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::PositionIncrement,
        AttributeKey::Offset,
        AttributeKey::CharTerm,
        AttributeKey::Type,
      ]);
    Self {
      graph,
      shingle_size,
      token_separator,
      filler_token,
      buffer: Vec::new(),
    }
  }
}
pub(super) fn check_shingle_size(size: i32) -> Result<()> {
  if size <= 1 || size > MAX_SHINGLE_SIZE {
    return Err(LuceneError::illegal_argument(format!(
      "Shingle size must be between 2 and {MAX_SHINGLE_SIZE}, got {size}"
    )));
  }
  Ok(())
}
impl<T: TokenStream> TokenStream for FixedShingleFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    let (mut shingle_pos_inc, mut start_offset, mut end_offset);
    'outer: loop {
      if !self.graph.increment_graph()? {
        if !self.graph.increment_base_token()? {
          return Ok(false);
        }
        shingle_pos_inc = self
          .graph
          .base
          .get_attribute_source()
          .get_position_increment()?;
      } else {
        shingle_pos_inc = 0;
      }
      let att = self.graph.base.get_attribute_source();
      start_offset = att.start_offset()?;
      end_offset = att.end_offset()?;
      self.buffer.clear();
      let (len, term) = att.char_term_buffer()?;
      self.buffer.extend_from_slice(&term[..len]);
      let mut i = 1;
      while i < self.shingle_size {
        if !self.graph.increment_graph_token()? {
          let trailing_positions = self.graph.get_trailing_positions();
          if i.wrapping_add(trailing_positions) < self.shingle_size {
            continue 'outer;
          }
          while i < self.shingle_size {
            self.buffer.extend_from_slice(&self.token_separator);
            self.buffer.extend_from_slice(&self.filler_token);
            i += 1;
          }
          break;
        }
        let att = self.graph.base.get_attribute_source();
        let mut pos_inc = att.get_position_increment()?;
        if pos_inc > 1 {
          if pos_inc > self.shingle_size - i {
            while i < self.shingle_size {
              self.buffer.extend_from_slice(&self.token_separator);
              self.buffer.extend_from_slice(&self.filler_token);
              i += 1;
            }
            break;
          }
          while pos_inc > 1 {
            self.buffer.extend_from_slice(&self.token_separator);
            self.buffer.extend_from_slice(&self.filler_token);
            pos_inc -= 1;
            i += 1;
          }
        }
        self.buffer.extend_from_slice(&self.token_separator);
        let (len, term) = att.char_term_buffer()?;
        self.buffer.extend_from_slice(&term[..len]);
        end_offset = att.end_offset()?;
        i += 1;
      }
      break;
    }
    let att = self.graph.base.get_attribute_source_mut();
    att.clear_attributes()?;
    att.set_offset(start_offset, end_offset)?;
    att.set_position_increment(shingle_pos_inc)?;
    att.copy_buffer(&self.buffer, 0, self.buffer.len())?;
    att.set_type("shingle")?;
    Ok(true)
  }
  fn end(&mut self) -> Result<()> {
    self.graph.end()
  }
  fn reset(&mut self) -> Result<()> {
    self.graph.reset()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.graph.base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.graph.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.graph.base.get_attribute_source_mut()
  }
}
impl<T: TokenStream> TokenFilter for FixedShingleFilter<T> {}
impl<T: TokenStream> Closeable for FixedShingleFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.graph.base.close()
  }
}
