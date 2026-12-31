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
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// A cursor over a borrowed range of UTF-16 code units. Public indices
/// are relative to the beginning of the range, including for nonzero starts.
#[derive(Clone, Default)]
pub struct CharArrayIterator<'a> {
  array: &'a [u16],
  start: usize,
  index: usize,
  limit: usize,
}

impl<'a> CharArrayIterator<'a> {
  /// End marker used by CharacterIterator.
  pub const DONE: u16 = 0xffff;

  pub fn get_text(&self) -> &'a [u16] {
    self.array
  }
  pub fn get_start(&self) -> usize {
    self.start
  }
  pub fn get_length(&self) -> usize {
    self.limit - self.start
  }

  /// The selected part of the original array, for slice-based segmenters.
  pub fn text(&self) -> &'a [u16] {
    &self.array[self.start..self.limit]
  }

  /// Selects `length` UTF-16 units from `start` and resets the cursor to the start of that range.
  pub fn set_text(&mut self, array: &'a [u16], start: usize, length: usize) {
    self.array = array;
    self.start = start;
    self.index = start;
    self.limit = start + length;
  }

  pub fn current(&self) -> u16 {
    if self.index == self.limit {
      Self::DONE
    } else {
      self.array[self.index]
    }
  }

  pub fn first(&mut self) -> u16 {
    self.index = self.start;
    self.current()
  }
  pub fn get_begin_index(&self) -> usize {
    0
  }
  pub fn get_end_index(&self) -> usize {
    self.get_length()
  }
  pub fn get_index(&self) -> usize {
    self.index - self.start
  }

  pub fn last(&mut self) -> u16 {
    self.index = if self.limit == self.start {
      self.limit
    } else {
      self.limit - 1
    };
    self.current()
  }

  /// Advances before returning the next unit, and stays at the end on exhaustion.
  #[expect(
    clippy::should_implement_trait,
    reason = "CharacterIterator advances from the current unit and returns DONE at the limit"
  )]
  pub fn next(&mut self) -> u16 {
    if self.index < self.limit {
      self.index += 1;
    }
    self.current()
  }
  pub fn previous(&mut self) -> u16 {
    if self.index == self.start {
      return Self::DONE;
    }
    self.index -= 1;
    self.current()
  }
  pub fn set_index(&mut self, position: i32) -> Result<u16> {
    if position < 0 || position as usize > self.get_end_index() {
      return Err(LuceneError::illegal_argument(format!(
        "Illegal Position: {position}"
      )));
    }
    self.index = self.start + position as usize;
    Ok(self.current())
  }

  /// Creates a cursor for sentence segmentation. Surrogate units pass through unchanged.
  pub fn new_sentence_instance() -> Self {
    Self::default()
  }
  /// Creates a cursor for word segmentation, preserving the original UTF-16 units.
  pub fn new_word_instance() -> Self {
    Self::default()
  }
}
