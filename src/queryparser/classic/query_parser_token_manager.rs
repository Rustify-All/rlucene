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

use super::query_parser_constants::{
  AND, BAREOPER, BOOST, CARAT, COLON, DEFAULT, EOF, FUZZY_SLOP, LPAREN, MINUS, NOT, NUMBER, OR,
  PLUS, PREFIXTERM, QUOTED, RANGE, RANGE_GOOP, RANGE_QUOTED, RANGE_TO, RANGEEX_END, RANGEEX_START,
  RANGEIN_END, RANGEIN_START, REGEXPTERM, RPAREN, STAR, TERM, WILDTERM,
};
use super::token::Token;
use super::token_mgr_error::{TokenMgrError, TokenMgrErrorCode};
use crate::queryparser::charstream::fast_char_stream::FastCharStream;

// The skipped whitespace rule occupies kind 7 in QueryParser.jj.
const SKIP_WHITESPACE: i32 = 7;

const JJ_BIT_VEC_0: [u64; 4] = [0x1, 0x0, 0x0, 0x0];
const JJ_BIT_VEC_1: [u64; 4] = [0xfffffffffffffffe, u64::MAX, u64::MAX, u64::MAX];
const JJ_BIT_VEC_3: [u64; 4] = [0x0, 0x0, u64::MAX, u64::MAX];
const JJ_BIT_VEC_4: [u64; 4] = [0xfffefffffffffffe, u64::MAX, u64::MAX, u64::MAX];

/// Literal images for tokens with fixed spelling.
pub const JJ_STR_LITERAL_IMAGES: [Option<&str>; 33] = [
  Some(""),
  None,
  None,
  None,
  None,
  None,
  None,
  None,
  None,
  None,
  None,
  Some("+"),
  Some("-"),
  None,
  Some("("),
  Some(")"),
  Some(":"),
  Some("*"),
  Some("^"),
  None,
  None,
  None,
  None,
  None,
  None,
  Some("["),
  Some("{"),
  None,
  Some("TO"),
  Some("]"),
  Some("}"),
  None,
  None,
];

const JJ_NEXT_STATES: [i32; 32] = [
  37, 39, 40, 17, 18, 20, 42, 43, 45, 46, 31, 22, 23, 25, 26, 24, 25, 26, 45, 46, 31, 44, 47, 35,
  22, 28, 29, 0, 1, 2, 4, 5,
];

/// Names of the lexical states in their numeric order.
pub const LEX_STATE_NAMES: [&str; 3] = ["Boost", "Range", "DEFAULT"];

/// Lexical state changes by token kind. A value of -1 retains the active state.
pub const JJ_NEW_LEX_STATE: [i32; 33] = [
  -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, 0, -1, -1, -1, -1, -1,
  -1, 1, 1, 2, -1, 2, 2, -1, -1,
];

const JJ_TO_TOKEN: [u64; 1] = [0x1ffffff01];

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
enum LexicalState {
  Boost = BOOST,
  Range = RANGE,
  Default = DEFAULT,
}

/// Token manager for Lucene's classic QueryParser.jj.
///
/// The DFA and NFA methods follow the JavaCC-generated QueryParserTokenManager
/// and advance one Unicode scalar at a time.
pub struct QueryParserTokenManager<'a> {
  input_stream: FastCharStream<'a>,
  cur_lex_state: LexicalState,
  jjnew_state_cnt: usize,
  jjround: i32,
  jjmatched_pos: isize,
  jjmatched_kind: i32,
  jjrounds: [i32; 49],
  jjstate_set: [i32; 98],
  cur_char: u32,
}

impl<'a> QueryParserTokenManager<'a> {
  // For this grammar the DEFAULT DFA enters jjMoveNfa_2 directly. JavaCC's
  // jjStopStringLiteralDfa_2 and jjStartNfa_2 helpers are dormant.

  fn jj_stop_at_pos(&mut self, pos: usize, kind: i32) -> usize {
    self.jjmatched_kind = kind;
    self.jjmatched_pos = pos as isize;
    pos + 1
  }

  /// Matches single-character literals, then enters the DEFAULT NFA where needed.
  fn jj_move_string_literal_dfa0_2(&mut self) -> usize {
    match self.cur_char {
      40 => self.jj_stop_at_pos(0, LPAREN),
      41 => self.jj_stop_at_pos(0, RPAREN),
      42 => self.jj_start_nfa_with_states_2(0, STAR, 49),
      43 => self.jj_start_nfa_with_states_2(0, PLUS, 15),
      45 => self.jj_start_nfa_with_states_2(0, MINUS, 15),
      58 => self.jj_stop_at_pos(0, COLON),
      91 => self.jj_stop_at_pos(0, RANGEIN_START),
      94 => self.jj_stop_at_pos(0, CARAT),
      123 => self.jj_stop_at_pos(0, RANGEEX_START),
      _ => self.jj_move_nfa_2(0, 0),
    }
  }

