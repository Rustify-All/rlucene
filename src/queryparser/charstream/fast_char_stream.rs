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
/// Reads Unicode scalar values from a borrowed UTF-8 query.
pub(crate) struct FastCharStream<'a> {
  input: &'a str,
  byte_position: usize,
  // The Java-compatible column counts UTF-16 code units.
  column: usize,
  token_start: usize,
  token_start_column: usize,
}

impl<'a> FastCharStream<'a> {
  pub(crate) fn new(input: &'a str) -> Self {
    Self {
      input,
      byte_position: 0,
      column: 0,
      token_start: 0,
      token_start_column: 0,
    }
  }

  pub(crate) fn read_char(&mut self) -> Option<char> {
    let byte = *self.input.as_bytes().get(self.byte_position)?;
    if byte.is_ascii() {
      self.byte_position += 1;
      self.column += 1;
      return Some(char::from(byte));
    }

    let ch = self.input[self.byte_position..].chars().next()?;
    self.byte_position += ch.len_utf8();
    self.column += ch.len_utf16();
    Some(ch)
  }

  pub(crate) fn begin_token(&mut self) -> Option<char> {
    self.token_start = self.byte_position;
    self.token_start_column = self.column;
    self.read_char()
  }

  /// Backs up by a number of Unicode scalar values.
  pub(crate) fn backup(&mut self, amount: usize) {
    for _ in 0..amount {
      let Some(previous) = self.input[..self.byte_position].chars().next_back() else {
        break;
      };
      self.byte_position -= previous.len_utf8();
      self.column -= previous.len_utf16();
    }
  }

  /// Returns the current token as a borrowed slice.
  pub(crate) fn get_image(&self) -> &'a str {
    self
      .input
      .get(self.token_start..self.byte_position)
      .unwrap_or_default()
  }

  pub(crate) fn get_end_column(&self) -> usize {
    self.column
  }

  pub(crate) fn get_end_line(&self) -> usize {
    1
  }

  pub(crate) fn get_begin_column(&self) -> usize {
    self.token_start_column
  }

  pub(crate) fn get_begin_line(&self) -> usize {
    1
  }
}
