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
use std::fmt::Write;

use super::ParseException;
use super::query_parser_constants::{EOF, TOKEN_IMAGE};
use super::token::Token;
use super::token_mgr_error::TokenMgrError;

/// Builds a parse error from the tokens after the current token and the expected sequences.
pub(super) fn initialise<'query, I>(
  encountered: I,
  expected_token_sequences: &[Vec<i32>],
) -> ParseException
where
  I: Iterator<Item = Token<'query>>,
{
  let eol = if cfg!(windows) { "\r\n" } else { "\n" };
  let mut expected = String::new();
  let mut max_size = 0;
  for sequence in expected_token_sequences {
    max_size = max_size.max(sequence.len());
    for &kind in sequence {
      let _ = write!(expected, "{} ", TOKEN_IMAGE[kind as usize]);
    }
    if sequence.last() != Some(&EOF) {
      expected.push_str("...");
    }
    let _ = write!(expected, "{eol}    ");
  }

  let mut message = String::from("Encountered \"");
  let mut encountered = encountered.peekable();
  let next = encountered.peek().copied();
  for (i, token) in encountered.take(max_size).enumerate() {
    if i != 0 {
      message.push(' ');
    }
    if token.kind == EOF {
      message.push_str(TOKEN_IMAGE[EOF as usize]);
      break;
    }
    let _ = write!(message, " {} \"", TOKEN_IMAGE[token.kind as usize]);
    TokenMgrError::add_escapes(&mut message, token.image);
    message.push_str(" \"");
  }
  if let Some(next) = next {
    let _ = write!(
      message,
      "\" at line {}, column {}",
      next.begin_line, next.begin_column
    );
  }
  let _ = write!(message, ".{eol}");

  match expected_token_sequences.len() {
    0 => {},
    1 => {
      let _ = write!(message, "Was expecting:{eol}    {expected}");
    },
    _ => {
      let _ = write!(message, "Was expecting one of:{eol}    {expected}");
    },
  }
  let position = next.map_or(0, |token| {
    i32::try_from(token.begin_column).unwrap_or(i32::MAX)
  });
  ParseException::new(message, position)
}