  fn jj_start_nfa_with_states_2(&mut self, pos: usize, kind: i32, state: i32) -> usize {
    self.jjmatched_kind = kind;
    self.jjmatched_pos = pos as isize;
    let Some(cur_char) = self.input_stream.read_char() else {
      return pos + 1;
    };
    self.cur_char = u32::from(cur_char);
    self.jj_move_nfa_2(state, pos + 1)
  }

  /// Runs the DEFAULT NFA with the state numbers generated from QueryParser.jj.
  fn jj_move_nfa_2(&mut self, start_state: i32, mut cur_pos: usize) -> usize {
    let mut starts_at = 0;
    self.jjnew_state_cnt = 49;
    let mut i = 1;
    self.jjstate_set[0] = start_state;
    let mut kind = i32::MAX;
    loop {
      self.jjround += 1;
      if self.jjround == i32::MAX {
        self.re_init_rounds();
      }

      if self.cur_char < 64 {
        let l = 1u64 << self.cur_char;
        while i != starts_at {
          i -= 1;
          match self.jjstate_set[i] {
            49 | 33 => {
              if (0xfbff_7cf8_ffff_d9ff & l) == 0 {
                continue;
              }
              if kind > WILDTERM {
                kind = WILDTERM;
              }
              self.jj_check_n_add_two_states(33, 34);
            },
            0 => {
              if (0xfbff_54f8_ffff_d9ff & l) != 0 {
                if kind > WILDTERM {
                  kind = WILDTERM;
                }
                self.jj_check_n_add_two_states(33, 34);
              } else if (0x1_0000_2600 & l) != 0 {
                if kind > SKIP_WHITESPACE {
                  kind = SKIP_WHITESPACE;
                }
              } else if (0x2802_0000_0000 & l) != 0 {
                self.jj_add_state(15);
              } else if self.cur_char == 47 {
                self.jj_check_n_add_states(0, 2);
              } else if self.cur_char == 34 {
                self.jj_check_n_add_states(3, 5);
              }
              if (0x7bff_50f8_ffff_d9ff & l) != 0 {
                if kind > TERM {
                  kind = TERM;
                }
                self.jj_check_n_add_states(6, 10);
              } else if self.cur_char == 42 {
                if kind > PREFIXTERM {
                  kind = PREFIXTERM;
                }
              } else if self.cur_char == 33 && kind > NOT {
                kind = NOT;
              }
              if self.cur_char == 38 {
                self.jj_add_state(4);
              }
            },
            4 => {
              if self.cur_char == 38 && kind > AND {
                kind = AND;
              }
            },
            5 => {
              if self.cur_char == 38 {
                self.jj_add_state(4);
              }
            },
            13 => {
              if self.cur_char == 33 && kind > NOT {
                kind = NOT;
              }
            },
            14 => {
              if (0x2802_0000_0000 & l) != 0 {
                self.jj_add_state(15);
              }
            },
            15 => {
              if (0x1_0000_2600 & l) != 0 && kind > BAREOPER {
                kind = BAREOPER;
              }
            },
            16 => {
              if self.cur_char == 34 {
                self.jj_check_n_add_states(3, 5);
              }
            },
            17 => {
              if (0xffff_fffb_ffff_ffff & l) != 0 {
                self.jj_check_n_add_states(3, 5);
              }
            },
            19 => {
              self.jj_check_n_add_states(3, 5);
            },
            20 => {
              if self.cur_char == 34 && kind > QUOTED {
                kind = QUOTED;
              }
            },
            22 => {
              if (0x3ff_0000_0000_0000 & l) == 0 {
                continue;
              }
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_states(11, 14);
            },
            23 => {
              if self.cur_char == 46 {
                self.jj_check_n_add(24);
              }
            },
            24 => {
              if (0x3ff_0000_0000_0000 & l) == 0 {
                continue;
              }
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_states(15, 17);
            },
            25 => {
              if (0x7bff_78f8_ffff_d9ff & l) == 0 {
                continue;
              }
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_two_states(25, 26);
            },
            27 => {
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_two_states(25, 26);
            },
            28 => {
              if (0x7bff_78f8_ffff_d9ff & l) == 0 {
                continue;
              }
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_two_states(28, 29);
            },
            30 => {
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_two_states(28, 29);
            },
            31 => {
              if self.cur_char == 42 && kind > PREFIXTERM {
                kind = PREFIXTERM;
              }
            },
            32 => {
              if (0xfbff_54f8_ffff_d9ff & l) == 0 {
                continue;
              }
              if kind > WILDTERM {
                kind = WILDTERM;
              }
              self.jj_check_n_add_two_states(33, 34);
            },
            35 => {
              if kind > WILDTERM {
                kind = WILDTERM;
              }
              self.jj_check_n_add_two_states(33, 34);
            },
            36 | 38 => {
              if self.cur_char == 47 {
                self.jj_check_n_add_states(0, 2);
              }
            },
            37 => {
              if (0xffff_7fff_ffff_ffff & l) != 0 {
                self.jj_check_n_add_states(0, 2);
              }
            },
            40 => {
              if self.cur_char == 47 && kind > REGEXPTERM {
                kind = REGEXPTERM;
              }
            },
            41 => {
              if (0x7bff_50f8_ffff_d9ff & l) == 0 {
                continue;
              }
              if kind > TERM {
                kind = TERM;
              }
              self.jj_check_n_add_states(6, 10);
            },
            42 => {
              if (0x7bff_78f8_ffff_d9ff & l) == 0 {
                continue;
              }
              if kind > TERM {
                kind = TERM;
              }
              self.jj_check_n_add_two_states(42, 43);
            },
            44 => {
              if kind > TERM {
                kind = TERM;
              }
              self.jj_check_n_add_two_states(42, 43);
            },
            45 => {
              if (0x7bff_78f8_ffff_d9ff & l) != 0 {
                self.jj_check_n_add_states(18, 20);
              }
            },
            47 => {
              self.jj_check_n_add_states(18, 20);
            },
            _ => {},
          }
        }
      } else if self.cur_char < 128 {
        let l = 1u64 << (self.cur_char & 0o77);
        while i != starts_at {
          i -= 1;
          match self.jjstate_set[i] {
            49 => {
              if (0x97ff_ffff_87ff_ffff & l) != 0 {
                if kind > WILDTERM {
                  kind = WILDTERM;
                }
                self.jj_check_n_add_two_states(33, 34);
              } else if self.cur_char == 92 {
                self.jj_check_n_add(35);
              }
            },
            0 => {
              if (0x97ff_ffff_87ff_ffff & l) != 0 {
                if kind > TERM {
                  kind = TERM;
                }
                self.jj_check_n_add_states(6, 10);
              } else if self.cur_char == 92 {
                self.jj_check_n_add_states(21, 23);
              } else if self.cur_char == 126 {
                if kind > FUZZY_SLOP {
                  kind = FUZZY_SLOP;
                }
                self.jj_check_n_add_states(24, 26);
              }
              if (0x97ff_ffff_87ff_ffff & l) != 0 {
                if kind > WILDTERM {
                  kind = WILDTERM;
                }
                self.jj_check_n_add_two_states(33, 34);
              }
              if self.cur_char == 78 {
                self.jj_add_state(11);
              } else if self.cur_char == 124 {
                self.jj_add_state(8);
              } else if self.cur_char == 79 {
                self.jj_add_state(6);
              } else if self.cur_char == 65 {
                self.jj_add_state(2);
              }
            },
            1 => {
              if self.cur_char == 68 && kind > AND {
                kind = AND;
              }
            },
            2 => {
              if self.cur_char == 78 {
                self.jj_add_state(1);
              }
            },
            3 => {
              if self.cur_char == 65 {
                self.jj_add_state(2);
              }
            },
            6 => {
              if self.cur_char == 82 && kind > OR {
                kind = OR;
              }
            },
            7 => {
              if self.cur_char == 79 {
                self.jj_add_state(6);
              }
            },
            8 => {
              if self.cur_char == 124 && kind > OR {
                kind = OR;
              }
            },
            9 => {
              if self.cur_char == 124 {
                self.jj_add_state(8);
              }
            },
            10 => {
              if self.cur_char == 84 && kind > NOT {
                kind = NOT;
              }
            },
            11 => {
              if self.cur_char == 79 {
                self.jj_add_state(10);
              }
            },
            12 => {
              if self.cur_char == 78 {
                self.jj_add_state(11);
              }
            },
            17 => {
              if (0xffff_ffff_efff_ffff & l) != 0 {
                self.jj_check_n_add_states(3, 5);
              }
            },
            18 => {
              if self.cur_char == 92 {
                self.jj_add_state(19);
              }
            },
            19 => {
              self.jj_check_n_add_states(3, 5);
            },
            21 => {
              if self.cur_char != 126 {
                continue;
              }
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_states(24, 26);
            },
            25 => {
              if (0x97ff_ffff_87ff_ffff & l) == 0 {
                continue;
              }
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_two_states(25, 26);
            },
            26 => {
              if self.cur_char == 92 {
                self.jj_add_state(27);
              }
            },
            27 => {
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_two_states(25, 26);
            },
            28 => {
              if (0x97ff_ffff_87ff_ffff & l) == 0 {
                continue;
              }
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_two_states(28, 29);
            },
            29 => {
              if self.cur_char == 92 {
                self.jj_add_state(30);
              }
            },
            30 => {
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_two_states(28, 29);
            },
            32 => {
              if (0x97ff_ffff_87ff_ffff & l) == 0 {
                continue;
              }
              if kind > WILDTERM {
                kind = WILDTERM;
              }
              self.jj_check_n_add_two_states(33, 34);
            },
            33 => {
              if (0x97ff_ffff_87ff_ffff & l) == 0 {
                continue;
              }
              if kind > WILDTERM {
                kind = WILDTERM;
              }
              self.jj_check_n_add_two_states(33, 34);
            },
            34 => {
              if self.cur_char == 92 {
                self.jj_check_n_add(35);
              }
            },
            35 => {
              if kind > WILDTERM {
                kind = WILDTERM;
              }
              self.jj_check_n_add_two_states(33, 34);
            },
            37 => {
              self.jj_add_states(0, 2);
            },
            39 => {
              if self.cur_char == 92 {
                self.jj_add_state(38);
              }
            },
            41 => {
              if (0x97ff_ffff_87ff_ffff & l) == 0 {
                continue;
              }
              if kind > TERM {
                kind = TERM;
              }
              self.jj_check_n_add_states(6, 10);
            },
            42 => {
              if (0x97ff_ffff_87ff_ffff & l) == 0 {
                continue;
              }
              if kind > TERM {
                kind = TERM;
              }
              self.jj_check_n_add_two_states(42, 43);
            },
            43 => {
              if self.cur_char == 92 {
                self.jj_check_n_add(44);
              }
            },
            44 => {
              if kind > TERM {
                kind = TERM;
              }
              self.jj_check_n_add_two_states(42, 43);
            },
            45 => {
              if (0x97ff_ffff_87ff_ffff & l) != 0 {
                self.jj_check_n_add_states(18, 20);
              }
            },
            46 => {
              if self.cur_char == 92 {
                self.jj_check_n_add(47);
              }
            },
            47 => {
              self.jj_check_n_add_states(18, 20);
            },
            48 if self.cur_char == 92 => {
              self.jj_check_n_add_states(21, 23);
            },
            _ => {},
          }
        }
      } else {
        // Supplementary scalars share the wide-character classes of U+FFFF.
        let wide_char = self.cur_char.min(0xffff);
        let hi_byte = (wide_char >> 8) as usize;
        let i1 = hi_byte >> 6;
        let l1 = 1u64 << (hi_byte & 0o77);
        let i2 = ((wide_char & 0xff) >> 6) as usize;
        let l2 = 1u64 << (wide_char & 0o77);
        while i != starts_at {
          i -= 1;
          match self.jjstate_set[i] {
            49 | 33 => {
              if !Self::jj_can_move_2(hi_byte, i1, i2, l1, l2) {
                continue;
              }
              if kind > WILDTERM {
                kind = WILDTERM;
              }
              self.jj_check_n_add_two_states(33, 34);
            },
            0 => {
              if Self::jj_can_move_0(hi_byte, i1, i2, l1, l2) && kind > SKIP_WHITESPACE {
                kind = SKIP_WHITESPACE;
              }
              if Self::jj_can_move_2(hi_byte, i1, i2, l1, l2) {
                if kind > WILDTERM {
                  kind = WILDTERM;
                }
                self.jj_check_n_add_two_states(33, 34);
              }
              if Self::jj_can_move_2(hi_byte, i1, i2, l1, l2) {
                if kind > TERM {
                  kind = TERM;
                }
                self.jj_check_n_add_states(6, 10);
              }
            },
            15 => {
              if Self::jj_can_move_0(hi_byte, i1, i2, l1, l2) && kind > BAREOPER {
                kind = BAREOPER;
              }
            },
            17 | 19 => {
              if Self::jj_can_move_1(hi_byte, i1, i2, l1, l2) {
                self.jj_check_n_add_states(3, 5);
              }
            },
            25 => {
              if !Self::jj_can_move_2(hi_byte, i1, i2, l1, l2) {
                continue;
              }
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_two_states(25, 26);
            },
            27 => {
              if !Self::jj_can_move_1(hi_byte, i1, i2, l1, l2) {
                continue;
              }
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_two_states(25, 26);
            },
            28 => {
              if !Self::jj_can_move_2(hi_byte, i1, i2, l1, l2) {
                continue;
              }
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_two_states(28, 29);
            },
            30 => {
              if !Self::jj_can_move_1(hi_byte, i1, i2, l1, l2) {
                continue;
              }
              if kind > FUZZY_SLOP {
                kind = FUZZY_SLOP;
              }
              self.jj_check_n_add_two_states(28, 29);
            },
            32 => {
              if !Self::jj_can_move_2(hi_byte, i1, i2, l1, l2) {
                continue;
              }
              if kind > WILDTERM {
                kind = WILDTERM;
              }
              self.jj_check_n_add_two_states(33, 34);
            },
            35 => {
              if !Self::jj_can_move_1(hi_byte, i1, i2, l1, l2) {
                continue;
              }
              if kind > WILDTERM {
                kind = WILDTERM;
              }
              self.jj_check_n_add_two_states(33, 34);
            },
            37 => {
              if Self::jj_can_move_1(hi_byte, i1, i2, l1, l2) {
                self.jj_add_states(0, 2);
              }
            },
            41 => {
              if !Self::jj_can_move_2(hi_byte, i1, i2, l1, l2) {
                continue;
              }
              if kind > TERM {
                kind = TERM;
              }
              self.jj_check_n_add_states(6, 10);
            },
            42 => {
              if !Self::jj_can_move_2(hi_byte, i1, i2, l1, l2) {
                continue;
              }
              if kind > TERM {
                kind = TERM;
              }
              self.jj_check_n_add_two_states(42, 43);
            },
            44 => {
              if !Self::jj_can_move_1(hi_byte, i1, i2, l1, l2) {
                continue;
              }
              if kind > TERM {
                kind = TERM;
              }
              self.jj_check_n_add_two_states(42, 43);
            },
            45 => {
              if Self::jj_can_move_2(hi_byte, i1, i2, l1, l2) {
                self.jj_check_n_add_states(18, 20);
              }
            },
            47 if Self::jj_can_move_1(hi_byte, i1, i2, l1, l2) => {
              self.jj_check_n_add_states(18, 20);
            },
            _ => {},
          }
        }
      }

      if kind != i32::MAX {
        self.jjmatched_kind = kind;
        self.jjmatched_pos = cur_pos as isize;
        kind = i32::MAX;
      }
      cur_pos += 1;

      i = self.jjnew_state_cnt;
      self.jjnew_state_cnt = starts_at;
      starts_at = 49 - self.jjnew_state_cnt;
      if i == starts_at {
        return cur_pos;
      }
      let Some(cur_char) = self.input_stream.read_char() else {
        return cur_pos;
      };
      self.cur_char = u32::from(cur_char);
    }
  }

