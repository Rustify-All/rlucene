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
use super::formatter::Formatter;
use super::token_group::TokenGroup;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::borrow::Cow;

/// Formats text with different color intensity depending on the score of the term.
pub struct GradientFormatter {
  max_score: f32,

  fg_r_min: i32,
  fg_g_min: i32,
  fg_b_min: i32,
  fg_r_max: i32,
  fg_g_max: i32,
  fg_b_max: i32,

  pub(super) highlight_foreground: bool,

  bg_r_min: i32,
  bg_g_min: i32,
  bg_b_min: i32,
  bg_r_max: i32,
  bg_g_max: i32,
  bg_b_max: i32,

  pub(super) highlight_background: bool,
}

impl GradientFormatter {
  /// Sets the color range for the IDF scores.
  ///
  /// Scores at or above `max_score` are displayed with the maximum color.
  /// [`QueryScorer::get_max_term_weight`](super::query_scorer::QueryScorer::get_max_term_weight)
  /// can be used to calibrate the scoring scale.
  ///
  /// - `min_foreground_color` and `min_background_color` are the hex colors
  ///   for an IDF score of zero, for example `#FFFFFF` (white).
  /// - `max_foreground_color` and `max_background_color` are the hex colors
  ///   for the highest IDF scores, for example `#000000` (black).
  ///
  /// Use `None` for both endpoints to omit the foreground or background color.
  pub fn new(
    max_score: f32,
    min_foreground_color: Option<&str>,
    max_foreground_color: Option<&str>,
    min_background_color: Option<&str>,
    max_background_color: Option<&str>,
  ) -> Result<Self> {
    // Color component offsets count UTF-16 units. An unpaired surrogate in a color
    // component must fail the same digit check as any other non-hex character.
    let component = |color: &str, start: usize, end: usize| {
      if color.is_ascii() {
        return Self::hex_to_int(&color[start..end]);
      }
      let hex: String = color
        .encode_utf16()
        .skip(start)
        .take(end - start)
        .map(|unit| char::from_u32(u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
      Self::hex_to_int(&hex)
    };

    let mut formatter = Self {
      max_score: 0.0,
      fg_r_min: 0,
      fg_g_min: 0,
      fg_b_min: 0,
      fg_r_max: 0,
      fg_g_max: 0,
      fg_b_max: 0,
      highlight_foreground: false,
      bg_r_min: 0,
      bg_g_min: 0,
      bg_b_min: 0,
      bg_r_max: 0,
      bg_g_max: 0,
      bg_b_max: 0,
      highlight_background: false,
    };
    if let (Some(min_foreground_color), Some(max_foreground_color)) =
      (min_foreground_color, max_foreground_color)
    {
      formatter.highlight_foreground = true;
      if min_foreground_color.encode_utf16().count() != 7 {
        return Err(LuceneError::illegal_argument(
          "minForegroundColor is not 7 bytes long eg a hex RGB value such as #FFFFFF",
        ));
      }
      if max_foreground_color.encode_utf16().count() != 7 {
        return Err(LuceneError::illegal_argument(
          "minForegroundColor is not 7 bytes long eg a hex RGB value such as #FFFFFF",
        ));
      }
      formatter.fg_r_min = component(min_foreground_color, 1, 3)?;
      formatter.fg_g_min = component(min_foreground_color, 3, 5)?;
      formatter.fg_b_min = component(min_foreground_color, 5, 7)?;

      formatter.fg_r_max = component(max_foreground_color, 1, 3)?;
      formatter.fg_g_max = component(max_foreground_color, 3, 5)?;
      formatter.fg_b_max = component(max_foreground_color, 5, 7)?;
    }

    if let (Some(min_background_color), Some(max_background_color)) =
      (min_background_color, max_background_color)
    {
      formatter.highlight_background = true;
      if min_background_color.encode_utf16().count() != 7 {
        return Err(LuceneError::illegal_argument(
          "minBackgroundColor is not 7 bytes long eg a hex RGB value such as #FFFFFF",
        ));
      }
      if max_background_color.encode_utf16().count() != 7 {
        return Err(LuceneError::illegal_argument(
          "minBackgroundColor is not 7 bytes long eg a hex RGB value such as #FFFFFF",
        ));
      }
      formatter.bg_r_min = component(min_background_color, 1, 3)?;
      formatter.bg_g_min = component(min_background_color, 3, 5)?;
      formatter.bg_b_min = component(min_background_color, 5, 7)?;

      formatter.bg_r_max = component(max_background_color, 1, 3)?;
      formatter.bg_g_max = component(max_background_color, 3, 5)?;
      formatter.bg_b_max = component(max_background_color, 5, 7)?;
    }
    // self.corpus_reader = corpus_reader;
    formatter.max_score = max_score;
    // The supplied maximum score is sufficient to scale colors without a document count.
    Ok(formatter)
  }
}

impl Formatter for GradientFormatter {
  fn highlight_term<'a>(
    &mut self,
    original_text: &'a str,
    token_group: &TokenGroup,
  ) -> Cow<'a, str> {
    if token_group.get_total_score() == 0.0 {
      return Cow::Borrowed(original_text);
    }
    let score = token_group.get_total_score();
    if score == 0.0 {
      return Cow::Borrowed(original_text);
    }
    let mut sb = String::new();
    sb.push_str("<font ");
    if self.highlight_foreground {
      sb.push_str("color=\"");
      sb.push_str(&self.get_foreground_color_string(score));
      sb.push_str("\" ");
    }
    if self.highlight_background {
      sb.push_str("bgcolor=\"");
      sb.push_str(&self.get_background_color_string(score));
      sb.push_str("\" ");
    }
    sb.push('>');
    sb.push_str(original_text);
    sb.push_str("</font>");
    Cow::Owned(sb)
  }
}

