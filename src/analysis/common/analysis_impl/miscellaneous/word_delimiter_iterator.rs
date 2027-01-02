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
use icu_properties::{GeneralCategory, GeneralCategoryGroup, maps};
use std::sync::{Arc, LazyLock};

/// Lowercase letter bit.
pub const LOWER: u8 = 0x01;
/// Uppercase letter bit.
pub const UPPER: u8 = 0x02;
/// Numeric character bit.
pub const DIGIT: u8 = 0x04;
/// A delimiter separates parts and contributes no text to them.
pub const SUBWORD_DELIM: u8 = 0x08;
/// Mask accepting either letter case. A character with both bits can join either case.
pub const ALPHA: u8 = LOWER | UPPER;
/// Mask for characters that can continue a letter or number run.
pub const ALPHANUM: u8 = ALPHA | DIGIT;
/// Sentinel returned by [`WordDelimiterIterator::next`] after the last part.
pub const DONE: usize = usize::MAX;

/// The default Latin-1 table uses case and decimal properties. A custom table
/// instead initializes unspecified entries from the full general category.
pub static DEFAULT_WORD_DELIM_TABLE: LazyLock<Arc<[u8]>> = LazyLock::new(|| {
  (0..=u8::MAX)
    .map(|i| {
      let c = char::from(i);
      if c.is_lowercase() {
        LOWER
      } else if c.is_uppercase() {
        UPPER
      } else if c.is_ascii_digit() {
        DIGIT
      } else {
        SUBWORD_DELIM
      }
    })
    .collect()
});