  fn jj_move_string_literal_dfa0_0(&mut self) -> usize {
    self.jj_move_nfa_0(0, 0)
  }

  fn jj_move_nfa_0(&mut self, start_state: i32, mut cur_pos: usize) -> usize {
    let mut starts_at = 0;
    self.jjnew_state_cnt = 3;
    let mut i = 1;
    self.jjstate_set[0] = start_state;
    let mut kind = i32::MAX;

    loop {
      self.jjround += 1;
      if self.jjround == i32::MAX {
        self.re_init_rounds();
      }

      // All transitions in the Boost state use ASCII characters below 64.
      if self.cur_char < 64 {
        let l = 1u64 << self.cur_char;
        while i != starts_at {
          i -= 1;
          match self.jjstate_set[i] {
            0 => {
              if (0x03ff_0000_0000_0000 & l) != 0 {
                if kind > NUMBER {
                  kind = NUMBER;
                }
                self.jj_add_states(27, 28);
              }
            },
            1 => {
              if self.cur_char == u32::from(b'.') {
                self.jj_check_n_add(2);
              }
            },
            2 if (0x03ff_0000_0000_0000 & l) != 0 => {
              if kind > NUMBER {
                kind = NUMBER;
              }
              self.jj_check_n_add(2);
            },
            _ => {},
          }
        }
      }

      if kind != i32::MAX {
        self.jjmatched_kind = kind;
        self.jjmatched_pos = cur_pos as isize;
        kind = i32::MAX;
      }
      cur_pos += 1;

      i = self.jjnew_state_cnt;
      self.jjnew_state_cnt = starts_at;
      starts_at = 3 - starts_at;
      if i == starts_at {
        return cur_pos;
      }
      let Some(cur_char) = self.input_stream.read_char() else {
        return cur_pos;
      };
      self.cur_char = u32::from(cur_char);
    }
  }

