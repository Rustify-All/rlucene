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
/// Reads Unicode scalar values from a borrowed UTF-8 query and tracks
/// absolute UTF-16 offsets for `OffsetAttribute`. Both line numbers stay at 1.
///
/// The entire query stays available throughout lookahead. Byte offsets into
/// this slice identify the complete token image even for long tokens. The
/// stream needs no buffer refills and owns no reader to close.
pub(crate) struct FastCharStream<'a> {
  // Source of characters.
  input: &'a str,
  // Byte offset of the next character to read.
  byte_position: usize,
  // The column counts UTF-16 code units.
  column: usize,
  // Offset of the current token in the input buffer.
  token_start: usize,
  token_start_column: usize,
}

impl<'a> FastCharStream<'a> {
  /// Creates a stream over the supplied query text.
  pub(crate) fn new(input: &'a str) -> Self {
    Self {
      input,
      byte_position: 0,
      column: 0,
      token_start: 0,
      token_start_column: 0,
    }
  }

  /// Reads the next character, returning `None` at end of input.
  /// Repeated reads past the end require no allocation (SOLR-11314).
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

  /// Marks the next token's start and returns its first character. Keep
  /// all characters available until the next call so the lexer can back up.
  pub(crate) fn begin_token(&mut self) -> Option<char> {
    self.token_start = self.byte_position;
    self.token_start_column = self.column;
    self.read_char()
  }

  /// Backs up by `amount` Unicode scalar values. When lookahead fails to
  /// match a longer token, the lexer must be able to read the unused
  /// characters again as the beginning of the next token.
  pub(crate) fn backup(&mut self, amount: usize) {
    for _ in 0..amount {
      let Some(previous) = self.input[..self.byte_position].chars().next_back() else {
        break;
      };
      self.byte_position -= previous.len_utf8();
      self.column -= previous.len_utf16();
    }
  }

  /// Borrows the token text from the last marked start up to the current
  /// position without copying it.
  pub(crate) fn get_image(&self) -> &'a str {
    self
      .input
      .get(self.token_start..self.byte_position)
      .unwrap_or_default()
  }

  /// Returns the UTF-16 offset just past the last character of the current token.
  pub(crate) fn get_end_column(&self) -> usize {
    self.column
  }

  /// Returns the line of the token's last character, always 1.
  pub(crate) fn get_end_line(&self) -> usize {
    1
  }

  /// Returns the UTF-16 offset of the current token's first character.
  pub(crate) fn get_begin_column(&self) -> usize {
    self.token_start_column
  }

  /// Returns the line of the token's first character, always 1.
  pub(crate) fn get_begin_line(&self) -> usize {
    1
  }
}