/// Locates subwords within a token. Call [`Self::set_text`] once and pass the same characters to
/// each call to [`Self::next`]. The iterator stores indices so a filter can move the text from
/// shared attributes into its own saved buffer between calls.
pub struct WordDelimiterIterator {
  start_bounds: usize,
  end_bounds: usize,
  // Inclusive start and exclusive end of the slice in Rust characters.
  pub(super) current: usize,
  pub(super) end: usize,
  // The same boundaries measured in UTF-16 units from the start of the input token.
  pub(super) start_offset: i32,
  pub(super) end_offset: i32,
  // The final possessive lies inside the trimmed bounds but outside the last part.
  has_final_possessive: bool,
  split_on_case_change: bool,
  split_on_numerics: bool,
  stem_english_possessive: bool,
  char_type_table: Arc<[u8]>,
  // Skip a possessive identified at the end of the preceding part on the next advance.
  skip_possessive: bool,
  first_type: u8,
}
impl WordDelimiterIterator {
  /// Uses the supplied character type table and chooses whether to break at case or numeric
  /// boundaries and strip English possessive endings. Characters beyond the table use the
  /// fallback classification.
  pub fn new(
    char_type_table: Arc<[u8]>,
    split_on_case_change: bool,
    split_on_numerics: bool,
    stem_english_possessive: bool,
  ) -> Self {
    Self {
      start_bounds: 0,
      end_bounds: 0,
      current: 0,
      end: 0,
      start_offset: 0,
      end_offset: 0,
      has_final_possessive: false,
      split_on_case_change,
      split_on_numerics,
      stem_english_possessive,
      char_type_table,
      skip_possessive: false,
      first_type: 0,
    }
  }
  /// Formats the current part, its UTF-16 offset range and type for diagnostics.
  pub fn to_string(&self, text: &[char]) -> String {
    if self.end == DONE {
      return "DONE".to_owned();
    }
    format!(
      "{} [{}-{}] type={:#x}",
      text[self.current..self.end].iter().collect::<String>(),
      self.start_offset,
      self.end_offset,
      self.type_()
    )
  }
  /// Advances over delimiters to the next part and returns its exclusive end index in `text`, or
  /// [`DONE`] if the token is exhausted.
  pub fn next(&mut self, text: &[char]) -> usize {
    self.current = self.end;
    if self.current == DONE {
      return DONE;
    }
    self.start_offset = self.end_offset;
    // The apostrophe and s each occupy one scalar and one UTF-16 unit. Skip them only after the
    // caller has consumed the preceding part.
    if self.skip_possessive {
      self.current += 2;
      self.start_offset += 2;
      self.skip_possessive = false;
    }
    let mut last_type = 0;
    // Skip leading and intervening delimiters while tracking their original UTF-16 widths.
    while self.current < self.end_bounds {
      let ch = text[self.current];
      last_type = self.char_type(ch);
      if !Self::is_subword_delim(last_type) {
        break;
      }
      self.current += 1;
      self.start_offset += ch.len_utf16() as i32;
    }
    if self.current >= self.end_bounds {
      self.end = DONE;
      return DONE;
    }
    self.first_type = last_type;
    self.end = self.current + 1;
    self.end_offset = self.start_offset + text[self.current].len_utf16() as i32;
    while self.end < self.end_bounds {
      let ch = text[self.end];
      let ty = self.char_type(ch);
      if self.is_break(last_type, ty) {
        break;
      }
      last_type = ty;
      self.end += 1;
      self.end_offset += ch.len_utf16() as i32;
    }
    // Detect the suffix now but leave both end coordinates at the end of the word itself.
    if self.end + 1 < self.end_bounds && self.ends_with_possessive(text, self.end + 2) {
      self.skip_possessive = true;
    }
    self.end
  }
  /// Returns the type of the first character of this part, combining both letter cases into
  /// [`ALPHA`]. Returns zero after [`DONE`].
  pub fn type_(&self) -> u8 {
    if self.end == DONE {
      return 0;
    }
    // Both lowercase and uppercase start an alphabetic subword.
    if self.first_type == LOWER || self.first_type == UPPER {
      ALPHA
    } else {
      self.first_type
    }
  }
  /// Resets all boundaries for a new term. The first call to [`Self::next`] finds the first part.
  pub fn set_text(&mut self, text: &[char]) {
    self.end_bounds = text.len();
    self.current = 0;
    self.start_bounds = 0;
    self.end = 0;
    self.end_offset = 0;
    self.start_offset = 0;
    self.skip_possessive = false;
    self.has_final_possessive = false;
    self.set_bounds(text);
  }
  #[inline]
  fn is_break(&self, last_type: u8, ty: u8) -> bool {
    // A shared type bit keeps two characters together. For example, a combining mark can follow a
    // letter of either case.
    if ty & last_type != 0 {
      return false;
    }
    // Ignore changes between letters if case isn't considered.
    if !self.split_on_case_change && Self::is_alpha(last_type) && Self::is_alpha(ty) {
      return false;
    }
    // Do not split an uppercase letter followed by another letter.
    if Self::is_upper(last_type) && Self::is_alpha(ty) {
      return false;
    }
    // When numeric splitting is disabled, adjacent letters and numbers can share a part.
    if !self.split_on_numerics
      && ((Self::is_alpha(last_type) && Self::is_digit(ty))
        || (Self::is_digit(last_type) && Self::is_alpha(ty)))
    {
      return false;
    }
    true
  }
  /// Whether the current part covers the whole term after trimming delimiters and any recognized
  /// final possessive.
  pub fn is_single_word(&self) -> bool {
    let end = if self.has_final_possessive {
      self.end_bounds - 2
    } else {
      self.end_bounds
    };
    self.current == self.start_bounds && self.end == end
  }
  // Trim delimiters from both ends for the single-word check. Keep indices relative to the
  // original term.
  fn set_bounds(&mut self, text: &[char]) {
    while self.start_bounds < text.len()
      && Self::is_subword_delim(self.char_type(text[self.start_bounds]))
    {
      self.start_bounds += 1
    }
    while self.end_bounds > self.start_bounds
      && Self::is_subword_delim(self.char_type(text[self.end_bounds - 1]))
    {
      self.end_bounds -= 1
    }
    self.has_final_possessive = self.ends_with_possessive(text, self.end_bounds);
    self.current = self.start_bounds;
  }
  // Recognize `'s` or `'S` only after a letter and immediately before a delimiter or the trimmed
  // end of the token.
  fn ends_with_possessive(&self, text: &[char], pos: usize) -> bool {
    self.stem_english_possessive
      && pos > 2
      && text[pos - 2] == '\''
      && text[pos - 1].eq_ignore_ascii_case(&'s')
      && Self::is_alpha(self.char_type(text[pos - 3]))
      && (pos == self.end_bounds || Self::is_subword_delim(self.char_type(text[pos])))
  }
  #[inline]
  fn char_type(&self, ch: char) -> u8 {
    if let Some(&ty) = self.char_type_table.get(ch as usize) {
      return ty;
    }
    // Both UTF-16 surrogates would be classified as ALPHANUM. Keep the scalar intact and assign
    // the same mask when the table has no explicit entry.
    if ch.len_utf16() > 1 {
      return ALPHANUM;
    }
    Self::get_type(ch)
  }
  /// Classifies a Unicode scalar by general category. Marks and uncased letters join alphabetic
  /// runs, numbers receive the digit bit and other characters delimit parts.
  pub fn get_type(ch: char) -> u8 {
    let category = maps::general_category().get(ch);
    if category == GeneralCategory::UppercaseLetter {
      UPPER
    } else if category == GeneralCategory::LowercaseLetter {
      LOWER
    } else if GeneralCategoryGroup::Letter.contains(category)
      || GeneralCategoryGroup::Mark.contains(category)
    {
      ALPHA
    } else if GeneralCategoryGroup::Number.contains(category) {
      DIGIT
    } else {
      SUBWORD_DELIM
    }
  }
  /// Whether the mask includes either letter case.
  #[inline]
  pub fn is_alpha(ty: u8) -> bool {
    ty & ALPHA != 0
  }
  /// Whether the mask includes the numeric bit.
  #[inline]
  pub fn is_digit(ty: u8) -> bool {
    ty & DIGIT != 0
  }
  /// Whether the mask designates a delimiter.
  #[inline]
  pub fn is_subword_delim(ty: u8) -> bool {
    ty & SUBWORD_DELIM != 0
  }
  /// Whether the mask includes the uppercase bit.
  #[inline]
  pub fn is_upper(ty: u8) -> bool {
    ty & UPPER != 0
  }
}
