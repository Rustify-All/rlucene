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
//! Tokens of the classic query grammar, including line and column positions.

use std::fmt::{self, Display, Formatter};

/// A token read from a classic query.
///
/// Columns are absolute UTF-16 offsets. The token borrows its text from the
/// input and carries no separate semantic value. The lexer skips whitespace.
///
/// [`QueryParserInput`](super::query_parser::QueryParserInput) stores the
/// tokens in a deque. The parser uses indices to follow the sequence,
/// reading new tokens as needed during lookahead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token<'a> {
  /// Integer assigned by JavaCC in the [parser constants](super::query_parser_constants).
  pub kind: i32,
  /// The line containing the start of the token.
  pub begin_line: usize,
  /// The inclusive starting column.
  pub begin_column: usize,
  /// The line containing the end of the token.
  pub end_line: usize,
  /// The exclusive ending column.
  pub end_column: usize,
  /// The token text borrowed from the query, including any escapes.
  pub image: &'a str,
}

impl<'a> Token<'a> {
  /// Constructs a token with the supplied kind and image.
  /// Use an empty string when the token has no image.
  pub fn new(kind: i32, image: &'a str) -> Self {
    Self {
      kind,
      begin_line: 0,
      begin_column: 0,
      end_line: 0,
      end_column: 0,
      image,
    }
  }

  /// Creates a token for the specified kind and image.
  ///
  /// The classic parser uses one representation for all token kinds and
  /// selects the appropriate grammar rule using [`Self::kind`].
  pub fn new_token(kind: i32, image: &'a str) -> Self {
    Self::new(kind, image)
  }
}

/// Displays the image of the token.
impl Display for Token<'_> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(self.image)
  }
}
