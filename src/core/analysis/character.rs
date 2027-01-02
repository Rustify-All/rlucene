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
use icu_casemap::CaseMapper;
use icu_properties::{GeneralCategory, GeneralCategoryGroup, maps};
use std::sync::LazyLock;

const CASE_MAPPER: CaseMapper = CaseMapper::new();

/// Java Character properties used by letter tokenization and simple case conversion.
pub(crate) struct Character;

impl Character {
  /// Tests the five Unicode letter categories Lu, Ll, Lt, Lm and Lo.
  #[inline]
  pub(crate) fn is_letter(ch: char) -> bool {
    if ch.is_ascii() {
      return ch.is_ascii_alphabetic();
    }
    GeneralCategoryGroup::Letter.contains(maps::general_category().get(ch))
  }

  /// Tests for Unicode decimal digits (general category Nd).
  #[inline]
  pub(crate) fn is_digit(ch: char) -> bool {
    if ch.is_ascii() {
      return ch.is_ascii_digit();
    }
    maps::general_category().get(ch) == GeneralCategory::DecimalNumber
  }

  /// Numeric value of a decimal digit previously checked by `is_digit`.
  #[inline]
  pub(crate) fn get_numeric_value(ch: char) -> u8 {
    if ch.is_ascii() {
      return ch as u8 - b'0';
    }
    // ICU4X exposes Nd ranges. Adjacent sets of ten (e.g. mathematical
    // digits) share a single range, so restart the value after every ten.
    static STARTS: LazyLock<Box<[u32]>> = LazyLock::new(|| {
      maps::general_category()
        .iter_ranges_for_value(GeneralCategory::DecimalNumber)
        .map(|range| *range.start())
        .collect()
    });
    let cp = ch as u32;
    let starts = &*STARTS;
    let end = starts.partition_point(|&start| start <= cp);
    ((cp - starts[end - 1]) % 10) as u8
  }

  /// Returns the digit value in radix 2 through 36 using the single UTF-16 unit rules of
  /// `Character.digit`. A supplementary scalar cannot supply a digit in this form, even when its
  /// Unicode category is decimal digit.
  #[inline]
  pub(crate) fn digit(ch: char, radix: u32) -> Option<u32> {
    if ch.is_ascii() {
      return ch.to_digit(radix);
    }
    if ch.len_utf16() != 1 {
      return None;
    }
    if Self::is_digit(ch) {
      let value = u32::from(Self::get_numeric_value(ch));
      return (value < radix).then_some(value);
    }
    // Fullwidth Latin letters are valid in radices above ten.
    if ('Ａ'..='Ｚ').contains(&ch) || ('ａ'..='ｚ').contains(&ch) {
      return char::from_u32(ch as u32 - 0xfee0)?.to_digit(radix);
    }
    None
  }

  /// Maps one character to its simple lowercase equivalent without expanding the term.
  #[inline]
  pub(crate) fn to_lower_case(ch: char) -> char {
    if ch < '\u{C0}' {
      return ch.to_ascii_lowercase();
    }
    CASE_MAPPER.simple_lowercase(ch)
  }

  /// Maps one character to its simple uppercase equivalent without expanding the term.
  #[inline]
  pub(crate) fn to_upper_case(ch: char) -> char {
    if ch.is_ascii() {
      return ch.to_ascii_uppercase();
    }
    CASE_MAPPER.simple_uppercase(ch)
  }
}