  fn jj_stop_string_literal_dfa_1(&mut self, pos: usize, active0: u64) -> i32 {
    match pos {
      0 if (active0 & 0x1000_0000) != 0 => {
        self.jjmatched_kind = RANGE_GOOP;
        6
      },
      _ => -1,
    }
  }

  fn jj_start_nfa_1(&mut self, pos: usize, active0: u64) -> usize {
    let start_state = self.jj_stop_string_literal_dfa_1(pos, active0);
    self.jj_move_nfa_1(start_state, pos + 1)
  }

  fn jj_move_string_literal_dfa0_1(&mut self) -> usize {
    match self.cur_char {
      84 => self.jj_move_string_literal_dfa1_1(0x1000_0000),
      93 => self.jj_stop_at_pos(0, RANGEIN_END),
      125 => self.jj_stop_at_pos(0, RANGEEX_END),
      _ => self.jj_move_nfa_1(0, 0),
    }
  }

  fn jj_move_string_literal_dfa1_1(&mut self, active0: u64) -> usize {
    let Some(cur_char) = self.input_stream.read_char() else {
      self.jj_stop_string_literal_dfa_1(0, active0);
      return 1;
    };
    self.cur_char = u32::from(cur_char);
    if self.cur_char == u32::from(b'O') && (active0 & 0x1000_0000) != 0 {
      return self.jj_start_nfa_with_states_1(1, RANGE_TO, 6);
    }
    self.jj_start_nfa_1(0, active0)
  }

