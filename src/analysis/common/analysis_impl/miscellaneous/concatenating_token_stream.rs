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

use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::io_utils::IOUtils;

/// Concatenates input streams as though their texts followed one another.
/// All inputs must use compatible attribute implementations.
pub struct ConcatenatingTokenStream<T> {
  sources: Vec<T>,
  attributes: Attributes,
  current_source: usize,
  offset_increment: i32,
  initial_position_increment: i32,
}
impl<T: TokenStream<Attrs = Attributes>> ConcatenatingTokenStream<T> {
  /// Supply streams of a single concrete type or boxed streams for mixed inputs.
  pub fn new(mut sources: Vec<T>) -> Result<Self> {
    let mut attributes = Self::combine_sources(&sources)?;
    let required = [AttributeKey::Offset, AttributeKey::PositionIncrement];
    attributes.ensure_packed_token_attributes(&required);
    for source in &mut sources {
      source
        .get_attribute_source_mut()
        .ensure_packed_token_attributes(&required);
    }
    Ok(Self {
      sources,
      attributes,
      current_source: 0,
      offset_increment: 0,
      initial_position_increment: 1,
    })
  }
  fn combine_sources(sources: &[T]) -> Result<Attributes> {
    let (first, rest) = sources
      .split_first()
      .ok_or_else(|| LuceneError::illegal_argument("At least one TokenStream is required"))?;
    let mut base = first.get_attribute_source().clone_attributes()?;
    for source in rest {
      let att = source.get_attribute_source();
      // Check that each source can copy its state before consuming any input.
      let result = base
        .add_missing_attributes_from(att)
        .and_then(|()| att.copy_to(&mut base));
      if let Err(e) = result {
        if matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)) {
          return Err(LuceneError::illegal_argument(
            "Attempted to concatenate TokenStreams with different attribute types",
          ));
        }
        return Err(e);
      }
    }
    Ok(base)
  }
  /// Access the original sources to install new readers before reuse.
  pub fn sources_mut(&mut self) -> &mut [T] {
    &mut self.sources
  }
}
impl<T: TokenStream<Attrs = Attributes>> TokenStream for ConcatenatingTokenStream<T> {
  type Attrs = Attributes;
  fn increment_token(&mut self) -> Result<bool> {
    let mut new_source = false;
    while !self.sources[self.current_source].increment_token()? {
      if self.current_source >= self.sources.len() - 1 {
        return Ok(false);
      }
      let source = &mut self.sources[self.current_source];
      source.end()?;
      let att = source.get_attribute_source();
      self.initial_position_increment = att.get_position_increment()?;
      self.offset_increment = self.offset_increment.wrapping_add(att.end_offset()?);
      self.current_source += 1;
      new_source = true;
    }
    self.attributes.clear_attributes()?;
    self.sources[self.current_source]
      .get_attribute_source()
      .copy_to(&mut self.attributes)?;
    self.attributes.set_offset(
      self
        .attributes
        .start_offset()?
        .wrapping_add(self.offset_increment),
      self
        .attributes
        .end_offset()?
        .wrapping_add(self.offset_increment),
    )?;
    if new_source {
      let pos_inc = self.attributes.get_position_increment()?;
      self
        .attributes
        .set_position_increment(pos_inc.wrapping_add(self.initial_position_increment))?;
    }
    Ok(true)
  }
  fn end(&mut self) -> Result<()> {
    let source = &mut self.sources[self.current_source];
    source.end()?;
    let att = source.get_attribute_source();
    let final_offset = att.end_offset()?.wrapping_add(self.offset_increment);
    let final_pos_inc = att.get_position_increment()?;
    self.default_end()?;
    self.attributes.set_offset(final_offset, final_offset)?;
    self.attributes.set_position_increment(final_pos_inc)
  }
  fn reset(&mut self) -> Result<()> {
    for source in &mut self.sources {
      source.reset()?;
    }
    self.default_reset()?;
    self.current_source = 0;
    self.offset_increment = 0;
    Ok(())
  }
  fn get_attribute_source(&self) -> &Attributes {
    &self.attributes
  }
  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    &mut self.attributes
  }
}
impl<T: Closeable> Closeable for ConcatenatingTokenStream<T> {
  fn close(&mut self) -> Result<()> {
    IOUtils::close_with(&mut self.sources, Closeable::close)
  }
}
