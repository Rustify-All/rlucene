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
use crate::analysis::common::analysis_impl::util::stemmer_util::StemmerUtil;
/// Digraphs that can be normalized to Scandinavian letters.
#[derive(Clone, Copy, Debug)]
pub enum Foldings {
  /// Normalize `aa` to `å`.
  AA,
  /// Normalize `ao` to `å`.
  AO,
  /// Normalize `ae` to `æ`.
  AE,
  /// Normalize `oe` to `ø`.
  OE,
  /// Normalize `oo` to `ø`.
  OO,
}
/// Normalizes `ä` to `æ` and `ö` to `ø` in both cases. Optional digraph rules use the first
/// letter to determine the case of the result.
#[derive(Clone, Copy, Debug)]
pub struct ScandinavianNormalizer {
  foldings: u8,
}
impl ScandinavianNormalizer {
  /// All supported digraphs, used by the general Scandinavian normalization filter.
  pub const ALL_FOLDINGS: [Foldings; 5] = [
    Foldings::AA,
    Foldings::AO,
    Foldings::AE,
    Foldings::OE,
    Foldings::OO,
  ];
  /// Enables the specified digraphs. An empty selection still normalizes the single-letter
  /// variants.
  pub fn new<I: IntoIterator<Item = Foldings>>(foldings: I) -> Self {
    Self {
      foldings: foldings
        .into_iter()
        .fold(0, |bits, f| bits | (1 << f as u8)),
    }
  }
  /// Rewrites the first `length` characters of `buffer` in place and returns the new length in
  /// Rust `char` values. Only the returned prefix belongs to the normalized term.
  pub fn process_token(&self, buffer: &mut [char], mut length: usize) -> usize {
    let enabled = |f: Foldings| self.foldings & (1 << f as u8) != 0;
    let mut i = 0;
    while i < length {
      let ch = buffer[i];
      if ch == 'ä' {
        buffer[i] = 'æ';
      } else if ch == 'Ä' {
        buffer[i] = 'Æ';
      } else if ch == 'ö' {
        buffer[i] = 'ø';
      } else if ch == 'Ö' {
        buffer[i] = 'Ø';
      } else if i + 1 < length {
        // A digraph consumes two letters in a single step. Remove the second before writing the
        // replacement over the first.
        let next = buffer[i + 1].to_ascii_lowercase();
        if ch.eq_ignore_ascii_case(&'a')
          && ((enabled(Foldings::AA) && next == 'a') || (enabled(Foldings::AO) && next == 'o'))
        {
          length = StemmerUtil::delete(buffer, i + 1, length);
          buffer[i] = if ch == 'a' { 'å' } else { 'Å' };
        } else if ch.eq_ignore_ascii_case(&'a') && enabled(Foldings::AE) && next == 'e' {
          length = StemmerUtil::delete(buffer, i + 1, length);
          buffer[i] = if ch == 'a' { 'æ' } else { 'Æ' };
        } else if ch.eq_ignore_ascii_case(&'o')
          && ((enabled(Foldings::OE) && next == 'e') || (enabled(Foldings::OO) && next == 'o'))
        {
          length = StemmerUtil::delete(buffer, i + 1, length);
          buffer[i] = if ch == 'o' { 'ø' } else { 'Ø' };
        }
      }
      i += 1;
    }
    length
  }
}