  fn jj_start_nfa_with_states_1(&mut self, pos: usize, kind: i32, state: i32) -> usize {
    self.jjmatched_kind = kind;
    self.jjmatched_pos = pos as isize;
    let Some(cur_char) = self.input_stream.read_char() else {
      return pos + 1;
    };
    self.cur_char = u32::from(cur_char);
    self.jj_move_nfa_1(state, pos + 1)
  }

  fn jj_move_nfa_1(&mut self, start_state: i32, mut cur_pos: usize) -> usize {
    let mut starts_at = 0;
    self.jjnew_state_cnt = 7;
    let mut i = 1;
    self.jjstate_set[0] = start_state;
    let mut kind = i32::MAX;

    loop {
      self.jjround += 1;
      if self.jjround == i32::MAX {
        self.re_init_rounds();
      }

      if self.cur_char < 64 {
        let l = 1u64 << self.cur_char;
        while i != starts_at {
          i -= 1;
          match self.jjstate_set[i] {
            0 => {
              if (0xffff_fffe_ffff_ffff & l) != 0 {
                if kind > RANGE_GOOP {
                  kind = RANGE_GOOP;
                }
                self.jj_check_n_add(6);
              }
              if (0x0000_0001_0000_2600 & l) != 0 {
                if kind > SKIP_WHITESPACE {
                  kind = SKIP_WHITESPACE;
                }
              } else if self.cur_char == u32::from(b'"') {
                self.jj_check_n_add_two_states(2, 4);
              }
            },
            1 if self.cur_char == u32::from(b'"') => self.jj_check_n_add_two_states(2, 4),
            2 if (0xffff_fffb_ffff_ffff & l) != 0 => self.jj_check_n_add_states(29, 31),
            3 if self.cur_char == u32::from(b'"') => self.jj_check_n_add_states(29, 31),
            5 if self.cur_char == u32::from(b'"') && kind > RANGE_QUOTED => kind = RANGE_QUOTED,
            6 if (0xffff_fffe_ffff_ffff & l) != 0 => {
              if kind > RANGE_GOOP {
                kind = RANGE_GOOP;
              }
              self.jj_check_n_add(6);
            },
            _ => {},
          }
        }
      } else if self.cur_char < 128 {
        let l = 1u64 << (self.cur_char & 0o77);
        while i != starts_at {
          i -= 1;
          match self.jjstate_set[i] {
            0 | 6 if (0xdfff_ffff_dfff_ffff & l) != 0 => {
              if kind > RANGE_GOOP {
                kind = RANGE_GOOP;
              }
              self.jj_check_n_add(6);
            },
            2 => self.jj_add_states(29, 31),
            4 if self.cur_char == u32::from(b'\\') => self.jj_add_state(3),
            _ => {},
          }
        }
      } else {
        // Supplementary scalars share the wide-character classes of U+FFFF.
        let wide_char = self.cur_char.min(0xffff);
        let hi_byte = (wide_char >> 8) as usize;
        let i1 = hi_byte >> 6;
        let l1 = 1u64 << (hi_byte & 0o77);
        let i2 = ((wide_char & 0xff) >> 6) as usize;
        let l2 = 1u64 << (wide_char & 0o77);
        while i != starts_at {
          i -= 1;
          match self.jjstate_set[i] {
            0 => {
              if Self::jj_can_move_0(hi_byte, i1, i2, l1, l2) && kind > SKIP_WHITESPACE {
                kind = SKIP_WHITESPACE;
              }
              if Self::jj_can_move_1(hi_byte, i1, i2, l1, l2) {
                if kind > RANGE_GOOP {
                  kind = RANGE_GOOP;
                }
                self.jj_check_n_add(6);
              }
            },
            2 if Self::jj_can_move_1(hi_byte, i1, i2, l1, l2) => self.jj_add_states(29, 31),
            6 if Self::jj_can_move_1(hi_byte, i1, i2, l1, l2) => {
              if kind > RANGE_GOOP {
                kind = RANGE_GOOP;
              }
              self.jj_check_n_add(6);
            },
            _ => {},
          }
        }
      }

      if kind != i32::MAX {
        self.jjmatched_kind = kind;
        self.jjmatched_pos = cur_pos as isize;
        kind = i32::MAX;
      }
      cur_pos += 1;

      i = self.jjnew_state_cnt;
      self.jjnew_state_cnt = starts_at;
      starts_at = 7 - starts_at;
      if i == starts_at {
        return cur_pos;
      }
      let Some(cur_char) = self.input_stream.read_char() else {
        return cur_pos;
      };
      self.cur_char = u32::from(cur_char);
    }
  }

