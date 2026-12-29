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

use std::fmt::{self, Write};

use super::ParseException;
use super::query_parser_constants::BOOST;
use crate::core::util::error::lucene_error::LuceneError;

/// Numeric codes for the four reasons the token manager can report an error.
#[allow(
  non_camel_case_types,
  reason = "Matches the names of the JavaCC token manager error codes."
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum TokenMgrErrorCode {
  /// Lexical error.
  LEXICAL_ERROR = 0,
  /// Reserved by JavaCC for a second attempt to initialize a shared lexer.
  STATIC_LEXER_ERROR = 1,
  /// A switch to an invalid lexical state was requested.
  INVALID_LEXICAL_STATE = 2,
  /// The token manager detected and stopped an infinite loop.
  LOOP_DETECTED = 3,
}

/// An error reported by the classic query parser's token manager.
///
/// Supply a message, reason and offset to [`Self::new`]. For lexical
/// failures the token manager builds the diagnostic from the input context.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenMgrError {
  message: String,
  /// Zero-based UTF-16 offset in the original query.
  pub position: i32,
  /// Reason for the error.
  pub error_code: TokenMgrErrorCode,
}

impl TokenMgrError {
  /// Replaces unprintable characters with their escaped or Unicode-escaped
  /// equivalents in a classic parser diagnostic.
  pub(super) fn add_escapes(message: &mut String, text: &str) {
    for unit in text.encode_utf16() {
      match unit {
        0x08 => message.push_str("\\b"),
        0x09 => message.push_str("\\t"),
        0x0A => message.push_str("\\n"),
        0x0C => message.push_str("\\f"),
        0x0D => message.push_str("\\r"),
        0x22 => message.push_str("\\\""),
        0x27 => message.push_str("\\'"),
        0x5C => message.push_str("\\\\"),
        0x20..=0x7E => message.push(char::from(unit as u8)),
        _ => {
          let _ = write!(message, "\\u{unit:04x}");
        },
      }
    }
  }

  /// Formats a lexical failure using the location and offending character.
  /// Customize this method to change the detailed lexical diagnostic.
  ///
  /// `eof_seen` indicates whether end of input caused the failure.
  /// `lex_state`, `error_line` and `error_column` identify the state and
  /// position at the error. `error_after` contains the prefix seen before
  /// the failure and `cur_char` identifies the offending character.
  fn lexical_err(
    eof_seen: bool,
    lex_state: i32,
    error_line: usize,
    error_column: usize,
    error_after: &str,
    cur_char: u32,
  ) -> String {
    let mut message =
      format!("Lexical error at line {error_line}, column {error_column}.  Encountered: ");
    if eof_seen {
      message.push_str("<EOF>");
    } else {
      let _ = write!(message, "'{cur_char}' ({cur_char}),");
    }
    if !error_after.is_empty() {
      message.push_str(" after prefix \"");
      Self::add_escapes(&mut message, error_after);
      message.push('"');
    }
    if lex_state != BOOST {
      let _ = write!(message, " (in lexical state {lex_state})");
    }
    message
  }

  /// Returns the diagnostic message.
  ///
  /// This is another place to customize user-facing diagnostics. A release
  /// parser could ask the user to report an internal error for
  /// `LOOP_DETECTED` or `INVALID_LEXICAL_STATE`, for example.
  pub fn get_message(&self) -> &str {
    &self.message
  }

  /// Constructs an error with its reason and zero-based UTF-16 offset.
  pub fn new(message: String, error_code: TokenMgrErrorCode, position: usize) -> Self {
    Self {
      message,
      position: i32::try_from(position).unwrap_or(i32::MAX),
      error_code,
    }
  }

  /// Constructs a lexical error from the context collected by the token manager.
  pub(super) fn new_lexical(
    eof_seen: bool,
    lex_state: i32,
    error_line: usize,
    error_column: usize,
    error_after: &str,
    cur_char: u32,
    position: usize,
  ) -> Self {
    Self::new(
      Self::lexical_err(
        eof_seen,
        lex_state,
        error_line,
        error_column,
        error_after,
        cur_char,
      ),
      TokenMgrErrorCode::LEXICAL_ERROR,
      position,
    )
  }
}

impl fmt::Display for TokenMgrError {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(self.get_message())
  }
}

impl std::error::Error for TokenMgrError {}

impl From<TokenMgrError> for ParseException {
  fn from(error: TokenMgrError) -> Self {
    Self::new(error.message, error.position)
  }
}

impl From<TokenMgrError> for LuceneError {
  fn from(error: TokenMgrError) -> Self {
    ParseException::from(error).into()
  }
}
