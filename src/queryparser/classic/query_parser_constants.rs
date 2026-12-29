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

/// Identifies the classic grammar's token constants. JavaCC assigns each
/// regular expression in `QueryParser.jj` a numeric lexical rule ID.
pub trait QueryParserConstants {}

// Token definitions.
/// End-of-input token ID.
pub const EOF: i32 = 0;
/// Lexical rule ID from `QueryParser.jj`.
pub const _NUM_CHAR: i32 = 1;
/// Lexical rule ID for an escape in `QueryParser.jj`. Every character
/// following a backslash is treated as escaped.
pub const _ESCAPED_CHAR: i32 = 2;
/// Lexical rule ID from `QueryParser.jj`.
pub const _TERM_START_CHAR: i32 = 3;
/// Lexical rule ID from `QueryParser.jj`.
pub const _TERM_CHAR: i32 = 4;
/// Lexical rule ID from `QueryParser.jj`.
pub const _WHITESPACE: i32 = 5;
/// Lexical rule ID from `QueryParser.jj`.
pub const _QUOTED_CHAR: i32 = 6;
/// Lexical rule ID from `QueryParser.jj`.
pub const AND: i32 = 8;
/// Lexical rule ID from `QueryParser.jj`.
pub const OR: i32 = 9;
/// Lexical rule ID from `QueryParser.jj`.
pub const NOT: i32 = 10;
/// Lexical rule ID from `QueryParser.jj`.
pub const PLUS: i32 = 11;
/// Lexical rule ID from `QueryParser.jj`.
pub const MINUS: i32 = 12;
/// Lexical rule ID from `QueryParser.jj`.
pub const BAREOPER: i32 = 13;
/// Lexical rule ID from `QueryParser.jj`.
pub const LPAREN: i32 = 14;
/// Lexical rule ID from `QueryParser.jj`.
pub const RPAREN: i32 = 15;
/// Lexical rule ID from `QueryParser.jj`.
pub const COLON: i32 = 16;
/// Lexical rule ID from `QueryParser.jj`.
pub const STAR: i32 = 17;
/// Lexical rule ID from `QueryParser.jj`.
pub const CARAT: i32 = 18;
/// Lexical rule ID from `QueryParser.jj`.
pub const QUOTED: i32 = 19;
/// Lexical rule ID from `QueryParser.jj`.
pub const TERM: i32 = 20;
/// Lexical rule ID from `QueryParser.jj`.
pub const FUZZY_SLOP: i32 = 21;
/// Lexical rule ID from `QueryParser.jj`.
pub const PREFIXTERM: i32 = 22;
/// Lexical rule ID from `QueryParser.jj`.
pub const WILDTERM: i32 = 23;
/// Lexical rule ID from `QueryParser.jj`.
pub const REGEXPTERM: i32 = 24;
/// Lexical rule ID from `QueryParser.jj`.
pub const RANGEIN_START: i32 = 25;
/// Lexical rule ID from `QueryParser.jj`.
pub const RANGEEX_START: i32 = 26;
/// Lexical rule ID from `QueryParser.jj`.
pub const NUMBER: i32 = 27;
/// Lexical rule ID from `QueryParser.jj`.
pub const RANGE_TO: i32 = 28;
/// Lexical rule ID from `QueryParser.jj`.
pub const RANGEIN_END: i32 = 29;
/// Lexical rule ID from `QueryParser.jj`.
pub const RANGEEX_END: i32 = 30;
/// Lexical rule ID from `QueryParser.jj`.
pub const RANGE_QUOTED: i32 = 31;
/// Lexical rule ID from `QueryParser.jj`.
pub const RANGE_GOOP: i32 = 32;

/// Lexical state ID from `QueryParser.jj`.
pub const BOOST: i32 = 0;
/// Lexical state ID from `QueryParser.jj`.
pub const RANGE: i32 = 1;
/// Lexical state ID from `QueryParser.jj`.
pub const DEFAULT: i32 = 2;

/// Images for literal and named tokens.
pub const TOKEN_IMAGE: [&str; 33] = [
  "<EOF>",
  "<_NUM_CHAR>",
  "<_ESCAPED_CHAR>",
  "<_TERM_START_CHAR>",
  "<_TERM_CHAR>",
  "<_WHITESPACE>",
  "<_QUOTED_CHAR>",
  "<token of kind 7>",
  "<AND>",
  "<OR>",
  "<NOT>",
  "\"+\"",
  "\"-\"",
  "<BAREOPER>",
  "\"(\"",
  "\")\"",
  "\":\"",
  "\"*\"",
  "\"^\"",
  "<QUOTED>",
  "<TERM>",
  "<FUZZY_SLOP>",
  "<PREFIXTERM>",
  "<WILDTERM>",
  "<REGEXPTERM>",
  "\"[\"",
  "\"{\"",
  "<NUMBER>",
  "\"TO\"",
  "\"]\"",
  "\"}\"",
  "<RANGE_QUOTED>",
  "<RANGE_GOOP>",
];