  /// Fills in the token matched by the current DFA or NFA.
  fn jj_fill_token(&self) -> Token<'a> {
    let image = JJ_STR_LITERAL_IMAGES[self.jjmatched_kind as usize]
      .unwrap_or_else(|| self.input_stream.get_image());
    let begin_line = self.input_stream.get_begin_line();
    let end_line = self.input_stream.get_end_line();
    let begin_column = self.input_stream.get_begin_column();
    let end_column = self.input_stream.get_end_column();

    let mut token = Token::new_token(self.jjmatched_kind, image);
    token.begin_line = begin_line;
    token.end_line = end_line;
    token.begin_column = begin_column;
    token.end_column = end_column;
    token
  }

  fn jj_can_move_0(hi_byte: usize, _i1: usize, i2: usize, _l1: u64, l2: u64) -> bool {
    match hi_byte {
      48 => JJ_BIT_VEC_0[i2] & l2 != 0,
      _ => false,
    }
  }

  fn jj_can_move_1(hi_byte: usize, i1: usize, i2: usize, l1: u64, l2: u64) -> bool {
    match hi_byte {
      0 => JJ_BIT_VEC_3[i2] & l2 != 0,
      _ => JJ_BIT_VEC_1[i1] & l1 != 0,
    }
  }

  fn jj_can_move_2(hi_byte: usize, i1: usize, i2: usize, l1: u64, l2: u64) -> bool {
    match hi_byte {
      0 => JJ_BIT_VEC_3[i2] & l2 != 0,
      48 => JJ_BIT_VEC_1[i2] & l2 != 0,
      _ => JJ_BIT_VEC_4[i1] & l1 != 0,
    }
  }

  /// Gets the next token from the active lexical state.
  pub fn get_next_token(&mut self) -> Result<Token<'a>, TokenMgrError> {
    loop {
      let Some(cur_char) = self.input_stream.begin_token() else {
        self.jjmatched_kind = EOF;
        self.jjmatched_pos = -1;
        return Ok(self.jj_fill_token());
      };
      self.cur_char = u32::from(cur_char);

      self.jjmatched_kind = i32::MAX;
      self.jjmatched_pos = 0;
      let cur_pos = match self.cur_lex_state {
        LexicalState::Boost => self.jj_move_string_literal_dfa0_0(),
        LexicalState::Range => self.jj_move_string_literal_dfa0_1(),
        LexicalState::Default => self.jj_move_string_literal_dfa0_2(),
      };

      if self.jjmatched_kind != i32::MAX {
        let matched_end = (self.jjmatched_pos + 1) as usize;
        if matched_end < cur_pos {
          self.input_stream.backup(cur_pos - matched_end);
        }

        let kind = self.jjmatched_kind as usize;
        let next_lex_state = JJ_NEW_LEX_STATE[kind];
        if JJ_TO_TOKEN[kind >> 6] & (1u64 << (kind & 0o77)) != 0 {
          let matched_token = self.jj_fill_token();
          if next_lex_state != -1 {
            self.switch_to(next_lex_state)?;
          }
          return Ok(matched_token);
        }

        if next_lex_state != -1 {
          self.switch_to(next_lex_state)?;
        }
        continue;
      }

      let mut error_line = self.input_stream.get_end_line();
      let mut error_column = self.input_stream.get_end_column();

      // Boost rejects the first UTF-16 unit of a supplementary scalar in Java.
      // Its second unit keeps the diagnostic from reporting EOF.
      let boost_supplementary = self.cur_lex_state == LexicalState::Boost && self.cur_char > 0xffff;
      let eof_seen = if boost_supplementary {
        error_column -= 1;
        false
      } else if self.input_stream.read_char().is_some() {
        self.input_stream.backup(1);
        false
      } else {
        true
      };
      if eof_seen {
        if self.cur_char == u32::from(b'\n') || self.cur_char == u32::from(b'\r') {
          error_line += 1;
          error_column = 0;
        } else {
          error_column += 1;
        }
      } else {
        self.input_stream.backup(1);
      }
      let error_after = if cur_pos <= 1 {
        ""
      } else {
        self.input_stream.get_image()
      };
      let cur_char = if boost_supplementary {
        let mut units = [0; 2];
        char::from_u32(self.cur_char).map_or(self.cur_char, |ch| {
          u32::from(ch.encode_utf16(&mut units)[0])
        })
      } else {
        self.cur_char
      };

      return Err(TokenMgrError::new_lexical(
        eof_seen,
        self.cur_lex_state as i32,
        error_line,
        error_column,
        error_after,
        cur_char,
        self.input_stream.get_end_column(),
      ));
    }
  }

  // QueryParser.jj leaves SkipLexicalActions, MoreLexicalActions, and
  // TokenLexicalActions dormant.

  fn jj_check_n_add(&mut self, state: i32) {
    let index = state as usize;
    if self.jjrounds[index] != self.jjround {
      self.jj_add_state(state);
      self.jjrounds[index] = self.jjround;
    }
  }

  fn jj_add_states(&mut self, start: usize, end: usize) {
    for &state in &JJ_NEXT_STATES[start..=end] {
      self.jj_add_state(state);
    }
  }

  fn jj_check_n_add_two_states(&mut self, state1: i32, state2: i32) {
    self.jj_check_n_add(state1);
    self.jj_check_n_add(state2);
  }

  fn jj_check_n_add_states(&mut self, start: usize, end: usize) {
    for &state in &JJ_NEXT_STATES[start..=end] {
      self.jj_check_n_add(state);
    }
  }

  /// Appends a state as in JavaCC's jjstateSet[jjnewStateCnt++].
  fn jj_add_state(&mut self, state: i32) {
    self.jjstate_set[self.jjnew_state_cnt] = state;
    self.jjnew_state_cnt += 1;
  }

  /// Constructs a token manager in the default lexical state.
  pub fn new(query: &'a str) -> Self {
    Self {
      input_stream: FastCharStream::new(query),
      cur_lex_state: LexicalState::Default,
      jjnew_state_cnt: 0,
      jjround: 0,
      jjmatched_pos: 0,
      jjmatched_kind: 0,
      jjrounds: [0; 49],
      jjstate_set: [0; 98],
      cur_char: 0,
    }
  }

  /// Constructs a token manager in the supplied lexical state.
  pub fn with_lex_state(query: &'a str, lex_state: i32) -> Result<Self, TokenMgrError> {
    let mut manager = Self::new(query);
    manager.re_init_with_lex_state(query, lex_state)?;
    Ok(manager)
  }

  /// Reinitializes the token manager in the default lexical state.
  pub fn re_init(&mut self, query: &'a str) {
    self.jjmatched_pos = 0;
    self.jjnew_state_cnt = 0;
    self.cur_lex_state = LexicalState::Default;
    self.input_stream = FastCharStream::new(query);
    self.re_init_rounds();
  }

  fn re_init_rounds(&mut self) {
    self.jjround = i32::MIN + 1;
    self.jjrounds.fill(i32::MIN);
  }

  /// Reinitializes the token manager in the supplied lexical state.
  pub fn re_init_with_lex_state(
    &mut self,
    query: &'a str,
    lex_state: i32,
  ) -> Result<(), TokenMgrError> {
    self.re_init(query);
    self.switch_to(lex_state)
  }

  /// Switches to the supplied lexical state.
  pub fn switch_to(&mut self, lex_state: i32) -> Result<(), TokenMgrError> {
    self.cur_lex_state = match lex_state {
      BOOST => LexicalState::Boost,
      RANGE => LexicalState::Range,
      DEFAULT => LexicalState::Default,
      _ => {
        return Err(TokenMgrError::new(
          format!("Error: Ignoring invalid lexical state : {lex_state}. State unchanged."),
          TokenMgrErrorCode::INVALID_LEXICAL_STATE,
          self.input_stream.get_end_column(),
        ));
      },
    };
    Ok(())
  }
}