impl GradientFormatter {
  pub(super) fn get_foreground_color_string(&self, score: f32) -> String {
    let r_val = self.get_color_val(self.fg_r_min, self.fg_r_max, score);
    let g_val = self.get_color_val(self.fg_g_min, self.fg_g_max, score);
    let b_val = self.get_color_val(self.fg_b_min, self.fg_b_max, score);
    let mut sb = String::with_capacity(7);
    sb.push('#');
    sb.extend(Self::int_to_hex(r_val));
    sb.extend(Self::int_to_hex(g_val));
    sb.extend(Self::int_to_hex(b_val));
    sb
  }

  pub(super) fn get_background_color_string(&self, score: f32) -> String {
    let r_val = self.get_color_val(self.bg_r_min, self.bg_r_max, score);
    let g_val = self.get_color_val(self.bg_g_min, self.bg_g_max, score);
    let b_val = self.get_color_val(self.bg_b_min, self.bg_b_max, score);
    let mut sb = String::with_capacity(7);
    sb.push('#');
    sb.extend(Self::int_to_hex(r_val));
    sb.extend(Self::int_to_hex(g_val));
    sb.extend(Self::int_to_hex(b_val));
    sb
  }

  fn get_color_val(&self, color_min: i32, color_max: i32, score: f32) -> i32 {
    if color_min == color_max {
      return color_min;
    }
    let scale = (color_min - color_max).abs() as f32;
    let rel_score_percent = CoreHelper::min_f32(self.max_score, score) / self.max_score;
    let col_score = scale * rel_score_percent;
    color_min.min(color_max).wrapping_add(col_score as i32)
  }

  const HEX_DIGITS: [char; 16] = [
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'A', 'B', 'C', 'D', 'E', 'F',
  ];

  fn int_to_hex(i: i32) -> [char; 2] {
    [
      Self::HEX_DIGITS[((i & 0xF0) >> 4) as usize],
      Self::HEX_DIGITS[(i & 0x0F) as usize],
    ]
  }

  /// Converts a hex string into an integer. [`i32::from_str_radix`] assumes
  /// nonnegative input unless preceded by a minus sign. This method reads
  /// two's complement instead. Eight hex digits can therefore restore a
  /// negative `i32` written with `format!("{x:X}")`. A signed representation
  /// such as `-FF` is invalid.
  ///
  /// Accepts up to 16 UTF-16 code units of upper- or lowercase hex digits
  /// (`0-9`, `a-f`, `A-F` and their supported Unicode equivalents). Returns a
  /// number format error for longer strings or invalid digits.
  pub fn hex_to_int(hex: &str) -> Result<i32> {
    let len = hex.encode_utf16().count();
    if len > 16 {
      return Err(LuceneError::number_format(""));
    }

    let mut l = 0;
    for unit in hex.encode_utf16() {
      l <<= 4;
      let c = Self::hex_digit(unit).ok_or_else(|| LuceneError::number_format(""))?;
      l |= c;
    }
    Ok(l)
  }

  // Character.digit(char, 16) also accepts fullwidth letters and
  // decimal digits from every digit set in the basic multilingual plane.
  fn hex_digit(unit: u16) -> Option<i32> {
    match unit {
      0..=0x7f => char::from(unit as u8)
        .to_digit(16)
        .map(|digit| digit as i32),
      0xff21..=0xff26 => Some(i32::from(unit - 0xff21) + 10),
      0xff41..=0xff46 => Some(i32::from(unit - 0xff41) + 10),
      _ => [
        0x0660, 0x06f0, 0x07c0, 0x0966, 0x09e6, 0x0a66, 0x0ae6, 0x0b66, 0x0be6, 0x0c66, 0x0ce6,
        0x0d66, 0x0de6, 0x0e50, 0x0ed0, 0x0f20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0,
        0x1a80, 0x1a90, 0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0,
        0xaa50, 0xabf0, 0xff10,
      ]
      .into_iter()
      .find_map(|zero| unit.checked_sub(zero).filter(|digit| *digit < 10))
      .map(i32::from),
    }
  }
}
