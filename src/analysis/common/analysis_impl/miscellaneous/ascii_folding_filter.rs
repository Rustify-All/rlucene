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
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes, State};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Folds selected non-ASCII letters, numbers and symbols to ASCII, for example `à` to `a`.
/// Characters without an entry pass through unchanged. One input character expands to at most
/// four output characters.
///
/// The table covers characters with ASCII equivalents in the following Unicode blocks.
///
/// - [C1 Controls and Latin-1 Supplement](https://www.unicode.org/charts/PDF/U0080.pdf)
/// - [Latin Extended-A](https://www.unicode.org/charts/PDF/U0100.pdf)
/// - [Latin Extended-B](https://www.unicode.org/charts/PDF/U0180.pdf)
/// - [Latin Extended Additional](https://www.unicode.org/charts/PDF/U1E00.pdf)
/// - [Latin Extended-C](https://www.unicode.org/charts/PDF/U2C60.pdf)
/// - [Latin Extended-D](https://www.unicode.org/charts/PDF/UA720.pdf)
/// - [IPA Extensions](https://www.unicode.org/charts/PDF/U0250.pdf)
/// - [Phonetic Extensions](https://www.unicode.org/charts/PDF/U1D00.pdf)
/// - [Phonetic Extensions Supplement](https://www.unicode.org/charts/PDF/U1D80.pdf)
/// - [General Punctuation](https://www.unicode.org/charts/PDF/U2000.pdf)
/// - [Superscripts and Subscripts](https://www.unicode.org/charts/PDF/U2070.pdf)
/// - [Enclosed Alphanumerics](https://www.unicode.org/charts/PDF/U2460.pdf)
/// - [Dingbats](https://www.unicode.org/charts/PDF/U2700.pdf)
/// - [Supplemental Punctuation](https://www.unicode.org/charts/PDF/U2E00.pdf)
/// - [Alphabetic Presentation Forms](https://www.unicode.org/charts/PDF/UFB00.pdf)
/// - [Halfwidth and Fullwidth Forms](https://www.unicode.org/charts/PDF/UFF00.pdf)
///
/// See also [Latin characters in
/// Unicode](https://en.wikipedia.org/wiki/Latin_characters_in_Unicode).
pub struct ASCIIFoldingFilter<T> {
  base: TokenFilterBase<T>,
  preserve_original: bool,
  output: Vec<char>,
  output_pos: usize,
  state: Option<State>,
}

impl<T: TokenStream<Attrs = Attributes>> ASCIIFoldingFilter<T> {
  /// Emits only the folded token.
  pub fn new(input: T) -> Self {
    Self::with_preserve_original(input, false)
  }

  /// Folds tokens from `input`. With `preserve_original` enabled, a changed token is followed by
  /// its original form with position increment zero. Unchanged tokens are emitted only once.
  pub fn with_preserve_original(mut input: T, preserve_original: bool) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::PositionIncrement]);
    Self {
      base: TokenFilterBase::new(input),
      preserve_original,
      output: vec!['\0'; 512],
      output_pos: 0,
      state: None,
    }
  }

  /// Returns whether the original token is preserved.
  pub fn is_preserve_original(&self) -> bool {
    self.preserve_original
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenStream for ASCIIFoldingFilter<T> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if let Some(state) = &self.state {
      debug_assert!(
        self.preserve_original,
        "state should only be captured if preserveOriginal is true"
      );
      let att = self.base.get_attribute_source_mut();
      att.restore_state(Some(state))?;
      att.set_position_increment(0)?;
      self.state = None;
      return Ok(true);
    }
    if self.base.input.increment_token()? {
      // Return ASCII tokens as-is, without touching the output buffer.
      let att = self.base.get_attribute_source();
      let (length, buffer) = att.char_term_buffer()?;
      let input = &buffer[..length];
      if input.iter().any(|c| !c.is_ascii()) {
        self.output_pos = Self::fold_into_buffer(
          input,
          att,
          &mut self.output,
          self.preserve_original,
          &mut self.state,
        )?;
        self
          .base
          .get_attribute_source_mut()
          .copy_buffer(&self.output, 0, self.output_pos)?;
      }
      Ok(true)
    } else {
      Ok(false)
    }
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.state = None;
    Ok(())
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn get_attribute_source(&self) -> &Attributes {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.get_attribute_source_mut()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
}

impl<T: TokenStream<Attrs = Attributes>> ASCIIFoldingFilter<T> {
  /// Folds the first `length` characters into this filter's reusable buffer.
  /// If folding changes the term, optionally save its attributes for the next token.
  pub fn fold_to_ascii(&mut self, input: &[char], length: usize) -> Result<()> {
    self.output_pos = Self::fold_into_buffer(
      &input[..length],
      self.base.get_attribute_source(),
      &mut self.output,
      self.preserve_original,
      &mut self.state,
    )?;
    Ok(())
  }

  // The input may be borrowed directly from the current token's attributes.
  fn fold_into_buffer(
    input: &[char],
    att: &Attributes,
    output: &mut Vec<char>,
    preserve_original: bool,
    state: &mut Option<State>,
  ) -> Result<usize> {
    // Allow for four ASCII characters per input character, including expansions such as `(10)`.
    let max_size_needed = 4 * input.len();
    if output.len() < max_size_needed {
      output.resize(
        ArrayUtil::oversize(max_size_needed, size_of::<char>())?,
        '\0',
      );
    }
    let output_pos = Self::fold_to_ascii_range(input, 0, output, 0, input.len());
    if preserve_original && Self::need_to_preserve(input, &output[..output_pos]) {
      *state = att.capture_state()?;
    }
    Ok(output_pos)
  }

  // A different length or any changed character warrants saving the original token.
  fn need_to_preserve(input: &[char], output: &[char]) -> bool {
    input != output
  }

  /// Folds `length` characters starting at `input_pos` into `output` starting at `output_pos`.
  /// Reserve four output slots per input character. Returns the first unwritten output index.
  pub fn fold_to_ascii_range(
    input: &[char],
    input_pos: usize,
    output: &mut [char],
    mut output_pos: usize,
    length: usize,
  ) -> usize {
    for &c in &input[input_pos..input_pos + length] {
      // Characters outside the covered BMP ranges pass through unchanged.
      if c.is_ascii() || c as u32 > 0xffff {
        output[output_pos] = c;
        output_pos += 1;
      } else {
        let code = c as usize;
        let page = FOLDINGS.pages[code >> 8] as usize;
        let id = FOLDINGS.blocks[page][code & 255];
        if id == 0 {
          output[output_pos] = c;
          output_pos += 1;
        } else {
          for &byte in FOLDINGS.replacements[id as usize] {
            output[output_pos] = char::from(byte);
            output_pos += 1;
          }
        }
      }
    }
    output_pos
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenFilter for ASCIIFoldingFilter<T> {}

impl<T: TokenStream> Closeable for ASCIIFoldingFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

// Two levels of lookup cover the 14 populated BMP pages. Page zero and replacement zero denote an
// unchanged character. Build the indices at compile time in rule order.
struct Foldings {
  pages: [u8; 256],
  blocks: [[u8; 256]; 15],
  replacements: [&'static [u8]; 230],
}

impl Foldings {
  const fn new(rules: &[(&[char], &'static [u8])]) -> Self {
    let mut result = Self {
      pages: [0; 256],
      blocks: [[0; 256]; 15],
      replacements: [b""; 230],
    };
    let mut page_count = 0;
    let mut i = 0;
    while i < rules.len() {
      let (chars, replacement) = rules[i];
      assert!(replacement.len() <= 4);
      result.replacements[i + 1] = replacement;
      let mut j = 0;
      while j < chars.len() {
        let c = chars[j] as usize;
        let page = &mut result.pages[c >> 8];
        if *page == 0 {
          page_count += 1;
          *page = page_count;
        }
        let entry = &mut result.blocks[*page as usize][c & 255];
        assert!(*entry == 0);
        *entry = (i + 1) as u8;
        j += 1;
      }
      i += 1;
    }
    result
  }
}

// Each group maps all listed characters to one ASCII byte string. Names below follow the
// characters in source order.
static FOLDINGS: Foldings = Foldings::new(&[
  // À  LATIN CAPITAL LETTER A WITH GRAVE
  // Á  LATIN CAPITAL LETTER A WITH ACUTE
  // Â  LATIN CAPITAL LETTER A WITH CIRCUMFLEX
  // Ã  LATIN CAPITAL LETTER A WITH TILDE
  // Ä  LATIN CAPITAL LETTER A WITH DIAERESIS
  // Å  LATIN CAPITAL LETTER A WITH RING ABOVE
  // Ā  LATIN CAPITAL LETTER A WITH MACRON
  // Ă  LATIN CAPITAL LETTER A WITH BREVE
  // Ą  LATIN CAPITAL LETTER A WITH OGONEK
  // Ə  LATIN CAPITAL LETTER SCHWA
  // Ǎ  LATIN CAPITAL LETTER A WITH CARON
  // Ǟ  LATIN CAPITAL LETTER A WITH DIAERESIS AND MACRON
  // Ǡ  LATIN CAPITAL LETTER A WITH DOT ABOVE AND MACRON
  // Ǻ  LATIN CAPITAL LETTER A WITH RING ABOVE AND ACUTE
  // Ȁ  LATIN CAPITAL LETTER A WITH DOUBLE GRAVE
  // Ȃ  LATIN CAPITAL LETTER A WITH INVERTED BREVE
  // Ȧ  LATIN CAPITAL LETTER A WITH DOT ABOVE
  // Ⱥ  LATIN CAPITAL LETTER A WITH STROKE
  // ᴀ  LATIN LETTER SMALL CAPITAL A
  // Ḁ  LATIN CAPITAL LETTER A WITH RING BELOW
  // Ạ  LATIN CAPITAL LETTER A WITH DOT BELOW
  // Ả  LATIN CAPITAL LETTER A WITH HOOK ABOVE
  // Ấ  LATIN CAPITAL LETTER A WITH CIRCUMFLEX AND ACUTE
  // Ầ  LATIN CAPITAL LETTER A WITH CIRCUMFLEX AND GRAVE
  // Ẩ  LATIN CAPITAL LETTER A WITH CIRCUMFLEX AND HOOK ABOVE
  // Ẫ  LATIN CAPITAL LETTER A WITH CIRCUMFLEX AND TILDE
  // Ậ  LATIN CAPITAL LETTER A WITH CIRCUMFLEX AND DOT BELOW
  // Ắ  LATIN CAPITAL LETTER A WITH BREVE AND ACUTE
  // Ằ  LATIN CAPITAL LETTER A WITH BREVE AND GRAVE
  // Ẳ  LATIN CAPITAL LETTER A WITH BREVE AND HOOK ABOVE
  // Ẵ  LATIN CAPITAL LETTER A WITH BREVE AND TILDE
  // Ặ  LATIN CAPITAL LETTER A WITH BREVE AND DOT BELOW
  // Ⓐ  CIRCLED LATIN CAPITAL LETTER A
  // Ａ  FULLWIDTH LATIN CAPITAL LETTER A
  (
    &[
      'À', 'Á', 'Â', 'Ã', 'Ä', 'Å', 'Ā', 'Ă', 'Ą', 'Ə', 'Ǎ', 'Ǟ', 'Ǡ', 'Ǻ', 'Ȁ', 'Ȃ', 'Ȧ', 'Ⱥ',
      'ᴀ', 'Ḁ', 'Ạ', 'Ả', 'Ấ', 'Ầ', 'Ẩ', 'Ẫ', 'Ậ', 'Ắ', 'Ằ', 'Ẳ', 'Ẵ', 'Ặ', 'Ⓐ', 'Ａ',
    ],
    b"A",
  ),
  // à  LATIN SMALL LETTER A WITH GRAVE
  // á  LATIN SMALL LETTER A WITH ACUTE
  // â  LATIN SMALL LETTER A WITH CIRCUMFLEX
  // ã  LATIN SMALL LETTER A WITH TILDE
  // ä  LATIN SMALL LETTER A WITH DIAERESIS
  // å  LATIN SMALL LETTER A WITH RING ABOVE
  // ā  LATIN SMALL LETTER A WITH MACRON
  // ă  LATIN SMALL LETTER A WITH BREVE
  // ą  LATIN SMALL LETTER A WITH OGONEK
  // ǎ  LATIN SMALL LETTER A WITH CARON
  // ǟ  LATIN SMALL LETTER A WITH DIAERESIS AND MACRON
  // ǡ  LATIN SMALL LETTER A WITH DOT ABOVE AND MACRON
  // ǻ  LATIN SMALL LETTER A WITH RING ABOVE AND ACUTE
  // ȁ  LATIN SMALL LETTER A WITH DOUBLE GRAVE
  // ȃ  LATIN SMALL LETTER A WITH INVERTED BREVE
  // ȧ  LATIN SMALL LETTER A WITH DOT ABOVE
  // ɐ  LATIN SMALL LETTER TURNED A
  // ə  LATIN SMALL LETTER SCHWA
  // ɚ  LATIN SMALL LETTER SCHWA WITH HOOK
  // ᶏ  LATIN SMALL LETTER A WITH RETROFLEX HOOK
  // ᶕ  LATIN SMALL LETTER SCHWA WITH RETROFLEX HOOK
  // ḁ  LATIN SMALL LETTER A WITH RING BELOW
  // ẚ  LATIN SMALL LETTER A WITH RIGHT HALF RING
  // ạ  LATIN SMALL LETTER A WITH DOT BELOW
  // ả  LATIN SMALL LETTER A WITH HOOK ABOVE
  // ấ  LATIN SMALL LETTER A WITH CIRCUMFLEX AND ACUTE
  // ầ  LATIN SMALL LETTER A WITH CIRCUMFLEX AND GRAVE
  // ẩ  LATIN SMALL LETTER A WITH CIRCUMFLEX AND HOOK ABOVE
  // ẫ  LATIN SMALL LETTER A WITH CIRCUMFLEX AND TILDE
  // ậ  LATIN SMALL LETTER A WITH CIRCUMFLEX AND DOT BELOW
  // ắ  LATIN SMALL LETTER A WITH BREVE AND ACUTE
  // ằ  LATIN SMALL LETTER A WITH BREVE AND GRAVE
  // ẳ  LATIN SMALL LETTER A WITH BREVE AND HOOK ABOVE
  // ẵ  LATIN SMALL LETTER A WITH BREVE AND TILDE
  // ặ  LATIN SMALL LETTER A WITH BREVE AND DOT BELOW
  // ₐ  LATIN SUBSCRIPT SMALL LETTER A
  // ₔ  LATIN SUBSCRIPT SMALL LETTER SCHWA
  // ⓐ  CIRCLED LATIN SMALL LETTER A
  // ⱥ  LATIN SMALL LETTER A WITH STROKE
  // Ɐ  LATIN CAPITAL LETTER TURNED A
  // ａ  FULLWIDTH LATIN SMALL LETTER A
  (
    &[
      'à', 'á', 'â', 'ã', 'ä', 'å', 'ā', 'ă', 'ą', 'ǎ', 'ǟ', 'ǡ', 'ǻ', 'ȁ', 'ȃ', 'ȧ', 'ɐ', 'ə',
      'ɚ', 'ᶏ', 'ᶕ', 'ḁ', 'ẚ', 'ạ', 'ả', 'ấ', 'ầ', 'ẩ', 'ẫ', 'ậ', 'ắ', 'ằ', 'ẳ', 'ẵ', 'ặ', 'ₐ',
      'ₔ', 'ⓐ', 'ⱥ', 'Ɐ', 'ａ',
    ],
    b"a",
  ),
  // Ꜳ  LATIN CAPITAL LETTER AA
  (&['Ꜳ'], b"AA"),
  // Æ  LATIN CAPITAL LETTER AE
  // Ǣ  LATIN CAPITAL LETTER AE WITH MACRON
  // Ǽ  LATIN CAPITAL LETTER AE WITH ACUTE
  // ᴁ  LATIN LETTER SMALL CAPITAL AE
  (&['Æ', 'Ǣ', 'Ǽ', 'ᴁ'], b"AE"),
  // Ꜵ  LATIN CAPITAL LETTER AO
  (&['Ꜵ'], b"AO"),
  // Ꜷ  LATIN CAPITAL LETTER AU
  (&['Ꜷ'], b"AU"),
  // Ꜹ  LATIN CAPITAL LETTER AV
  // Ꜻ  LATIN CAPITAL LETTER AV WITH HORIZONTAL BAR
  (&['Ꜹ', 'Ꜻ'], b"AV"),
  // Ꜽ  LATIN CAPITAL LETTER AY
  (&['Ꜽ'], b"AY"),
  // ⒜  PARENTHESIZED LATIN SMALL LETTER A
  (&['⒜'], b"(a)"),
  // ꜳ  LATIN SMALL LETTER AA
  (&['ꜳ'], b"aa"),
  // æ  LATIN SMALL LETTER AE
  // ǣ  LATIN SMALL LETTER AE WITH MACRON
  // ǽ  LATIN SMALL LETTER AE WITH ACUTE
  // ᴂ  LATIN SMALL LETTER TURNED AE
  (&['æ', 'ǣ', 'ǽ', 'ᴂ'], b"ae"),
  // ꜵ  LATIN SMALL LETTER AO
  (&['ꜵ'], b"ao"),
  // ꜷ  LATIN SMALL LETTER AU
  (&['ꜷ'], b"au"),
  // ꜹ  LATIN SMALL LETTER AV
  // ꜻ  LATIN SMALL LETTER AV WITH HORIZONTAL BAR
  (&['ꜹ', 'ꜻ'], b"av"),
  // ꜽ  LATIN SMALL LETTER AY
  (&['ꜽ'], b"ay"),
  // Ɓ  LATIN CAPITAL LETTER B WITH HOOK
  // Ƃ  LATIN CAPITAL LETTER B WITH TOPBAR
  // Ƀ  LATIN CAPITAL LETTER B WITH STROKE
  // ʙ  LATIN LETTER SMALL CAPITAL B
  // ᴃ  LATIN LETTER SMALL CAPITAL BARRED B
  // Ḃ  LATIN CAPITAL LETTER B WITH DOT ABOVE
  // Ḅ  LATIN CAPITAL LETTER B WITH DOT BELOW
  // Ḇ  LATIN CAPITAL LETTER B WITH LINE BELOW
  // Ⓑ  CIRCLED LATIN CAPITAL LETTER B
  // Ｂ  FULLWIDTH LATIN CAPITAL LETTER B
  (&['Ɓ', 'Ƃ', 'Ƀ', 'ʙ', 'ᴃ', 'Ḃ', 'Ḅ', 'Ḇ', 'Ⓑ', 'Ｂ'], b"B"),
  // ƀ  LATIN SMALL LETTER B WITH STROKE
  // ƃ  LATIN SMALL LETTER B WITH TOPBAR
  // ɓ  LATIN SMALL LETTER B WITH HOOK
  // ᵬ  LATIN SMALL LETTER B WITH MIDDLE TILDE
  // ᶀ  LATIN SMALL LETTER B WITH PALATAL HOOK
  // ḃ  LATIN SMALL LETTER B WITH DOT ABOVE
  // ḅ  LATIN SMALL LETTER B WITH DOT BELOW
  // ḇ  LATIN SMALL LETTER B WITH LINE BELOW
  // ⓑ  CIRCLED LATIN SMALL LETTER B
  // ｂ  FULLWIDTH LATIN SMALL LETTER B
  (&['ƀ', 'ƃ', 'ɓ', 'ᵬ', 'ᶀ', 'ḃ', 'ḅ', 'ḇ', 'ⓑ', 'ｂ'], b"b"),
  // ⒝  PARENTHESIZED LATIN SMALL LETTER B
  (&['⒝'], b"(b)"),
  // Ç  LATIN CAPITAL LETTER C WITH CEDILLA
  // Ć  LATIN CAPITAL LETTER C WITH ACUTE
  // Ĉ  LATIN CAPITAL LETTER C WITH CIRCUMFLEX
  // Ċ  LATIN CAPITAL LETTER C WITH DOT ABOVE
  // Č  LATIN CAPITAL LETTER C WITH CARON
  // Ƈ  LATIN CAPITAL LETTER C WITH HOOK
  // Ȼ  LATIN CAPITAL LETTER C WITH STROKE
  // ʗ  LATIN LETTER STRETCHED C
  // ᴄ  LATIN LETTER SMALL CAPITAL C
  // Ḉ  LATIN CAPITAL LETTER C WITH CEDILLA AND ACUTE
  // Ⓒ  CIRCLED LATIN CAPITAL LETTER C
  // Ｃ  FULLWIDTH LATIN CAPITAL LETTER C
  (
    &['Ç', 'Ć', 'Ĉ', 'Ċ', 'Č', 'Ƈ', 'Ȼ', 'ʗ', 'ᴄ', 'Ḉ', 'Ⓒ', 'Ｃ'],
    b"C",
  ),
  // ç  LATIN SMALL LETTER C WITH CEDILLA
  // ć  LATIN SMALL LETTER C WITH ACUTE
  // ĉ  LATIN SMALL LETTER C WITH CIRCUMFLEX
  // ċ  LATIN SMALL LETTER C WITH DOT ABOVE
  // č  LATIN SMALL LETTER C WITH CARON
  // ƈ  LATIN SMALL LETTER C WITH HOOK
  // ȼ  LATIN SMALL LETTER C WITH STROKE
  // ɕ  LATIN SMALL LETTER C WITH CURL
  // ḉ  LATIN SMALL LETTER C WITH CEDILLA AND ACUTE
  // ↄ  LATIN SMALL LETTER REVERSED C
  // ⓒ  CIRCLED LATIN SMALL LETTER C
  // Ꜿ  LATIN CAPITAL LETTER REVERSED C WITH DOT
  // ꜿ  LATIN SMALL LETTER REVERSED C WITH DOT
  // ｃ  FULLWIDTH LATIN SMALL LETTER C
  (
    &[
      'ç', 'ć', 'ĉ', 'ċ', 'č', 'ƈ', 'ȼ', 'ɕ', 'ḉ', 'ↄ', 'ⓒ', 'Ꜿ', 'ꜿ', 'ｃ',
    ],
    b"c",
  ),
  // ⒞  PARENTHESIZED LATIN SMALL LETTER C
  (&['⒞'], b"(c)"),
  // Ð  LATIN CAPITAL LETTER ETH
  // Ď  LATIN CAPITAL LETTER D WITH CARON
  // Đ  LATIN CAPITAL LETTER D WITH STROKE
  // Ɖ  LATIN CAPITAL LETTER AFRICAN D
  // Ɗ  LATIN CAPITAL LETTER D WITH HOOK
  // Ƌ  LATIN CAPITAL LETTER D WITH TOPBAR
  // ᴅ  LATIN LETTER SMALL CAPITAL D
  // ᴆ  LATIN LETTER SMALL CAPITAL ETH
  // Ḋ  LATIN CAPITAL LETTER D WITH DOT ABOVE
  // Ḍ  LATIN CAPITAL LETTER D WITH DOT BELOW
  // Ḏ  LATIN CAPITAL LETTER D WITH LINE BELOW
  // Ḑ  LATIN CAPITAL LETTER D WITH CEDILLA
  // Ḓ  LATIN CAPITAL LETTER D WITH CIRCUMFLEX BELOW
  // Ⓓ  CIRCLED LATIN CAPITAL LETTER D
  // Ꝺ  LATIN CAPITAL LETTER INSULAR D
  // Ｄ  FULLWIDTH LATIN CAPITAL LETTER D
  (
    &[
      'Ð', 'Ď', 'Đ', 'Ɖ', 'Ɗ', 'Ƌ', 'ᴅ', 'ᴆ', 'Ḋ', 'Ḍ', 'Ḏ', 'Ḑ', 'Ḓ', 'Ⓓ', 'Ꝺ', 'Ｄ',
    ],
    b"D",
  ),
  // ð  LATIN SMALL LETTER ETH
  // ď  LATIN SMALL LETTER D WITH CARON
  // đ  LATIN SMALL LETTER D WITH STROKE
  // ƌ  LATIN SMALL LETTER D WITH TOPBAR
  // ȡ  LATIN SMALL LETTER D WITH CURL
  // ɖ  LATIN SMALL LETTER D WITH TAIL
  // ɗ  LATIN SMALL LETTER D WITH HOOK
  // ᵭ  LATIN SMALL LETTER D WITH MIDDLE TILDE
  // ᶁ  LATIN SMALL LETTER D WITH PALATAL HOOK
  // ᶑ  LATIN SMALL LETTER D WITH HOOK AND TAIL
  // ḋ  LATIN SMALL LETTER D WITH DOT ABOVE
  // ḍ  LATIN SMALL LETTER D WITH DOT BELOW
  // ḏ  LATIN SMALL LETTER D WITH LINE BELOW
  // ḑ  LATIN SMALL LETTER D WITH CEDILLA
  // ḓ  LATIN SMALL LETTER D WITH CIRCUMFLEX BELOW
  // ⓓ  CIRCLED LATIN SMALL LETTER D
  // ꝺ  LATIN SMALL LETTER INSULAR D
  // ｄ  FULLWIDTH LATIN SMALL LETTER D
  (
    &[
      'ð', 'ď', 'đ', 'ƌ', 'ȡ', 'ɖ', 'ɗ', 'ᵭ', 'ᶁ', 'ᶑ', 'ḋ', 'ḍ', 'ḏ', 'ḑ', 'ḓ', 'ⓓ', 'ꝺ', 'ｄ',
    ],
    b"d",
  ),
  // Ǆ  LATIN CAPITAL LETTER DZ WITH CARON
  // Ǳ  LATIN CAPITAL LETTER DZ
  (&['Ǆ', 'Ǳ'], b"DZ"),
  // ǅ  LATIN CAPITAL LETTER D WITH SMALL LETTER Z WITH CARON
  // ǲ  LATIN CAPITAL LETTER D WITH SMALL LETTER Z
  (&['ǅ', 'ǲ'], b"Dz"),
  // ⒟  PARENTHESIZED LATIN SMALL LETTER D
  (&['⒟'], b"(d)"),
  // ȸ  LATIN SMALL LETTER DB DIGRAPH
  (&['ȸ'], b"db"),
  // ǆ  LATIN SMALL LETTER DZ WITH CARON
  // ǳ  LATIN SMALL LETTER DZ
  // ʣ  LATIN SMALL LETTER DZ DIGRAPH
  // ʥ  LATIN SMALL LETTER DZ DIGRAPH WITH CURL
  (&['ǆ', 'ǳ', 'ʣ', 'ʥ'], b"dz"),
  // È  LATIN CAPITAL LETTER E WITH GRAVE
  // É  LATIN CAPITAL LETTER E WITH ACUTE
  // Ê  LATIN CAPITAL LETTER E WITH CIRCUMFLEX
  // Ë  LATIN CAPITAL LETTER E WITH DIAERESIS
  // Ē  LATIN CAPITAL LETTER E WITH MACRON
  // Ĕ  LATIN CAPITAL LETTER E WITH BREVE
  // Ė  LATIN CAPITAL LETTER E WITH DOT ABOVE
  // Ę  LATIN CAPITAL LETTER E WITH OGONEK
  // Ě  LATIN CAPITAL LETTER E WITH CARON
  // Ǝ  LATIN CAPITAL LETTER REVERSED E
  // Ɛ  LATIN CAPITAL LETTER OPEN E
  // Ȅ  LATIN CAPITAL LETTER E WITH DOUBLE GRAVE
  // Ȇ  LATIN CAPITAL LETTER E WITH INVERTED BREVE
  // Ȩ  LATIN CAPITAL LETTER E WITH CEDILLA
  // Ɇ  LATIN CAPITAL LETTER E WITH STROKE
  // ᴇ  LATIN LETTER SMALL CAPITAL E
  // Ḕ  LATIN CAPITAL LETTER E WITH MACRON AND GRAVE
  // Ḗ  LATIN CAPITAL LETTER E WITH MACRON AND ACUTE
  // Ḙ  LATIN CAPITAL LETTER E WITH CIRCUMFLEX BELOW
  // Ḛ  LATIN CAPITAL LETTER E WITH TILDE BELOW
  // Ḝ  LATIN CAPITAL LETTER E WITH CEDILLA AND BREVE
  // Ẹ  LATIN CAPITAL LETTER E WITH DOT BELOW
  // Ẻ  LATIN CAPITAL LETTER E WITH HOOK ABOVE
  // Ẽ  LATIN CAPITAL LETTER E WITH TILDE
  // Ế  LATIN CAPITAL LETTER E WITH CIRCUMFLEX AND ACUTE
  // Ề  LATIN CAPITAL LETTER E WITH CIRCUMFLEX AND GRAVE
  // Ể  LATIN CAPITAL LETTER E WITH CIRCUMFLEX AND HOOK ABOVE
  // Ễ  LATIN CAPITAL LETTER E WITH CIRCUMFLEX AND TILDE
  // Ệ  LATIN CAPITAL LETTER E WITH CIRCUMFLEX AND DOT BELOW
  // Ⓔ  CIRCLED LATIN CAPITAL LETTER E
  // ⱻ  LATIN LETTER SMALL CAPITAL TURNED E
  // Ｅ  FULLWIDTH LATIN CAPITAL LETTER E
  (
    &[
      'È', 'É', 'Ê', 'Ë', 'Ē', 'Ĕ', 'Ė', 'Ę', 'Ě', 'Ǝ', 'Ɛ', 'Ȅ', 'Ȇ', 'Ȩ', 'Ɇ', 'ᴇ', 'Ḕ', 'Ḗ',
      'Ḙ', 'Ḛ', 'Ḝ', 'Ẹ', 'Ẻ', 'Ẽ', 'Ế', 'Ề', 'Ể', 'Ễ', 'Ệ', 'Ⓔ', 'ⱻ', 'Ｅ',
    ],
    b"E",
  ),
  // è  LATIN SMALL LETTER E WITH GRAVE
  // é  LATIN SMALL LETTER E WITH ACUTE
  // ê  LATIN SMALL LETTER E WITH CIRCUMFLEX
  // ë  LATIN SMALL LETTER E WITH DIAERESIS
  // ē  LATIN SMALL LETTER E WITH MACRON
  // ĕ  LATIN SMALL LETTER E WITH BREVE
  // ė  LATIN SMALL LETTER E WITH DOT ABOVE
  // ę  LATIN SMALL LETTER E WITH OGONEK
  // ě  LATIN SMALL LETTER E WITH CARON
  // ǝ  LATIN SMALL LETTER TURNED E
  // ȅ  LATIN SMALL LETTER E WITH DOUBLE GRAVE
  // ȇ  LATIN SMALL LETTER E WITH INVERTED BREVE
  // ȩ  LATIN SMALL LETTER E WITH CEDILLA
  // ɇ  LATIN SMALL LETTER E WITH STROKE
  // ɘ  LATIN SMALL LETTER REVERSED E
  // ɛ  LATIN SMALL LETTER OPEN E
  // ɜ  LATIN SMALL LETTER REVERSED OPEN E
  // ɝ  LATIN SMALL LETTER REVERSED OPEN E WITH HOOK
  // ɞ  LATIN SMALL LETTER CLOSED REVERSED OPEN E
  // ʚ  LATIN SMALL LETTER CLOSED OPEN E
  // ᴈ  LATIN SMALL LETTER TURNED OPEN E
  // ᶒ  LATIN SMALL LETTER E WITH RETROFLEX HOOK
  // ᶓ  LATIN SMALL LETTER OPEN E WITH RETROFLEX HOOK
  // ᶔ  LATIN SMALL LETTER REVERSED OPEN E WITH RETROFLEX HOOK
  // ḕ  LATIN SMALL LETTER E WITH MACRON AND GRAVE
  // ḗ  LATIN SMALL LETTER E WITH MACRON AND ACUTE
  // ḙ  LATIN SMALL LETTER E WITH CIRCUMFLEX BELOW
  // ḛ  LATIN SMALL LETTER E WITH TILDE BELOW
  // ḝ  LATIN SMALL LETTER E WITH CEDILLA AND BREVE
  // ẹ  LATIN SMALL LETTER E WITH DOT BELOW
  // ẻ  LATIN SMALL LETTER E WITH HOOK ABOVE
  // ẽ  LATIN SMALL LETTER E WITH TILDE
  // ế  LATIN SMALL LETTER E WITH CIRCUMFLEX AND ACUTE
  // ề  LATIN SMALL LETTER E WITH CIRCUMFLEX AND GRAVE
  // ể  LATIN SMALL LETTER E WITH CIRCUMFLEX AND HOOK ABOVE
  // ễ  LATIN SMALL LETTER E WITH CIRCUMFLEX AND TILDE
  // ệ  LATIN SMALL LETTER E WITH CIRCUMFLEX AND DOT BELOW
  // ₑ  LATIN SUBSCRIPT SMALL LETTER E
  // ⓔ  CIRCLED LATIN SMALL LETTER E
  // ⱸ  LATIN SMALL LETTER E WITH NOTCH
  // ｅ  FULLWIDTH LATIN SMALL LETTER E
  (
    &[
      'è', 'é', 'ê', 'ë', 'ē', 'ĕ', 'ė', 'ę', 'ě', 'ǝ', 'ȅ', 'ȇ', 'ȩ', 'ɇ', 'ɘ', 'ɛ', 'ɜ', 'ɝ',
      'ɞ', 'ʚ', 'ᴈ', 'ᶒ', 'ᶓ', 'ᶔ', 'ḕ', 'ḗ', 'ḙ', 'ḛ', 'ḝ', 'ẹ', 'ẻ', 'ẽ', 'ế', 'ề', 'ể', 'ễ',
      'ệ', 'ₑ', 'ⓔ', 'ⱸ', 'ｅ',
    ],
    b"e",
  ),
  // ⒠  PARENTHESIZED LATIN SMALL LETTER E
  (&['⒠'], b"(e)"),
  // Ƒ  LATIN CAPITAL LETTER F WITH HOOK
  // Ḟ  LATIN CAPITAL LETTER F WITH DOT ABOVE
  // Ⓕ  CIRCLED LATIN CAPITAL LETTER F
  // ꜰ  LATIN LETTER SMALL CAPITAL F
  // Ꝼ  LATIN CAPITAL LETTER INSULAR F
  // ꟻ  LATIN EPIGRAPHIC LETTER REVERSED F
  // Ｆ  FULLWIDTH LATIN CAPITAL LETTER F
  (&['Ƒ', 'Ḟ', 'Ⓕ', 'ꜰ', 'Ꝼ', 'ꟻ', 'Ｆ'], b"F"),
  // ƒ  LATIN SMALL LETTER F WITH HOOK
  // ᵮ  LATIN SMALL LETTER F WITH MIDDLE TILDE
  // ᶂ  LATIN SMALL LETTER F WITH PALATAL HOOK
  // ḟ  LATIN SMALL LETTER F WITH DOT ABOVE
  // ẛ  LATIN SMALL LETTER LONG S WITH DOT ABOVE
  // ⓕ  CIRCLED LATIN SMALL LETTER F
  // ꝼ  LATIN SMALL LETTER INSULAR F
  // ｆ  FULLWIDTH LATIN SMALL LETTER F
  (&['ƒ', 'ᵮ', 'ᶂ', 'ḟ', 'ẛ', 'ⓕ', 'ꝼ', 'ｆ'], b"f"),
  // ⒡  PARENTHESIZED LATIN SMALL LETTER F
  (&['⒡'], b"(f)"),
  // ﬀ  LATIN SMALL LIGATURE FF
  (&['ﬀ'], b"ff"),
  // ﬃ  LATIN SMALL LIGATURE FFI
  (&['ﬃ'], b"ffi"),
  // ﬄ  LATIN SMALL LIGATURE FFL
  (&['ﬄ'], b"ffl"),
  // ﬁ  LATIN SMALL LIGATURE FI
  (&['ﬁ'], b"fi"),
  // ﬂ  LATIN SMALL LIGATURE FL
  (&['ﬂ'], b"fl"),
  // Ĝ  LATIN CAPITAL LETTER G WITH CIRCUMFLEX
  // Ğ  LATIN CAPITAL LETTER G WITH BREVE
  // Ġ  LATIN CAPITAL LETTER G WITH DOT ABOVE
  // Ģ  LATIN CAPITAL LETTER G WITH CEDILLA
  // Ɠ  LATIN CAPITAL LETTER G WITH HOOK
  // Ǥ  LATIN CAPITAL LETTER G WITH STROKE
  // ǥ  LATIN SMALL LETTER G WITH STROKE
  // Ǧ  LATIN CAPITAL LETTER G WITH CARON
  // ǧ  LATIN SMALL LETTER G WITH CARON
  // Ǵ  LATIN CAPITAL LETTER G WITH ACUTE
  // ɢ  LATIN LETTER SMALL CAPITAL G
  // ʛ  LATIN LETTER SMALL CAPITAL G WITH HOOK
  // Ḡ  LATIN CAPITAL LETTER G WITH MACRON
  // Ⓖ  CIRCLED LATIN CAPITAL LETTER G
  // Ᵹ  LATIN CAPITAL LETTER INSULAR G
  // Ꝿ  LATIN CAPITAL LETTER TURNED INSULAR G
  // Ｇ  FULLWIDTH LATIN CAPITAL LETTER G
  (
    &[
      'Ĝ', 'Ğ', 'Ġ', 'Ģ', 'Ɠ', 'Ǥ', 'ǥ', 'Ǧ', 'ǧ', 'Ǵ', 'ɢ', 'ʛ', 'Ḡ', 'Ⓖ', 'Ᵹ', 'Ꝿ', 'Ｇ',
    ],
    b"G",
  ),
  // ĝ  LATIN SMALL LETTER G WITH CIRCUMFLEX
  // ğ  LATIN SMALL LETTER G WITH BREVE
  // ġ  LATIN SMALL LETTER G WITH DOT ABOVE
  // ģ  LATIN SMALL LETTER G WITH CEDILLA
  // ǵ  LATIN SMALL LETTER G WITH ACUTE
  // ɠ  LATIN SMALL LETTER G WITH HOOK
  // ɡ  LATIN SMALL LETTER SCRIPT G
  // ᵷ  LATIN SMALL LETTER TURNED G
  // ᵹ  LATIN SMALL LETTER INSULAR G
  // ᶃ  LATIN SMALL LETTER G WITH PALATAL HOOK
  // ḡ  LATIN SMALL LETTER G WITH MACRON
  // ⓖ  CIRCLED LATIN SMALL LETTER G
  // ꝿ  LATIN SMALL LETTER TURNED INSULAR G
  // ｇ  FULLWIDTH LATIN SMALL LETTER G
  (
    &[
      'ĝ', 'ğ', 'ġ', 'ģ', 'ǵ', 'ɠ', 'ɡ', 'ᵷ', 'ᵹ', 'ᶃ', 'ḡ', 'ⓖ', 'ꝿ', 'ｇ',
    ],
    b"g",
  ),
  // ⒢  PARENTHESIZED LATIN SMALL LETTER G
  (&['⒢'], b"(g)"),
  // Ĥ  LATIN CAPITAL LETTER H WITH CIRCUMFLEX
  // Ħ  LATIN CAPITAL LETTER H WITH STROKE
  // Ȟ  LATIN CAPITAL LETTER H WITH CARON
  // ʜ  LATIN LETTER SMALL CAPITAL H
  // Ḣ  LATIN CAPITAL LETTER H WITH DOT ABOVE
  // Ḥ  LATIN CAPITAL LETTER H WITH DOT BELOW
  // Ḧ  LATIN CAPITAL LETTER H WITH DIAERESIS
  // Ḩ  LATIN CAPITAL LETTER H WITH CEDILLA
  // Ḫ  LATIN CAPITAL LETTER H WITH BREVE BELOW
  // Ⓗ  CIRCLED LATIN CAPITAL LETTER H
  // Ⱨ  LATIN CAPITAL LETTER H WITH DESCENDER
  // Ⱶ  LATIN CAPITAL LETTER HALF H
  // Ｈ  FULLWIDTH LATIN CAPITAL LETTER H
  (
    &[
      'Ĥ', 'Ħ', 'Ȟ', 'ʜ', 'Ḣ', 'Ḥ', 'Ḧ', 'Ḩ', 'Ḫ', 'Ⓗ', 'Ⱨ', 'Ⱶ', 'Ｈ',
    ],
    b"H",
  ),
  // ĥ  LATIN SMALL LETTER H WITH CIRCUMFLEX
  // ħ  LATIN SMALL LETTER H WITH STROKE
  // ȟ  LATIN SMALL LETTER H WITH CARON
  // ɥ  LATIN SMALL LETTER TURNED H
  // ɦ  LATIN SMALL LETTER H WITH HOOK
  // ʮ  LATIN SMALL LETTER TURNED H WITH FISHHOOK
  // ʯ  LATIN SMALL LETTER TURNED H WITH FISHHOOK AND TAIL
  // ḣ  LATIN SMALL LETTER H WITH DOT ABOVE
  // ḥ  LATIN SMALL LETTER H WITH DOT BELOW
  // ḧ  LATIN SMALL LETTER H WITH DIAERESIS
  // ḩ  LATIN SMALL LETTER H WITH CEDILLA
  // ḫ  LATIN SMALL LETTER H WITH BREVE BELOW
  // ẖ  LATIN SMALL LETTER H WITH LINE BELOW
  // ⓗ  CIRCLED LATIN SMALL LETTER H
  // ⱨ  LATIN SMALL LETTER H WITH DESCENDER
  // ⱶ  LATIN SMALL LETTER HALF H
  // ｈ  FULLWIDTH LATIN SMALL LETTER H
  (
    &[
      'ĥ', 'ħ', 'ȟ', 'ɥ', 'ɦ', 'ʮ', 'ʯ', 'ḣ', 'ḥ', 'ḧ', 'ḩ', 'ḫ', 'ẖ', 'ⓗ', 'ⱨ', 'ⱶ', 'ｈ',
    ],
    b"h",
  ),
  // Ƕ  LATIN CAPITAL LETTER HWAIR
  (&['Ƕ'], b"HV"),
  // ⒣  PARENTHESIZED LATIN SMALL LETTER H
  (&['⒣'], b"(h)"),
  // ƕ  LATIN SMALL LETTER HV
  (&['ƕ'], b"hv"),
  // Ì  LATIN CAPITAL LETTER I WITH GRAVE
  // Í  LATIN CAPITAL LETTER I WITH ACUTE
  // Î  LATIN CAPITAL LETTER I WITH CIRCUMFLEX
  // Ï  LATIN CAPITAL LETTER I WITH DIAERESIS
  // Ĩ  LATIN CAPITAL LETTER I WITH TILDE
  // Ī  LATIN CAPITAL LETTER I WITH MACRON
  // Ĭ  LATIN CAPITAL LETTER I WITH BREVE
  // Į  LATIN CAPITAL LETTER I WITH OGONEK
  // İ  LATIN CAPITAL LETTER I WITH DOT ABOVE
  // Ɩ  LATIN CAPITAL LETTER IOTA
  // Ɨ  LATIN CAPITAL LETTER I WITH STROKE
  // Ǐ  LATIN CAPITAL LETTER I WITH CARON
  // Ȉ  LATIN CAPITAL LETTER I WITH DOUBLE GRAVE
  // Ȋ  LATIN CAPITAL LETTER I WITH INVERTED BREVE
  // ɪ  LATIN LETTER SMALL CAPITAL I
  // ᵻ  LATIN SMALL CAPITAL LETTER I WITH STROKE
  // Ḭ  LATIN CAPITAL LETTER I WITH TILDE BELOW
  // Ḯ  LATIN CAPITAL LETTER I WITH DIAERESIS AND ACUTE
  // Ỉ  LATIN CAPITAL LETTER I WITH HOOK ABOVE
  // Ị  LATIN CAPITAL LETTER I WITH DOT BELOW
  // Ⓘ  CIRCLED LATIN CAPITAL LETTER I
  // ꟾ  LATIN EPIGRAPHIC LETTER I LONGA
  // Ｉ  FULLWIDTH LATIN CAPITAL LETTER I
  (
    &[
      'Ì', 'Í', 'Î', 'Ï', 'Ĩ', 'Ī', 'Ĭ', 'Į', 'İ', 'Ɩ', 'Ɨ', 'Ǐ', 'Ȉ', 'Ȋ', 'ɪ', 'ᵻ', 'Ḭ', 'Ḯ',
      'Ỉ', 'Ị', 'Ⓘ', 'ꟾ', 'Ｉ',
    ],
    b"I",
  ),
  // ì  LATIN SMALL LETTER I WITH GRAVE
  // í  LATIN SMALL LETTER I WITH ACUTE
  // î  LATIN SMALL LETTER I WITH CIRCUMFLEX
  // ï  LATIN SMALL LETTER I WITH DIAERESIS
  // ĩ  LATIN SMALL LETTER I WITH TILDE
  // ī  LATIN SMALL LETTER I WITH MACRON
  // ĭ  LATIN SMALL LETTER I WITH BREVE
  // į  LATIN SMALL LETTER I WITH OGONEK
  // ı  LATIN SMALL LETTER DOTLESS I
  // ǐ  LATIN SMALL LETTER I WITH CARON
  // ȉ  LATIN SMALL LETTER I WITH DOUBLE GRAVE
  // ȋ  LATIN SMALL LETTER I WITH INVERTED BREVE
  // ɨ  LATIN SMALL LETTER I WITH STROKE
  // ᴉ  LATIN SMALL LETTER TURNED I
  // ᵢ  LATIN SUBSCRIPT SMALL LETTER I
  // ᵼ  LATIN SMALL LETTER IOTA WITH STROKE
  // ᶖ  LATIN SMALL LETTER I WITH RETROFLEX HOOK
  // ḭ  LATIN SMALL LETTER I WITH TILDE BELOW
  // ḯ  LATIN SMALL LETTER I WITH DIAERESIS AND ACUTE
  // ỉ  LATIN SMALL LETTER I WITH HOOK ABOVE
  // ị  LATIN SMALL LETTER I WITH DOT BELOW
  // ⁱ  SUPERSCRIPT LATIN SMALL LETTER I
  // ⓘ  CIRCLED LATIN SMALL LETTER I
  // ｉ  FULLWIDTH LATIN SMALL LETTER I
  (
    &[
      'ì', 'í', 'î', 'ï', 'ĩ', 'ī', 'ĭ', 'į', 'ı', 'ǐ', 'ȉ', 'ȋ', 'ɨ', 'ᴉ', 'ᵢ', 'ᵼ', 'ᶖ', 'ḭ',
      'ḯ', 'ỉ', 'ị', 'ⁱ', 'ⓘ', 'ｉ',
    ],
    b"i",
  ),
  // Ĳ  LATIN CAPITAL LIGATURE IJ
  (&['Ĳ'], b"IJ"),
  // ⒤  PARENTHESIZED LATIN SMALL LETTER I
  (&['⒤'], b"(i)"),
  // ĳ  LATIN SMALL LIGATURE IJ
  (&['ĳ'], b"ij"),
  // Ĵ  LATIN CAPITAL LETTER J WITH CIRCUMFLEX
  // Ɉ  LATIN CAPITAL LETTER J WITH STROKE
  // ᴊ  LATIN LETTER SMALL CAPITAL J
  // Ⓙ  CIRCLED LATIN CAPITAL LETTER J
  // Ｊ  FULLWIDTH LATIN CAPITAL LETTER J
  (&['Ĵ', 'Ɉ', 'ᴊ', 'Ⓙ', 'Ｊ'], b"J"),
  // ĵ  LATIN SMALL LETTER J WITH CIRCUMFLEX
  // ǰ  LATIN SMALL LETTER J WITH CARON
  // ȷ  LATIN SMALL LETTER DOTLESS J
  // ɉ  LATIN SMALL LETTER J WITH STROKE
  // ɟ  LATIN SMALL LETTER DOTLESS J WITH STROKE
  // ʄ  LATIN SMALL LETTER DOTLESS J WITH STROKE AND HOOK
  // ʝ  LATIN SMALL LETTER J WITH CROSSED-TAIL
  // ⓙ  CIRCLED LATIN SMALL LETTER J
  // ⱼ  LATIN SUBSCRIPT SMALL LETTER J
  // ｊ  FULLWIDTH LATIN SMALL LETTER J
  (&['ĵ', 'ǰ', 'ȷ', 'ɉ', 'ɟ', 'ʄ', 'ʝ', 'ⓙ', 'ⱼ', 'ｊ'], b"j"),
  // ⒥  PARENTHESIZED LATIN SMALL LETTER J
  (&['⒥'], b"(j)"),
  // Ķ  LATIN CAPITAL LETTER K WITH CEDILLA
  // Ƙ  LATIN CAPITAL LETTER K WITH HOOK
  // Ǩ  LATIN CAPITAL LETTER K WITH CARON
  // ᴋ  LATIN LETTER SMALL CAPITAL K
  // Ḱ  LATIN CAPITAL LETTER K WITH ACUTE
  // Ḳ  LATIN CAPITAL LETTER K WITH DOT BELOW
  // Ḵ  LATIN CAPITAL LETTER K WITH LINE BELOW
  // Ⓚ  CIRCLED LATIN CAPITAL LETTER K
  // Ⱪ  LATIN CAPITAL LETTER K WITH DESCENDER
  // Ꝁ  LATIN CAPITAL LETTER K WITH STROKE
  // Ꝃ  LATIN CAPITAL LETTER K WITH DIAGONAL STROKE
  // Ꝅ  LATIN CAPITAL LETTER K WITH STROKE AND DIAGONAL STROKE
  // Ｋ  FULLWIDTH LATIN CAPITAL LETTER K
  (
    &[
      'Ķ', 'Ƙ', 'Ǩ', 'ᴋ', 'Ḱ', 'Ḳ', 'Ḵ', 'Ⓚ', 'Ⱪ', 'Ꝁ', 'Ꝃ', 'Ꝅ', 'Ｋ',
    ],
    b"K",
  ),
  // ķ  LATIN SMALL LETTER K WITH CEDILLA
  // ƙ  LATIN SMALL LETTER K WITH HOOK
  // ǩ  LATIN SMALL LETTER K WITH CARON
  // ʞ  LATIN SMALL LETTER TURNED K
  // ᶄ  LATIN SMALL LETTER K WITH PALATAL HOOK
  // ḱ  LATIN SMALL LETTER K WITH ACUTE
  // ḳ  LATIN SMALL LETTER K WITH DOT BELOW
  // ḵ  LATIN SMALL LETTER K WITH LINE BELOW
  // ⓚ  CIRCLED LATIN SMALL LETTER K
  // ⱪ  LATIN SMALL LETTER K WITH DESCENDER
  // ꝁ  LATIN SMALL LETTER K WITH STROKE
  // ꝃ  LATIN SMALL LETTER K WITH DIAGONAL STROKE
  // ꝅ  LATIN SMALL LETTER K WITH STROKE AND DIAGONAL STROKE
  // ｋ  FULLWIDTH LATIN SMALL LETTER K
  (
    &[
      'ķ', 'ƙ', 'ǩ', 'ʞ', 'ᶄ', 'ḱ', 'ḳ', 'ḵ', 'ⓚ', 'ⱪ', 'ꝁ', 'ꝃ', 'ꝅ', 'ｋ',
    ],
    b"k",
  ),
  // ⒦  PARENTHESIZED LATIN SMALL LETTER K
  (&['⒦'], b"(k)"),
  // Ĺ  LATIN CAPITAL LETTER L WITH ACUTE
  // Ļ  LATIN CAPITAL LETTER L WITH CEDILLA
  // Ľ  LATIN CAPITAL LETTER L WITH CARON
  // Ŀ  LATIN CAPITAL LETTER L WITH MIDDLE DOT
  // Ł  LATIN CAPITAL LETTER L WITH STROKE
  // Ƚ  LATIN CAPITAL LETTER L WITH BAR
  // ʟ  LATIN LETTER SMALL CAPITAL L
  // ᴌ  LATIN LETTER SMALL CAPITAL L WITH STROKE
  // Ḷ  LATIN CAPITAL LETTER L WITH DOT BELOW
  // Ḹ  LATIN CAPITAL LETTER L WITH DOT BELOW AND MACRON
  // Ḻ  LATIN CAPITAL LETTER L WITH LINE BELOW
  // Ḽ  LATIN CAPITAL LETTER L WITH CIRCUMFLEX BELOW
  // Ⓛ  CIRCLED LATIN CAPITAL LETTER L
  // Ⱡ  LATIN CAPITAL LETTER L WITH DOUBLE BAR
  // Ɫ  LATIN CAPITAL LETTER L WITH MIDDLE TILDE
  // Ꝇ  LATIN CAPITAL LETTER BROKEN L
  // Ꝉ  LATIN CAPITAL LETTER L WITH HIGH STROKE
  // Ꞁ  LATIN CAPITAL LETTER TURNED L
  // Ｌ  FULLWIDTH LATIN CAPITAL LETTER L
  (
    &[
      'Ĺ', 'Ļ', 'Ľ', 'Ŀ', 'Ł', 'Ƚ', 'ʟ', 'ᴌ', 'Ḷ', 'Ḹ', 'Ḻ', 'Ḽ', 'Ⓛ', 'Ⱡ', 'Ɫ', 'Ꝇ', 'Ꝉ', 'Ꞁ',
      'Ｌ',
    ],
    b"L",
  ),
  // ĺ  LATIN SMALL LETTER L WITH ACUTE
  // ļ  LATIN SMALL LETTER L WITH CEDILLA
  // ľ  LATIN SMALL LETTER L WITH CARON
  // ŀ  LATIN SMALL LETTER L WITH MIDDLE DOT
  // ł  LATIN SMALL LETTER L WITH STROKE
  // ƚ  LATIN SMALL LETTER L WITH BAR
  // ȴ  LATIN SMALL LETTER L WITH CURL
  // ɫ  LATIN SMALL LETTER L WITH MIDDLE TILDE
  // ɬ  LATIN SMALL LETTER L WITH BELT
  // ɭ  LATIN SMALL LETTER L WITH RETROFLEX HOOK
  // ᶅ  LATIN SMALL LETTER L WITH PALATAL HOOK
  // ḷ  LATIN SMALL LETTER L WITH DOT BELOW
  // ḹ  LATIN SMALL LETTER L WITH DOT BELOW AND MACRON
  // ḻ  LATIN SMALL LETTER L WITH LINE BELOW
  // ḽ  LATIN SMALL LETTER L WITH CIRCUMFLEX BELOW
  // ⓛ  CIRCLED LATIN SMALL LETTER L
  // ⱡ  LATIN SMALL LETTER L WITH DOUBLE BAR
  // ꝇ  LATIN SMALL LETTER BROKEN L
  // ꝉ  LATIN SMALL LETTER L WITH HIGH STROKE
  // ꞁ  LATIN SMALL LETTER TURNED L
  // ｌ  FULLWIDTH LATIN SMALL LETTER L
  (
    &[
      'ĺ', 'ļ', 'ľ', 'ŀ', 'ł', 'ƚ', 'ȴ', 'ɫ', 'ɬ', 'ɭ', 'ᶅ', 'ḷ', 'ḹ', 'ḻ', 'ḽ', 'ⓛ', 'ⱡ', 'ꝇ',
      'ꝉ', 'ꞁ', 'ｌ',
    ],
    b"l",
  ),
  // Ǉ  LATIN CAPITAL LETTER LJ
  (&['Ǉ'], b"LJ"),
  // Ỻ  LATIN CAPITAL LETTER MIDDLE-WELSH LL
  (&['Ỻ'], b"LL"),
  // ǈ  LATIN CAPITAL LETTER L WITH SMALL LETTER J
  (&['ǈ'], b"Lj"),
  // ⒧  PARENTHESIZED LATIN SMALL LETTER L
  (&['⒧'], b"(l)"),
  // ǉ  LATIN SMALL LETTER LJ
  (&['ǉ'], b"lj"),
  // ỻ  LATIN SMALL LETTER MIDDLE-WELSH LL
  (&['ỻ'], b"ll"),
  // ʪ  LATIN SMALL LETTER LS DIGRAPH
  (&['ʪ'], b"ls"),
  // ʫ  LATIN SMALL LETTER LZ DIGRAPH
  (&['ʫ'], b"lz"),
  // Ɯ  LATIN CAPITAL LETTER TURNED M
  // ᴍ  LATIN LETTER SMALL CAPITAL M
  // Ḿ  LATIN CAPITAL LETTER M WITH ACUTE
  // Ṁ  LATIN CAPITAL LETTER M WITH DOT ABOVE
  // Ṃ  LATIN CAPITAL LETTER M WITH DOT BELOW
  // Ⓜ  CIRCLED LATIN CAPITAL LETTER M
  // Ɱ  LATIN CAPITAL LETTER M WITH HOOK
  // ꟽ  LATIN EPIGRAPHIC LETTER INVERTED M
  // ꟿ  LATIN EPIGRAPHIC LETTER ARCHAIC M
  // Ｍ  FULLWIDTH LATIN CAPITAL LETTER M
  (&['Ɯ', 'ᴍ', 'Ḿ', 'Ṁ', 'Ṃ', 'Ⓜ', 'Ɱ', 'ꟽ', 'ꟿ', 'Ｍ'], b"M"),
  // ɯ  LATIN SMALL LETTER TURNED M
  // ɰ  LATIN SMALL LETTER TURNED M WITH LONG LEG
  // ɱ  LATIN SMALL LETTER M WITH HOOK
  // ᵯ  LATIN SMALL LETTER M WITH MIDDLE TILDE
  // ᶆ  LATIN SMALL LETTER M WITH PALATAL HOOK
  // ḿ  LATIN SMALL LETTER M WITH ACUTE
  // ṁ  LATIN SMALL LETTER M WITH DOT ABOVE
  // ṃ  LATIN SMALL LETTER M WITH DOT BELOW
  // ⓜ  CIRCLED LATIN SMALL LETTER M
  // ｍ  FULLWIDTH LATIN SMALL LETTER M
  (&['ɯ', 'ɰ', 'ɱ', 'ᵯ', 'ᶆ', 'ḿ', 'ṁ', 'ṃ', 'ⓜ', 'ｍ'], b"m"),
  // ⒨  PARENTHESIZED LATIN SMALL LETTER M
  (&['⒨'], b"(m)"),
  // Ñ  LATIN CAPITAL LETTER N WITH TILDE
  // Ń  LATIN CAPITAL LETTER N WITH ACUTE
  // Ņ  LATIN CAPITAL LETTER N WITH CEDILLA
  // Ň  LATIN CAPITAL LETTER N WITH CARON
  // Ŋ  LATIN CAPITAL LETTER ENG
  // Ɲ  LATIN CAPITAL LETTER N WITH LEFT HOOK
  // Ǹ  LATIN CAPITAL LETTER N WITH GRAVE
  // Ƞ  LATIN CAPITAL LETTER N WITH LONG RIGHT LEG
  // ɴ  LATIN LETTER SMALL CAPITAL N
  // ᴎ  LATIN LETTER SMALL CAPITAL REVERSED N
  // Ṅ  LATIN CAPITAL LETTER N WITH DOT ABOVE
  // Ṇ  LATIN CAPITAL LETTER N WITH DOT BELOW
  // Ṉ  LATIN CAPITAL LETTER N WITH LINE BELOW
  // Ṋ  LATIN CAPITAL LETTER N WITH CIRCUMFLEX BELOW
  // Ⓝ  CIRCLED LATIN CAPITAL LETTER N
  // Ｎ  FULLWIDTH LATIN CAPITAL LETTER N
  (
    &[
      'Ñ', 'Ń', 'Ņ', 'Ň', 'Ŋ', 'Ɲ', 'Ǹ', 'Ƞ', 'ɴ', 'ᴎ', 'Ṅ', 'Ṇ', 'Ṉ', 'Ṋ', 'Ⓝ', 'Ｎ',
    ],
    b"N",
  ),
  // ñ  LATIN SMALL LETTER N WITH TILDE
  // ń  LATIN SMALL LETTER N WITH ACUTE
  // ņ  LATIN SMALL LETTER N WITH CEDILLA
  // ň  LATIN SMALL LETTER N WITH CARON
  // ŉ  LATIN SMALL LETTER N PRECEDED BY APOSTROPHE
  // ŋ  LATIN SMALL LETTER ENG
  // ƞ  LATIN SMALL LETTER N WITH LONG RIGHT LEG
  // ǹ  LATIN SMALL LETTER N WITH GRAVE
  // ȵ  LATIN SMALL LETTER N WITH CURL
  // ɲ  LATIN SMALL LETTER N WITH LEFT HOOK
  // ɳ  LATIN SMALL LETTER N WITH RETROFLEX HOOK
  // ᵰ  LATIN SMALL LETTER N WITH MIDDLE TILDE
  // ᶇ  LATIN SMALL LETTER N WITH PALATAL HOOK
  // ṅ  LATIN SMALL LETTER N WITH DOT ABOVE
  // ṇ  LATIN SMALL LETTER N WITH DOT BELOW
  // ṉ  LATIN SMALL LETTER N WITH LINE BELOW
  // ṋ  LATIN SMALL LETTER N WITH CIRCUMFLEX BELOW
  // ⁿ  SUPERSCRIPT LATIN SMALL LETTER N
  // ⓝ  CIRCLED LATIN SMALL LETTER N
  // ｎ  FULLWIDTH LATIN SMALL LETTER N
  (
    &[
      'ñ', 'ń', 'ņ', 'ň', 'ŉ', 'ŋ', 'ƞ', 'ǹ', 'ȵ', 'ɲ', 'ɳ', 'ᵰ', 'ᶇ', 'ṅ', 'ṇ', 'ṉ', 'ṋ', 'ⁿ',
      'ⓝ', 'ｎ',
    ],
    b"n",
  ),
  // Ǌ  LATIN CAPITAL LETTER NJ
  (&['Ǌ'], b"NJ"),
  // ǋ  LATIN CAPITAL LETTER N WITH SMALL LETTER J
  (&['ǋ'], b"Nj"),
  // ⒩  PARENTHESIZED LATIN SMALL LETTER N
  (&['⒩'], b"(n)"),
  // ǌ  LATIN SMALL LETTER NJ
  (&['ǌ'], b"nj"),
  // Ò  LATIN CAPITAL LETTER O WITH GRAVE
  // Ó  LATIN CAPITAL LETTER O WITH ACUTE
  // Ô  LATIN CAPITAL LETTER O WITH CIRCUMFLEX
  // Õ  LATIN CAPITAL LETTER O WITH TILDE
  // Ö  LATIN CAPITAL LETTER O WITH DIAERESIS
  // Ø  LATIN CAPITAL LETTER O WITH STROKE
  // Ō  LATIN CAPITAL LETTER O WITH MACRON
  // Ŏ  LATIN CAPITAL LETTER O WITH BREVE
  // Ő  LATIN CAPITAL LETTER O WITH DOUBLE ACUTE
  // Ɔ  LATIN CAPITAL LETTER OPEN O
  // Ɵ  LATIN CAPITAL LETTER O WITH MIDDLE TILDE
  // Ơ  LATIN CAPITAL LETTER O WITH HORN
  // Ǒ  LATIN CAPITAL LETTER O WITH CARON
  // Ǫ  LATIN CAPITAL LETTER O WITH OGONEK
  // Ǭ  LATIN CAPITAL LETTER O WITH OGONEK AND MACRON
  // Ǿ  LATIN CAPITAL LETTER O WITH STROKE AND ACUTE
  // Ȍ  LATIN CAPITAL LETTER O WITH DOUBLE GRAVE
  // Ȏ  LATIN CAPITAL LETTER O WITH INVERTED BREVE
  // Ȫ  LATIN CAPITAL LETTER O WITH DIAERESIS AND MACRON
  // Ȭ  LATIN CAPITAL LETTER O WITH TILDE AND MACRON
  // Ȯ  LATIN CAPITAL LETTER O WITH DOT ABOVE
  // Ȱ  LATIN CAPITAL LETTER O WITH DOT ABOVE AND MACRON
  // ᴏ  LATIN LETTER SMALL CAPITAL O
  // ᴐ  LATIN LETTER SMALL CAPITAL OPEN O
  // Ṍ  LATIN CAPITAL LETTER O WITH TILDE AND ACUTE
  // Ṏ  LATIN CAPITAL LETTER O WITH TILDE AND DIAERESIS
  // Ṑ  LATIN CAPITAL LETTER O WITH MACRON AND GRAVE
  // Ṓ  LATIN CAPITAL LETTER O WITH MACRON AND ACUTE
  // Ọ  LATIN CAPITAL LETTER O WITH DOT BELOW
  // Ỏ  LATIN CAPITAL LETTER O WITH HOOK ABOVE
  // Ố  LATIN CAPITAL LETTER O WITH CIRCUMFLEX AND ACUTE
  // Ồ  LATIN CAPITAL LETTER O WITH CIRCUMFLEX AND GRAVE
  // Ổ  LATIN CAPITAL LETTER O WITH CIRCUMFLEX AND HOOK ABOVE
  // Ỗ  LATIN CAPITAL LETTER O WITH CIRCUMFLEX AND TILDE
  // Ộ  LATIN CAPITAL LETTER O WITH CIRCUMFLEX AND DOT BELOW
  // Ớ  LATIN CAPITAL LETTER O WITH HORN AND ACUTE
  // Ờ  LATIN CAPITAL LETTER O WITH HORN AND GRAVE
  // Ở  LATIN CAPITAL LETTER O WITH HORN AND HOOK ABOVE
  // Ỡ  LATIN CAPITAL LETTER O WITH HORN AND TILDE
  // Ợ  LATIN CAPITAL LETTER O WITH HORN AND DOT BELOW
  // Ⓞ  CIRCLED LATIN CAPITAL LETTER O
  // Ꝋ  LATIN CAPITAL LETTER O WITH LONG STROKE OVERLAY
  // Ꝍ  LATIN CAPITAL LETTER O WITH LOOP
  // Ｏ  FULLWIDTH LATIN CAPITAL LETTER O
  (
    &[
      'Ò', 'Ó', 'Ô', 'Õ', 'Ö', 'Ø', 'Ō', 'Ŏ', 'Ő', 'Ɔ', 'Ɵ', 'Ơ', 'Ǒ', 'Ǫ', 'Ǭ', 'Ǿ', 'Ȍ', 'Ȏ',
      'Ȫ', 'Ȭ', 'Ȯ', 'Ȱ', 'ᴏ', 'ᴐ', 'Ṍ', 'Ṏ', 'Ṑ', 'Ṓ', 'Ọ', 'Ỏ', 'Ố', 'Ồ', 'Ổ', 'Ỗ', 'Ộ', 'Ớ',
      'Ờ', 'Ở', 'Ỡ', 'Ợ', 'Ⓞ', 'Ꝋ', 'Ꝍ', 'Ｏ',
    ],
    b"O",
  ),
  // ò  LATIN SMALL LETTER O WITH GRAVE
  // ó  LATIN SMALL LETTER O WITH ACUTE
  // ô  LATIN SMALL LETTER O WITH CIRCUMFLEX
  // õ  LATIN SMALL LETTER O WITH TILDE
  // ö  LATIN SMALL LETTER O WITH DIAERESIS
  // ø  LATIN SMALL LETTER O WITH STROKE
  // ō  LATIN SMALL LETTER O WITH MACRON
  // ŏ  LATIN SMALL LETTER O WITH BREVE
  // ő  LATIN SMALL LETTER O WITH DOUBLE ACUTE
  // ơ  LATIN SMALL LETTER O WITH HORN
  // ǒ  LATIN SMALL LETTER O WITH CARON
  // ǫ  LATIN SMALL LETTER O WITH OGONEK
  // ǭ  LATIN SMALL LETTER O WITH OGONEK AND MACRON
  // ǿ  LATIN SMALL LETTER O WITH STROKE AND ACUTE
  // ȍ  LATIN SMALL LETTER O WITH DOUBLE GRAVE
  // ȏ  LATIN SMALL LETTER O WITH INVERTED BREVE
  // ȫ  LATIN SMALL LETTER O WITH DIAERESIS AND MACRON
  // ȭ  LATIN SMALL LETTER O WITH TILDE AND MACRON
  // ȯ  LATIN SMALL LETTER O WITH DOT ABOVE
  // ȱ  LATIN SMALL LETTER O WITH DOT ABOVE AND MACRON
  // ɔ  LATIN SMALL LETTER OPEN O
  // ɵ  LATIN SMALL LETTER BARRED O
  // ᴖ  LATIN SMALL LETTER TOP HALF O
  // ᴗ  LATIN SMALL LETTER BOTTOM HALF O
  // ᶗ  LATIN SMALL LETTER OPEN O WITH RETROFLEX HOOK
  // ṍ  LATIN SMALL LETTER O WITH TILDE AND ACUTE
  // ṏ  LATIN SMALL LETTER O WITH TILDE AND DIAERESIS
  // ṑ  LATIN SMALL LETTER O WITH MACRON AND GRAVE
  // ṓ  LATIN SMALL LETTER O WITH MACRON AND ACUTE
  // ọ  LATIN SMALL LETTER O WITH DOT BELOW
  // ỏ  LATIN SMALL LETTER O WITH HOOK ABOVE
  // ố  LATIN SMALL LETTER O WITH CIRCUMFLEX AND ACUTE
  // ồ  LATIN SMALL LETTER O WITH CIRCUMFLEX AND GRAVE
  // ổ  LATIN SMALL LETTER O WITH CIRCUMFLEX AND HOOK ABOVE
  // ỗ  LATIN SMALL LETTER O WITH CIRCUMFLEX AND TILDE
  // ộ  LATIN SMALL LETTER O WITH CIRCUMFLEX AND DOT BELOW
  // ớ  LATIN SMALL LETTER O WITH HORN AND ACUTE
  // ờ  LATIN SMALL LETTER O WITH HORN AND GRAVE
  // ở  LATIN SMALL LETTER O WITH HORN AND HOOK ABOVE
  // ỡ  LATIN SMALL LETTER O WITH HORN AND TILDE
  // ợ  LATIN SMALL LETTER O WITH HORN AND DOT BELOW
  // ₒ  LATIN SUBSCRIPT SMALL LETTER O
  // ⓞ  CIRCLED LATIN SMALL LETTER O
  // ⱺ  LATIN SMALL LETTER O WITH LOW RING INSIDE
  // ꝋ  LATIN SMALL LETTER O WITH LONG STROKE OVERLAY
  // ꝍ  LATIN SMALL LETTER O WITH LOOP
  // ｏ  FULLWIDTH LATIN SMALL LETTER O
  (
    &[
      'ò', 'ó', 'ô', 'õ', 'ö', 'ø', 'ō', 'ŏ', 'ő', 'ơ', 'ǒ', 'ǫ', 'ǭ', 'ǿ', 'ȍ', 'ȏ', 'ȫ', 'ȭ',
      'ȯ', 'ȱ', 'ɔ', 'ɵ', 'ᴖ', 'ᴗ', 'ᶗ', 'ṍ', 'ṏ', 'ṑ', 'ṓ', 'ọ', 'ỏ', 'ố', 'ồ', 'ổ', 'ỗ', 'ộ',
      'ớ', 'ờ', 'ở', 'ỡ', 'ợ', 'ₒ', 'ⓞ', 'ⱺ', 'ꝋ', 'ꝍ', 'ｏ',
    ],
    b"o",
  ),
  // Œ  LATIN CAPITAL LIGATURE OE
  // ɶ  LATIN LETTER SMALL CAPITAL OE
  (&['Œ', 'ɶ'], b"OE"),
  // Ꝏ  LATIN CAPITAL LETTER OO
  (&['Ꝏ'], b"OO"),
  // Ȣ  LATIN CAPITAL LETTER OU
  // ᴕ  LATIN LETTER SMALL CAPITAL OU
  (&['Ȣ', 'ᴕ'], b"OU"),
  // ⒪  PARENTHESIZED LATIN SMALL LETTER O
  (&['⒪'], b"(o)"),
  // œ  LATIN SMALL LIGATURE OE
  // ᴔ  LATIN SMALL LETTER TURNED OE
  (&['œ', 'ᴔ'], b"oe"),
  // ꝏ  LATIN SMALL LETTER OO
  (&['ꝏ'], b"oo"),
  // ȣ  LATIN SMALL LETTER OU
  (&['ȣ'], b"ou"),
  // Ƥ  LATIN CAPITAL LETTER P WITH HOOK
  // ᴘ  LATIN LETTER SMALL CAPITAL P
  // Ṕ  LATIN CAPITAL LETTER P WITH ACUTE
  // Ṗ  LATIN CAPITAL LETTER P WITH DOT ABOVE
  // Ⓟ  CIRCLED LATIN CAPITAL LETTER P
  // Ᵽ  LATIN CAPITAL LETTER P WITH STROKE
  // Ꝑ  LATIN CAPITAL LETTER P WITH STROKE THROUGH DESCENDER
  // Ꝓ  LATIN CAPITAL LETTER P WITH FLOURISH
  // Ꝕ  LATIN CAPITAL LETTER P WITH SQUIRREL TAIL
  // Ｐ  FULLWIDTH LATIN CAPITAL LETTER P
  (&['Ƥ', 'ᴘ', 'Ṕ', 'Ṗ', 'Ⓟ', 'Ᵽ', 'Ꝑ', 'Ꝓ', 'Ꝕ', 'Ｐ'], b"P"),
  // ƥ  LATIN SMALL LETTER P WITH HOOK
  // ᵱ  LATIN SMALL LETTER P WITH MIDDLE TILDE
  // ᵽ  LATIN SMALL LETTER P WITH STROKE
  // ᶈ  LATIN SMALL LETTER P WITH PALATAL HOOK
  // ṕ  LATIN SMALL LETTER P WITH ACUTE
  // ṗ  LATIN SMALL LETTER P WITH DOT ABOVE
  // ⓟ  CIRCLED LATIN SMALL LETTER P
  // ꝑ  LATIN SMALL LETTER P WITH STROKE THROUGH DESCENDER
  // ꝓ  LATIN SMALL LETTER P WITH FLOURISH
  // ꝕ  LATIN SMALL LETTER P WITH SQUIRREL TAIL
  // ꟼ  LATIN EPIGRAPHIC LETTER REVERSED P
  // ｐ  FULLWIDTH LATIN SMALL LETTER P
  (
    &['ƥ', 'ᵱ', 'ᵽ', 'ᶈ', 'ṕ', 'ṗ', 'ⓟ', 'ꝑ', 'ꝓ', 'ꝕ', 'ꟼ', 'ｐ'],
    b"p",
  ),
  // ⒫  PARENTHESIZED LATIN SMALL LETTER P
  (&['⒫'], b"(p)"),
  // Ɋ  LATIN CAPITAL LETTER SMALL Q WITH HOOK TAIL
  // Ⓠ  CIRCLED LATIN CAPITAL LETTER Q
  // Ꝗ  LATIN CAPITAL LETTER Q WITH STROKE THROUGH DESCENDER
  // Ꝙ  LATIN CAPITAL LETTER Q WITH DIAGONAL STROKE
  // Ｑ  FULLWIDTH LATIN CAPITAL LETTER Q
  (&['Ɋ', 'Ⓠ', 'Ꝗ', 'Ꝙ', 'Ｑ'], b"Q"),
  // ĸ  LATIN SMALL LETTER KRA
  // ɋ  LATIN SMALL LETTER Q WITH HOOK TAIL
  // ʠ  LATIN SMALL LETTER Q WITH HOOK
  // ⓠ  CIRCLED LATIN SMALL LETTER Q
  // ꝗ  LATIN SMALL LETTER Q WITH STROKE THROUGH DESCENDER
  // ꝙ  LATIN SMALL LETTER Q WITH DIAGONAL STROKE
  // ｑ  FULLWIDTH LATIN SMALL LETTER Q
  (&['ĸ', 'ɋ', 'ʠ', 'ⓠ', 'ꝗ', 'ꝙ', 'ｑ'], b"q"),
  // ⒬  PARENTHESIZED LATIN SMALL LETTER Q
  (&['⒬'], b"(q)"),
  // ȹ  LATIN SMALL LETTER QP DIGRAPH
  (&['ȹ'], b"qp"),
  // Ŕ  LATIN CAPITAL LETTER R WITH ACUTE
  // Ŗ  LATIN CAPITAL LETTER R WITH CEDILLA
  // Ř  LATIN CAPITAL LETTER R WITH CARON
  // Ȑ  LATIN CAPITAL LETTER R WITH DOUBLE GRAVE
  // Ȓ  LATIN CAPITAL LETTER R WITH INVERTED BREVE
  // Ɍ  LATIN CAPITAL LETTER R WITH STROKE
  // ʀ  LATIN LETTER SMALL CAPITAL R
  // ʁ  LATIN LETTER SMALL CAPITAL INVERTED R
  // ᴙ  LATIN LETTER SMALL CAPITAL REVERSED R
  // ᴚ  LATIN LETTER SMALL CAPITAL TURNED R
  // Ṙ  LATIN CAPITAL LETTER R WITH DOT ABOVE
  // Ṛ  LATIN CAPITAL LETTER R WITH DOT BELOW
  // Ṝ  LATIN CAPITAL LETTER R WITH DOT BELOW AND MACRON
  // Ṟ  LATIN CAPITAL LETTER R WITH LINE BELOW
  // Ⓡ  CIRCLED LATIN CAPITAL LETTER R
  // Ɽ  LATIN CAPITAL LETTER R WITH TAIL
  // Ꝛ  LATIN CAPITAL LETTER R ROTUNDA
  // Ꞃ  LATIN CAPITAL LETTER INSULAR R
  // Ｒ  FULLWIDTH LATIN CAPITAL LETTER R
  (
    &[
      'Ŕ', 'Ŗ', 'Ř', 'Ȑ', 'Ȓ', 'Ɍ', 'ʀ', 'ʁ', 'ᴙ', 'ᴚ', 'Ṙ', 'Ṛ', 'Ṝ', 'Ṟ', 'Ⓡ', 'Ɽ', 'Ꝛ', 'Ꞃ',
      'Ｒ',
    ],
    b"R",
  ),
  // ŕ  LATIN SMALL LETTER R WITH ACUTE
  // ŗ  LATIN SMALL LETTER R WITH CEDILLA
  // ř  LATIN SMALL LETTER R WITH CARON
  // ȑ  LATIN SMALL LETTER R WITH DOUBLE GRAVE
  // ȓ  LATIN SMALL LETTER R WITH INVERTED BREVE
  // ɍ  LATIN SMALL LETTER R WITH STROKE
  // ɼ  LATIN SMALL LETTER R WITH LONG LEG
  // ɽ  LATIN SMALL LETTER R WITH TAIL
  // ɾ  LATIN SMALL LETTER R WITH FISHHOOK
  // ɿ  LATIN SMALL LETTER REVERSED R WITH FISHHOOK
  // ᵣ  LATIN SUBSCRIPT SMALL LETTER R
  // ᵲ  LATIN SMALL LETTER R WITH MIDDLE TILDE
  // ᵳ  LATIN SMALL LETTER R WITH FISHHOOK AND MIDDLE TILDE
  // ᶉ  LATIN SMALL LETTER R WITH PALATAL HOOK
  // ṙ  LATIN SMALL LETTER R WITH DOT ABOVE
  // ṛ  LATIN SMALL LETTER R WITH DOT BELOW
  // ṝ  LATIN SMALL LETTER R WITH DOT BELOW AND MACRON
  // ṟ  LATIN SMALL LETTER R WITH LINE BELOW
  // ⓡ  CIRCLED LATIN SMALL LETTER R
  // ꝛ  LATIN SMALL LETTER R ROTUNDA
  // ꞃ  LATIN SMALL LETTER INSULAR R
  // ｒ  FULLWIDTH LATIN SMALL LETTER R
  (
    &[
      'ŕ', 'ŗ', 'ř', 'ȑ', 'ȓ', 'ɍ', 'ɼ', 'ɽ', 'ɾ', 'ɿ', 'ᵣ', 'ᵲ', 'ᵳ', 'ᶉ', 'ṙ', 'ṛ', 'ṝ', 'ṟ',
      'ⓡ', 'ꝛ', 'ꞃ', 'ｒ',
    ],
    b"r",
  ),
  // ⒭  PARENTHESIZED LATIN SMALL LETTER R
  (&['⒭'], b"(r)"),
  // Ś  LATIN CAPITAL LETTER S WITH ACUTE
  // Ŝ  LATIN CAPITAL LETTER S WITH CIRCUMFLEX
  // Ş  LATIN CAPITAL LETTER S WITH CEDILLA
  // Š  LATIN CAPITAL LETTER S WITH CARON
  // Ș  LATIN CAPITAL LETTER S WITH COMMA BELOW
  // Ṡ  LATIN CAPITAL LETTER S WITH DOT ABOVE
  // Ṣ  LATIN CAPITAL LETTER S WITH DOT BELOW
  // Ṥ  LATIN CAPITAL LETTER S WITH ACUTE AND DOT ABOVE
  // Ṧ  LATIN CAPITAL LETTER S WITH CARON AND DOT ABOVE
  // Ṩ  LATIN CAPITAL LETTER S WITH DOT BELOW AND DOT ABOVE
  // Ⓢ  CIRCLED LATIN CAPITAL LETTER S
  // ꜱ  LATIN LETTER SMALL CAPITAL S
  // ꞅ  LATIN SMALL LETTER INSULAR S
  // Ｓ  FULLWIDTH LATIN CAPITAL LETTER S
  (
    &[
      'Ś', 'Ŝ', 'Ş', 'Š', 'Ș', 'Ṡ', 'Ṣ', 'Ṥ', 'Ṧ', 'Ṩ', 'Ⓢ', 'ꜱ', 'ꞅ', 'Ｓ',
    ],
    b"S",
  ),
  // ś  LATIN SMALL LETTER S WITH ACUTE
  // ŝ  LATIN SMALL LETTER S WITH CIRCUMFLEX
  // ş  LATIN SMALL LETTER S WITH CEDILLA
  // š  LATIN SMALL LETTER S WITH CARON
  // ſ  LATIN SMALL LETTER LONG S
  // ș  LATIN SMALL LETTER S WITH COMMA BELOW
  // ȿ  LATIN SMALL LETTER S WITH SWASH TAIL
  // ʂ  LATIN SMALL LETTER S WITH HOOK
  // ᵴ  LATIN SMALL LETTER S WITH MIDDLE TILDE
  // ᶊ  LATIN SMALL LETTER S WITH PALATAL HOOK
  // ṡ  LATIN SMALL LETTER S WITH DOT ABOVE
  // ṣ  LATIN SMALL LETTER S WITH DOT BELOW
  // ṥ  LATIN SMALL LETTER S WITH ACUTE AND DOT ABOVE
  // ṧ  LATIN SMALL LETTER S WITH CARON AND DOT ABOVE
  // ṩ  LATIN SMALL LETTER S WITH DOT BELOW AND DOT ABOVE
  // ẜ  LATIN SMALL LETTER LONG S WITH DIAGONAL STROKE
  // ẝ  LATIN SMALL LETTER LONG S WITH HIGH STROKE
  // ⓢ  CIRCLED LATIN SMALL LETTER S
  // Ꞅ  LATIN CAPITAL LETTER INSULAR S
  // ｓ  FULLWIDTH LATIN SMALL LETTER S
  (
    &[
      'ś', 'ŝ', 'ş', 'š', 'ſ', 'ș', 'ȿ', 'ʂ', 'ᵴ', 'ᶊ', 'ṡ', 'ṣ', 'ṥ', 'ṧ', 'ṩ', 'ẜ', 'ẝ', 'ⓢ',
      'Ꞅ', 'ｓ',
    ],
    b"s",
  ),
  // ẞ  LATIN CAPITAL LETTER SHARP S
  (&['ẞ'], b"SS"),
  // ⒮  PARENTHESIZED LATIN SMALL LETTER S
  (&['⒮'], b"(s)"),
  // ß  LATIN SMALL LETTER SHARP S
  (&['ß'], b"ss"),
  // ﬆ  LATIN SMALL LIGATURE ST
  (&['ﬆ'], b"st"),
  // Ţ  LATIN CAPITAL LETTER T WITH CEDILLA
  // Ť  LATIN CAPITAL LETTER T WITH CARON
  // Ŧ  LATIN CAPITAL LETTER T WITH STROKE
  // Ƭ  LATIN CAPITAL LETTER T WITH HOOK
  // Ʈ  LATIN CAPITAL LETTER T WITH RETROFLEX HOOK
  // Ț  LATIN CAPITAL LETTER T WITH COMMA BELOW
  // Ⱦ  LATIN CAPITAL LETTER T WITH DIAGONAL STROKE
  // ᴛ  LATIN LETTER SMALL CAPITAL T
  // Ṫ  LATIN CAPITAL LETTER T WITH DOT ABOVE
  // Ṭ  LATIN CAPITAL LETTER T WITH DOT BELOW
  // Ṯ  LATIN CAPITAL LETTER T WITH LINE BELOW
  // Ṱ  LATIN CAPITAL LETTER T WITH CIRCUMFLEX BELOW
  // Ⓣ  CIRCLED LATIN CAPITAL LETTER T
  // Ꞇ  LATIN CAPITAL LETTER INSULAR T
  // Ｔ  FULLWIDTH LATIN CAPITAL LETTER T
  (
    &[
      'Ţ', 'Ť', 'Ŧ', 'Ƭ', 'Ʈ', 'Ț', 'Ⱦ', 'ᴛ', 'Ṫ', 'Ṭ', 'Ṯ', 'Ṱ', 'Ⓣ', 'Ꞇ', 'Ｔ',
    ],
    b"T",
  ),
  // ţ  LATIN SMALL LETTER T WITH CEDILLA
  // ť  LATIN SMALL LETTER T WITH CARON
  // ŧ  LATIN SMALL LETTER T WITH STROKE
  // ƫ  LATIN SMALL LETTER T WITH PALATAL HOOK
  // ƭ  LATIN SMALL LETTER T WITH HOOK
  // ț  LATIN SMALL LETTER T WITH COMMA BELOW
  // ȶ  LATIN SMALL LETTER T WITH CURL
  // ʇ  LATIN SMALL LETTER TURNED T
  // ʈ  LATIN SMALL LETTER T WITH RETROFLEX HOOK
  // ᵵ  LATIN SMALL LETTER T WITH MIDDLE TILDE
  // ṫ  LATIN SMALL LETTER T WITH DOT ABOVE
  // ṭ  LATIN SMALL LETTER T WITH DOT BELOW
  // ṯ  LATIN SMALL LETTER T WITH LINE BELOW
  // ṱ  LATIN SMALL LETTER T WITH CIRCUMFLEX BELOW
  // ẗ  LATIN SMALL LETTER T WITH DIAERESIS
  // ⓣ  CIRCLED LATIN SMALL LETTER T
  // ⱦ  LATIN SMALL LETTER T WITH DIAGONAL STROKE
  // ｔ  FULLWIDTH LATIN SMALL LETTER T
  (
    &[
      'ţ', 'ť', 'ŧ', 'ƫ', 'ƭ', 'ț', 'ȶ', 'ʇ', 'ʈ', 'ᵵ', 'ṫ', 'ṭ', 'ṯ', 'ṱ', 'ẗ', 'ⓣ', 'ⱦ', 'ｔ',
    ],
    b"t",
  ),
  // Þ  LATIN CAPITAL LETTER THORN
  // Ꝧ  LATIN CAPITAL LETTER THORN WITH STROKE THROUGH DESCENDER
  (&['Þ', 'Ꝧ'], b"TH"),
  // Ꜩ  LATIN CAPITAL LETTER TZ
  (&['Ꜩ'], b"TZ"),
  // ⒯  PARENTHESIZED LATIN SMALL LETTER T
  (&['⒯'], b"(t)"),
  // ʨ  LATIN SMALL LETTER TC DIGRAPH WITH CURL
  (&['ʨ'], b"tc"),
  // þ  LATIN SMALL LETTER THORN
  // ᵺ  LATIN SMALL LETTER TH WITH STRIKETHROUGH
  // ꝧ  LATIN SMALL LETTER THORN WITH STROKE THROUGH DESCENDER
  (&['þ', 'ᵺ', 'ꝧ'], b"th"),
  // ʦ  LATIN SMALL LETTER TS DIGRAPH
  (&['ʦ'], b"ts"),
  // ꜩ  LATIN SMALL LETTER TZ
  (&['ꜩ'], b"tz"),
  // Ù  LATIN CAPITAL LETTER U WITH GRAVE
  // Ú  LATIN CAPITAL LETTER U WITH ACUTE
  // Û  LATIN CAPITAL LETTER U WITH CIRCUMFLEX
  // Ü  LATIN CAPITAL LETTER U WITH DIAERESIS
  // Ũ  LATIN CAPITAL LETTER U WITH TILDE
  // Ū  LATIN CAPITAL LETTER U WITH MACRON
  // Ŭ  LATIN CAPITAL LETTER U WITH BREVE
  // Ů  LATIN CAPITAL LETTER U WITH RING ABOVE
  // Ű  LATIN CAPITAL LETTER U WITH DOUBLE ACUTE
  // Ų  LATIN CAPITAL LETTER U WITH OGONEK
  // Ư  LATIN CAPITAL LETTER U WITH HORN
  // Ǔ  LATIN CAPITAL LETTER U WITH CARON
  // Ǖ  LATIN CAPITAL LETTER U WITH DIAERESIS AND MACRON
  // Ǘ  LATIN CAPITAL LETTER U WITH DIAERESIS AND ACUTE
  // Ǚ  LATIN CAPITAL LETTER U WITH DIAERESIS AND CARON
  // Ǜ  LATIN CAPITAL LETTER U WITH DIAERESIS AND GRAVE
  // Ȕ  LATIN CAPITAL LETTER U WITH DOUBLE GRAVE
  // Ȗ  LATIN CAPITAL LETTER U WITH INVERTED BREVE
  // Ʉ  LATIN CAPITAL LETTER U BAR
  // ᴜ  LATIN LETTER SMALL CAPITAL U
  // ᵾ  LATIN SMALL CAPITAL LETTER U WITH STROKE
  // Ṳ  LATIN CAPITAL LETTER U WITH DIAERESIS BELOW
  // Ṵ  LATIN CAPITAL LETTER U WITH TILDE BELOW
  // Ṷ  LATIN CAPITAL LETTER U WITH CIRCUMFLEX BELOW
  // Ṹ  LATIN CAPITAL LETTER U WITH TILDE AND ACUTE
  // Ṻ  LATIN CAPITAL LETTER U WITH MACRON AND DIAERESIS
  // Ụ  LATIN CAPITAL LETTER U WITH DOT BELOW
  // Ủ  LATIN CAPITAL LETTER U WITH HOOK ABOVE
  // Ứ  LATIN CAPITAL LETTER U WITH HORN AND ACUTE
  // Ừ  LATIN CAPITAL LETTER U WITH HORN AND GRAVE
  // Ử  LATIN CAPITAL LETTER U WITH HORN AND HOOK ABOVE
  // Ữ  LATIN CAPITAL LETTER U WITH HORN AND TILDE
  // Ự  LATIN CAPITAL LETTER U WITH HORN AND DOT BELOW
  // Ⓤ  CIRCLED LATIN CAPITAL LETTER U
  // Ｕ  FULLWIDTH LATIN CAPITAL LETTER U
  (
    &[
      'Ù', 'Ú', 'Û', 'Ü', 'Ũ', 'Ū', 'Ŭ', 'Ů', 'Ű', 'Ų', 'Ư', 'Ǔ', 'Ǖ', 'Ǘ', 'Ǚ', 'Ǜ', 'Ȕ', 'Ȗ',
      'Ʉ', 'ᴜ', 'ᵾ', 'Ṳ', 'Ṵ', 'Ṷ', 'Ṹ', 'Ṻ', 'Ụ', 'Ủ', 'Ứ', 'Ừ', 'Ử', 'Ữ', 'Ự', 'Ⓤ', 'Ｕ',
    ],
    b"U",
  ),
  // ù  LATIN SMALL LETTER U WITH GRAVE
  // ú  LATIN SMALL LETTER U WITH ACUTE
  // û  LATIN SMALL LETTER U WITH CIRCUMFLEX
  // ü  LATIN SMALL LETTER U WITH DIAERESIS
  // ũ  LATIN SMALL LETTER U WITH TILDE
  // ū  LATIN SMALL LETTER U WITH MACRON
  // ŭ  LATIN SMALL LETTER U WITH BREVE
  // ů  LATIN SMALL LETTER U WITH RING ABOVE
  // ű  LATIN SMALL LETTER U WITH DOUBLE ACUTE
  // ų  LATIN SMALL LETTER U WITH OGONEK
  // ư  LATIN SMALL LETTER U WITH HORN
  // ǔ  LATIN SMALL LETTER U WITH CARON
  // ǖ  LATIN SMALL LETTER U WITH DIAERESIS AND MACRON
  // ǘ  LATIN SMALL LETTER U WITH DIAERESIS AND ACUTE
  // ǚ  LATIN SMALL LETTER U WITH DIAERESIS AND CARON
  // ǜ  LATIN SMALL LETTER U WITH DIAERESIS AND GRAVE
  // ȕ  LATIN SMALL LETTER U WITH DOUBLE GRAVE
  // ȗ  LATIN SMALL LETTER U WITH INVERTED BREVE
  // ʉ  LATIN SMALL LETTER U BAR
  // ᵤ  LATIN SUBSCRIPT SMALL LETTER U
  // ᶙ  LATIN SMALL LETTER U WITH RETROFLEX HOOK
  // ṳ  LATIN SMALL LETTER U WITH DIAERESIS BELOW
  // ṵ  LATIN SMALL LETTER U WITH TILDE BELOW
  // ṷ  LATIN SMALL LETTER U WITH CIRCUMFLEX BELOW
  // ṹ  LATIN SMALL LETTER U WITH TILDE AND ACUTE
  // ṻ  LATIN SMALL LETTER U WITH MACRON AND DIAERESIS
  // ụ  LATIN SMALL LETTER U WITH DOT BELOW
  // ủ  LATIN SMALL LETTER U WITH HOOK ABOVE
  // ứ  LATIN SMALL LETTER U WITH HORN AND ACUTE
  // ừ  LATIN SMALL LETTER U WITH HORN AND GRAVE
  // ử  LATIN SMALL LETTER U WITH HORN AND HOOK ABOVE
  // ữ  LATIN SMALL LETTER U WITH HORN AND TILDE
  // ự  LATIN SMALL LETTER U WITH HORN AND DOT BELOW
  // ⓤ  CIRCLED LATIN SMALL LETTER U
  // ｕ  FULLWIDTH LATIN SMALL LETTER U
  (
    &[
      'ù', 'ú', 'û', 'ü', 'ũ', 'ū', 'ŭ', 'ů', 'ű', 'ų', 'ư', 'ǔ', 'ǖ', 'ǘ', 'ǚ', 'ǜ', 'ȕ', 'ȗ',
      'ʉ', 'ᵤ', 'ᶙ', 'ṳ', 'ṵ', 'ṷ', 'ṹ', 'ṻ', 'ụ', 'ủ', 'ứ', 'ừ', 'ử', 'ữ', 'ự', 'ⓤ', 'ｕ',
    ],
    b"u",
  ),
  // ⒰  PARENTHESIZED LATIN SMALL LETTER U
  (&['⒰'], b"(u)"),
  // ᵫ  LATIN SMALL LETTER UE
  (&['ᵫ'], b"ue"),
  // Ʋ  LATIN CAPITAL LETTER V WITH HOOK
  // Ʌ  LATIN CAPITAL LETTER TURNED V
  // ᴠ  LATIN LETTER SMALL CAPITAL V
  // Ṽ  LATIN CAPITAL LETTER V WITH TILDE
  // Ṿ  LATIN CAPITAL LETTER V WITH DOT BELOW
  // Ỽ  LATIN CAPITAL LETTER MIDDLE-WELSH V
  // Ⓥ  CIRCLED LATIN CAPITAL LETTER V
  // Ꝟ  LATIN CAPITAL LETTER V WITH DIAGONAL STROKE
  // Ꝩ  LATIN CAPITAL LETTER VEND
  // Ｖ  FULLWIDTH LATIN CAPITAL LETTER V
  (&['Ʋ', 'Ʌ', 'ᴠ', 'Ṽ', 'Ṿ', 'Ỽ', 'Ⓥ', 'Ꝟ', 'Ꝩ', 'Ｖ'], b"V"),
  // ʋ  LATIN SMALL LETTER V WITH HOOK
  // ʌ  LATIN SMALL LETTER TURNED V
  // ᵥ  LATIN SUBSCRIPT SMALL LETTER V
  // ᶌ  LATIN SMALL LETTER V WITH PALATAL HOOK
  // ṽ  LATIN SMALL LETTER V WITH TILDE
  // ṿ  LATIN SMALL LETTER V WITH DOT BELOW
  // ⓥ  CIRCLED LATIN SMALL LETTER V
  // ⱱ  LATIN SMALL LETTER V WITH RIGHT HOOK
  // ⱴ  LATIN SMALL LETTER V WITH CURL
  // ꝟ  LATIN SMALL LETTER V WITH DIAGONAL STROKE
  // ｖ  FULLWIDTH LATIN SMALL LETTER V
  (
    &['ʋ', 'ʌ', 'ᵥ', 'ᶌ', 'ṽ', 'ṿ', 'ⓥ', 'ⱱ', 'ⱴ', 'ꝟ', 'ｖ'],
    b"v",
  ),
  // Ꝡ  LATIN CAPITAL LETTER VY
  (&['Ꝡ'], b"VY"),
  // ⒱  PARENTHESIZED LATIN SMALL LETTER V
  (&['⒱'], b"(v)"),
  // ꝡ  LATIN SMALL LETTER VY
  (&['ꝡ'], b"vy"),
  // Ŵ  LATIN CAPITAL LETTER W WITH CIRCUMFLEX
  // Ƿ  LATIN CAPITAL LETTER WYNN
  // ᴡ  LATIN LETTER SMALL CAPITAL W
  // Ẁ  LATIN CAPITAL LETTER W WITH GRAVE
  // Ẃ  LATIN CAPITAL LETTER W WITH ACUTE
  // Ẅ  LATIN CAPITAL LETTER W WITH DIAERESIS
  // Ẇ  LATIN CAPITAL LETTER W WITH DOT ABOVE
  // Ẉ  LATIN CAPITAL LETTER W WITH DOT BELOW
  // Ⓦ  CIRCLED LATIN CAPITAL LETTER W
  // Ⱳ  LATIN CAPITAL LETTER W WITH HOOK
  // Ｗ  FULLWIDTH LATIN CAPITAL LETTER W
  (
    &['Ŵ', 'Ƿ', 'ᴡ', 'Ẁ', 'Ẃ', 'Ẅ', 'Ẇ', 'Ẉ', 'Ⓦ', 'Ⱳ', 'Ｗ'],
    b"W",
  ),
  // ŵ  LATIN SMALL LETTER W WITH CIRCUMFLEX
  // ƿ  LATIN LETTER WYNN
  // ʍ  LATIN SMALL LETTER TURNED W
  // ẁ  LATIN SMALL LETTER W WITH GRAVE
  // ẃ  LATIN SMALL LETTER W WITH ACUTE
  // ẅ  LATIN SMALL LETTER W WITH DIAERESIS
  // ẇ  LATIN SMALL LETTER W WITH DOT ABOVE
  // ẉ  LATIN SMALL LETTER W WITH DOT BELOW
  // ẘ  LATIN SMALL LETTER W WITH RING ABOVE
  // ⓦ  CIRCLED LATIN SMALL LETTER W
  // ⱳ  LATIN SMALL LETTER W WITH HOOK
  // ｗ  FULLWIDTH LATIN SMALL LETTER W
  (
    &['ŵ', 'ƿ', 'ʍ', 'ẁ', 'ẃ', 'ẅ', 'ẇ', 'ẉ', 'ẘ', 'ⓦ', 'ⱳ', 'ｗ'],
    b"w",
  ),
  // ⒲  PARENTHESIZED LATIN SMALL LETTER W
  (&['⒲'], b"(w)"),
  // Ẋ  LATIN CAPITAL LETTER X WITH DOT ABOVE
  // Ẍ  LATIN CAPITAL LETTER X WITH DIAERESIS
  // Ⓧ  CIRCLED LATIN CAPITAL LETTER X
  // Ｘ  FULLWIDTH LATIN CAPITAL LETTER X
  (&['Ẋ', 'Ẍ', 'Ⓧ', 'Ｘ'], b"X"),
  // ᶍ  LATIN SMALL LETTER X WITH PALATAL HOOK
  // ẋ  LATIN SMALL LETTER X WITH DOT ABOVE
  // ẍ  LATIN SMALL LETTER X WITH DIAERESIS
  // ₓ  LATIN SUBSCRIPT SMALL LETTER X
  // ⓧ  CIRCLED LATIN SMALL LETTER X
  // ｘ  FULLWIDTH LATIN SMALL LETTER X
  (&['ᶍ', 'ẋ', 'ẍ', 'ₓ', 'ⓧ', 'ｘ'], b"x"),
  // ⒳  PARENTHESIZED LATIN SMALL LETTER X
  (&['⒳'], b"(x)"),
  // Ý  LATIN CAPITAL LETTER Y WITH ACUTE
  // Ŷ  LATIN CAPITAL LETTER Y WITH CIRCUMFLEX
  // Ÿ  LATIN CAPITAL LETTER Y WITH DIAERESIS
  // Ƴ  LATIN CAPITAL LETTER Y WITH HOOK
  // Ȳ  LATIN CAPITAL LETTER Y WITH MACRON
  // Ɏ  LATIN CAPITAL LETTER Y WITH STROKE
  // ʏ  LATIN LETTER SMALL CAPITAL Y
  // Ẏ  LATIN CAPITAL LETTER Y WITH DOT ABOVE
  // Ỳ  LATIN CAPITAL LETTER Y WITH GRAVE
  // Ỵ  LATIN CAPITAL LETTER Y WITH DOT BELOW
  // Ỷ  LATIN CAPITAL LETTER Y WITH HOOK ABOVE
  // Ỹ  LATIN CAPITAL LETTER Y WITH TILDE
  // Ỿ  LATIN CAPITAL LETTER Y WITH LOOP
  // Ⓨ  CIRCLED LATIN CAPITAL LETTER Y
  // Ｙ  FULLWIDTH LATIN CAPITAL LETTER Y
  (
    &[
      'Ý', 'Ŷ', 'Ÿ', 'Ƴ', 'Ȳ', 'Ɏ', 'ʏ', 'Ẏ', 'Ỳ', 'Ỵ', 'Ỷ', 'Ỹ', 'Ỿ', 'Ⓨ', 'Ｙ',
    ],
    b"Y",
  ),
  // ý  LATIN SMALL LETTER Y WITH ACUTE
  // ÿ  LATIN SMALL LETTER Y WITH DIAERESIS
  // ŷ  LATIN SMALL LETTER Y WITH CIRCUMFLEX
  // ƴ  LATIN SMALL LETTER Y WITH HOOK
  // ȳ  LATIN SMALL LETTER Y WITH MACRON
  // ɏ  LATIN SMALL LETTER Y WITH STROKE
  // ʎ  LATIN SMALL LETTER TURNED Y
  // ẏ  LATIN SMALL LETTER Y WITH DOT ABOVE
  // ẙ  LATIN SMALL LETTER Y WITH RING ABOVE
  // ỳ  LATIN SMALL LETTER Y WITH GRAVE
  // ỵ  LATIN SMALL LETTER Y WITH DOT BELOW
  // ỷ  LATIN SMALL LETTER Y WITH HOOK ABOVE
  // ỹ  LATIN SMALL LETTER Y WITH TILDE
  // ỿ  LATIN SMALL LETTER Y WITH LOOP
  // ⓨ  CIRCLED LATIN SMALL LETTER Y
  // ｙ  FULLWIDTH LATIN SMALL LETTER Y
  (
    &[
      'ý', 'ÿ', 'ŷ', 'ƴ', 'ȳ', 'ɏ', 'ʎ', 'ẏ', 'ẙ', 'ỳ', 'ỵ', 'ỷ', 'ỹ', 'ỿ', 'ⓨ', 'ｙ',
    ],
    b"y",
  ),
  // ⒴  PARENTHESIZED LATIN SMALL LETTER Y
  (&['⒴'], b"(y)"),
  // Ź  LATIN CAPITAL LETTER Z WITH ACUTE
  // Ż  LATIN CAPITAL LETTER Z WITH DOT ABOVE
  // Ž  LATIN CAPITAL LETTER Z WITH CARON
  // Ƶ  LATIN CAPITAL LETTER Z WITH STROKE
  // Ȝ  LATIN CAPITAL LETTER YOGH
  // Ȥ  LATIN CAPITAL LETTER Z WITH HOOK
  // ᴢ  LATIN LETTER SMALL CAPITAL Z
  // Ẑ  LATIN CAPITAL LETTER Z WITH CIRCUMFLEX
  // Ẓ  LATIN CAPITAL LETTER Z WITH DOT BELOW
  // Ẕ  LATIN CAPITAL LETTER Z WITH LINE BELOW
  // Ⓩ  CIRCLED LATIN CAPITAL LETTER Z
  // Ⱬ  LATIN CAPITAL LETTER Z WITH DESCENDER
  // Ꝣ  LATIN CAPITAL LETTER VISIGOTHIC Z
  // Ｚ  FULLWIDTH LATIN CAPITAL LETTER Z
  (
    &[
      'Ź', 'Ż', 'Ž', 'Ƶ', 'Ȝ', 'Ȥ', 'ᴢ', 'Ẑ', 'Ẓ', 'Ẕ', 'Ⓩ', 'Ⱬ', 'Ꝣ', 'Ｚ',
    ],
    b"Z",
  ),
  // ź  LATIN SMALL LETTER Z WITH ACUTE
  // ż  LATIN SMALL LETTER Z WITH DOT ABOVE
  // ž  LATIN SMALL LETTER Z WITH CARON
  // ƶ  LATIN SMALL LETTER Z WITH STROKE
  // ȝ  LATIN SMALL LETTER YOGH
  // ȥ  LATIN SMALL LETTER Z WITH HOOK
  // ɀ  LATIN SMALL LETTER Z WITH SWASH TAIL
  // ʐ  LATIN SMALL LETTER Z WITH RETROFLEX HOOK
  // ʑ  LATIN SMALL LETTER Z WITH CURL
  // ᵶ  LATIN SMALL LETTER Z WITH MIDDLE TILDE
  // ᶎ  LATIN SMALL LETTER Z WITH PALATAL HOOK
  // ẑ  LATIN SMALL LETTER Z WITH CIRCUMFLEX
  // ẓ  LATIN SMALL LETTER Z WITH DOT BELOW
  // ẕ  LATIN SMALL LETTER Z WITH LINE BELOW
  // ⓩ  CIRCLED LATIN SMALL LETTER Z
  // ⱬ  LATIN SMALL LETTER Z WITH DESCENDER
  // ꝣ  LATIN SMALL LETTER VISIGOTHIC Z
  // ｚ  FULLWIDTH LATIN SMALL LETTER Z
  (
    &[
      'ź', 'ż', 'ž', 'ƶ', 'ȝ', 'ȥ', 'ɀ', 'ʐ', 'ʑ', 'ᵶ', 'ᶎ', 'ẑ', 'ẓ', 'ẕ', 'ⓩ', 'ⱬ', 'ꝣ', 'ｚ',
    ],
    b"z",
  ),
  // ⒵  PARENTHESIZED LATIN SMALL LETTER Z
  (&['⒵'], b"(z)"),
  // ⁰  SUPERSCRIPT ZERO
  // ₀  SUBSCRIPT ZERO
  // ⓪  CIRCLED DIGIT ZERO
  // ⓿  NEGATIVE CIRCLED DIGIT ZERO
  // ０  FULLWIDTH DIGIT ZERO
  (&['⁰', '₀', '⓪', '⓿', '０'], b"0"),
  // ¹  SUPERSCRIPT ONE
  // ₁  SUBSCRIPT ONE
  // ①  CIRCLED DIGIT ONE
  // ⓵  DOUBLE CIRCLED DIGIT ONE
  // ❶  DINGBAT NEGATIVE CIRCLED DIGIT ONE
  // ➀  DINGBAT CIRCLED SANS-SERIF DIGIT ONE
  // ➊  DINGBAT NEGATIVE CIRCLED SANS-SERIF DIGIT ONE
  // １  FULLWIDTH DIGIT ONE
  (&['¹', '₁', '①', '⓵', '❶', '➀', '➊', '１'], b"1"),
  // ⒈  DIGIT ONE FULL STOP
  (&['⒈'], b"1."),
  // ⑴  PARENTHESIZED DIGIT ONE
  (&['⑴'], b"(1)"),
  // ²  SUPERSCRIPT TWO
  // ₂  SUBSCRIPT TWO
  // ②  CIRCLED DIGIT TWO
  // ⓶  DOUBLE CIRCLED DIGIT TWO
  // ❷  DINGBAT NEGATIVE CIRCLED DIGIT TWO
  // ➁  DINGBAT CIRCLED SANS-SERIF DIGIT TWO
  // ➋  DINGBAT NEGATIVE CIRCLED SANS-SERIF DIGIT TWO
  // ２  FULLWIDTH DIGIT TWO
  (&['²', '₂', '②', '⓶', '❷', '➁', '➋', '２'], b"2"),
  // ⒉  DIGIT TWO FULL STOP
  (&['⒉'], b"2."),
  // ⑵  PARENTHESIZED DIGIT TWO
  (&['⑵'], b"(2)"),
  // ³  SUPERSCRIPT THREE
  // ₃  SUBSCRIPT THREE
  // ③  CIRCLED DIGIT THREE
  // ⓷  DOUBLE CIRCLED DIGIT THREE
  // ❸  DINGBAT NEGATIVE CIRCLED DIGIT THREE
  // ➂  DINGBAT CIRCLED SANS-SERIF DIGIT THREE
  // ➌  DINGBAT NEGATIVE CIRCLED SANS-SERIF DIGIT THREE
  // ３  FULLWIDTH DIGIT THREE
  (&['³', '₃', '③', '⓷', '❸', '➂', '➌', '３'], b"3"),
  // ⒊  DIGIT THREE FULL STOP
  (&['⒊'], b"3."),
  // ⑶  PARENTHESIZED DIGIT THREE
  (&['⑶'], b"(3)"),
  // ⁴  SUPERSCRIPT FOUR
  // ₄  SUBSCRIPT FOUR
  // ④  CIRCLED DIGIT FOUR
  // ⓸  DOUBLE CIRCLED DIGIT FOUR
  // ❹  DINGBAT NEGATIVE CIRCLED DIGIT FOUR
  // ➃  DINGBAT CIRCLED SANS-SERIF DIGIT FOUR
  // ➍  DINGBAT NEGATIVE CIRCLED SANS-SERIF DIGIT FOUR
  // ４  FULLWIDTH DIGIT FOUR
  (&['⁴', '₄', '④', '⓸', '❹', '➃', '➍', '４'], b"4"),
  // ⒋  DIGIT FOUR FULL STOP
  (&['⒋'], b"4."),
  // ⑷  PARENTHESIZED DIGIT FOUR
  (&['⑷'], b"(4)"),
  // ⁵  SUPERSCRIPT FIVE
  // ₅  SUBSCRIPT FIVE
  // ⑤  CIRCLED DIGIT FIVE
  // ⓹  DOUBLE CIRCLED DIGIT FIVE
  // ❺  DINGBAT NEGATIVE CIRCLED DIGIT FIVE
  // ➄  DINGBAT CIRCLED SANS-SERIF DIGIT FIVE
  // ➎  DINGBAT NEGATIVE CIRCLED SANS-SERIF DIGIT FIVE
  // ５  FULLWIDTH DIGIT FIVE
  (&['⁵', '₅', '⑤', '⓹', '❺', '➄', '➎', '５'], b"5"),
  // ⒌  DIGIT FIVE FULL STOP
  (&['⒌'], b"5."),
  // ⑸  PARENTHESIZED DIGIT FIVE
  (&['⑸'], b"(5)"),
  // ⁶  SUPERSCRIPT SIX
  // ₆  SUBSCRIPT SIX
  // ⑥  CIRCLED DIGIT SIX
  // ⓺  DOUBLE CIRCLED DIGIT SIX
  // ❻  DINGBAT NEGATIVE CIRCLED DIGIT SIX
  // ➅  DINGBAT CIRCLED SANS-SERIF DIGIT SIX
  // ➏  DINGBAT NEGATIVE CIRCLED SANS-SERIF DIGIT SIX
  // ６  FULLWIDTH DIGIT SIX
  (&['⁶', '₆', '⑥', '⓺', '❻', '➅', '➏', '６'], b"6"),
  // ⒍  DIGIT SIX FULL STOP
  (&['⒍'], b"6."),
  // ⑹  PARENTHESIZED DIGIT SIX
  (&['⑹'], b"(6)"),
  // ⁷  SUPERSCRIPT SEVEN
  // ₇  SUBSCRIPT SEVEN
  // ⑦  CIRCLED DIGIT SEVEN
  // ⓻  DOUBLE CIRCLED DIGIT SEVEN
  // ❼  DINGBAT NEGATIVE CIRCLED DIGIT SEVEN
  // ➆  DINGBAT CIRCLED SANS-SERIF DIGIT SEVEN
  // ➐  DINGBAT NEGATIVE CIRCLED SANS-SERIF DIGIT SEVEN
  // ７  FULLWIDTH DIGIT SEVEN
  (&['⁷', '₇', '⑦', '⓻', '❼', '➆', '➐', '７'], b"7"),
  // ⒎  DIGIT SEVEN FULL STOP
  (&['⒎'], b"7."),
  // ⑺  PARENTHESIZED DIGIT SEVEN
  (&['⑺'], b"(7)"),
  // ⁸  SUPERSCRIPT EIGHT
  // ₈  SUBSCRIPT EIGHT
  // ⑧  CIRCLED DIGIT EIGHT
  // ⓼  DOUBLE CIRCLED DIGIT EIGHT
  // ❽  DINGBAT NEGATIVE CIRCLED DIGIT EIGHT
  // ➇  DINGBAT CIRCLED SANS-SERIF DIGIT EIGHT
  // ➑  DINGBAT NEGATIVE CIRCLED SANS-SERIF DIGIT EIGHT
  // ８  FULLWIDTH DIGIT EIGHT
  (&['⁸', '₈', '⑧', '⓼', '❽', '➇', '➑', '８'], b"8"),
  // ⒏  DIGIT EIGHT FULL STOP
  (&['⒏'], b"8."),
  // ⑻  PARENTHESIZED DIGIT EIGHT
  (&['⑻'], b"(8)"),
  // ⁹  SUPERSCRIPT NINE
  // ₉  SUBSCRIPT NINE
  // ⑨  CIRCLED DIGIT NINE
  // ⓽  DOUBLE CIRCLED DIGIT NINE
  // ❾  DINGBAT NEGATIVE CIRCLED DIGIT NINE
  // ➈  DINGBAT CIRCLED SANS-SERIF DIGIT NINE
  // ➒  DINGBAT NEGATIVE CIRCLED SANS-SERIF DIGIT NINE
  // ９  FULLWIDTH DIGIT NINE
  (&['⁹', '₉', '⑨', '⓽', '❾', '➈', '➒', '９'], b"9"),
  // ⒐  DIGIT NINE FULL STOP
  (&['⒐'], b"9."),
  // ⑼  PARENTHESIZED DIGIT NINE
  (&['⑼'], b"(9)"),
  // ⑩  CIRCLED NUMBER TEN
  // ⓾  DOUBLE CIRCLED NUMBER TEN
  // ❿  DINGBAT NEGATIVE CIRCLED NUMBER TEN
  // ➉  DINGBAT CIRCLED SANS-SERIF NUMBER TEN
  // ➓  DINGBAT NEGATIVE CIRCLED SANS-SERIF NUMBER TEN
  (&['⑩', '⓾', '❿', '➉', '➓'], b"10"),
  // ⒑  NUMBER TEN FULL STOP
  (&['⒑'], b"10."),
  // ⑽  PARENTHESIZED NUMBER TEN
  (&['⑽'], b"(10)"),
  // ⑪  CIRCLED NUMBER ELEVEN
  // ⓫  NEGATIVE CIRCLED NUMBER ELEVEN
  (&['⑪', '⓫'], b"11"),
  // ⒒  NUMBER ELEVEN FULL STOP
  (&['⒒'], b"11."),
  // ⑾  PARENTHESIZED NUMBER ELEVEN
  (&['⑾'], b"(11)"),
  // ⑫  CIRCLED NUMBER TWELVE
  // ⓬  NEGATIVE CIRCLED NUMBER TWELVE
  (&['⑫', '⓬'], b"12"),
  // ⒓  NUMBER TWELVE FULL STOP
  (&['⒓'], b"12."),
  // ⑿  PARENTHESIZED NUMBER TWELVE
  (&['⑿'], b"(12)"),
  // ⑬  CIRCLED NUMBER THIRTEEN
  // ⓭  NEGATIVE CIRCLED NUMBER THIRTEEN
  (&['⑬', '⓭'], b"13"),
  // ⒔  NUMBER THIRTEEN FULL STOP
  (&['⒔'], b"13."),
  // ⒀  PARENTHESIZED NUMBER THIRTEEN
  (&['⒀'], b"(13)"),
  // ⑭  CIRCLED NUMBER FOURTEEN
  // ⓮  NEGATIVE CIRCLED NUMBER FOURTEEN
  (&['⑭', '⓮'], b"14"),
  // ⒕  NUMBER FOURTEEN FULL STOP
  (&['⒕'], b"14."),
  // ⒁  PARENTHESIZED NUMBER FOURTEEN
  (&['⒁'], b"(14)"),
  // ⑮  CIRCLED NUMBER FIFTEEN
  // ⓯  NEGATIVE CIRCLED NUMBER FIFTEEN
  (&['⑮', '⓯'], b"15"),
  // ⒖  NUMBER FIFTEEN FULL STOP
  (&['⒖'], b"15."),
  // ⒂  PARENTHESIZED NUMBER FIFTEEN
  (&['⒂'], b"(15)"),
  // ⑯  CIRCLED NUMBER SIXTEEN
  // ⓰  NEGATIVE CIRCLED NUMBER SIXTEEN
  (&['⑯', '⓰'], b"16"),
  // ⒗  NUMBER SIXTEEN FULL STOP
  (&['⒗'], b"16."),
  // ⒃  PARENTHESIZED NUMBER SIXTEEN
  (&['⒃'], b"(16)"),
  // ⑰  CIRCLED NUMBER SEVENTEEN
  // ⓱  NEGATIVE CIRCLED NUMBER SEVENTEEN
  (&['⑰', '⓱'], b"17"),
  // ⒘  NUMBER SEVENTEEN FULL STOP
  (&['⒘'], b"17."),
  // ⒄  PARENTHESIZED NUMBER SEVENTEEN
  (&['⒄'], b"(17)"),
  // ⑱  CIRCLED NUMBER EIGHTEEN
  // ⓲  NEGATIVE CIRCLED NUMBER EIGHTEEN
  (&['⑱', '⓲'], b"18"),
  // ⒙  NUMBER EIGHTEEN FULL STOP
  (&['⒙'], b"18."),
  // ⒅  PARENTHESIZED NUMBER EIGHTEEN
  (&['⒅'], b"(18)"),
  // ⑲  CIRCLED NUMBER NINETEEN
  // ⓳  NEGATIVE CIRCLED NUMBER NINETEEN
  (&['⑲', '⓳'], b"19"),
  // ⒚  NUMBER NINETEEN FULL STOP
  (&['⒚'], b"19."),
  // ⒆  PARENTHESIZED NUMBER NINETEEN
  (&['⒆'], b"(19)"),
  // ⑳  CIRCLED NUMBER TWENTY
  // ⓴  NEGATIVE CIRCLED NUMBER TWENTY
  (&['⑳', '⓴'], b"20"),
  // ⒛  NUMBER TWENTY FULL STOP
  (&['⒛'], b"20."),
  // ⒇  PARENTHESIZED NUMBER TWENTY
  (&['⒇'], b"(20)"),
  // «  LEFT-POINTING DOUBLE ANGLE QUOTATION MARK
  // »  RIGHT-POINTING DOUBLE ANGLE QUOTATION MARK
  // “  LEFT DOUBLE QUOTATION MARK
  // ”  RIGHT DOUBLE QUOTATION MARK
  // „  DOUBLE LOW-9 QUOTATION MARK
  // ″  DOUBLE PRIME
  // ‶  REVERSED DOUBLE PRIME
  // ❝  HEAVY DOUBLE TURNED COMMA QUOTATION MARK ORNAMENT
  // ❞  HEAVY DOUBLE COMMA QUOTATION MARK ORNAMENT
  // ❮  HEAVY LEFT-POINTING ANGLE QUOTATION MARK ORNAMENT
  // ❯  HEAVY RIGHT-POINTING ANGLE QUOTATION MARK ORNAMENT
  // ＂  FULLWIDTH QUOTATION MARK
  (
    &['«', '»', '“', '”', '„', '″', '‶', '❝', '❞', '❮', '❯', '＂'],
    b"\"",
  ),
  // ‘  LEFT SINGLE QUOTATION MARK
  // ’  RIGHT SINGLE QUOTATION MARK
  // ‚  SINGLE LOW-9 QUOTATION MARK
  // ‛  SINGLE HIGH-REVERSED-9 QUOTATION MARK
  // ′  PRIME
  // ‵  REVERSED PRIME
  // ‹  SINGLE LEFT-POINTING ANGLE QUOTATION MARK
  // ›  SINGLE RIGHT-POINTING ANGLE QUOTATION MARK
  // ❛  HEAVY SINGLE TURNED COMMA QUOTATION MARK ORNAMENT
  // ❜  HEAVY SINGLE COMMA QUOTATION MARK ORNAMENT
  // ＇  FULLWIDTH APOSTROPHE
  (
    &['‘', '’', '‚', '‛', '′', '‵', '‹', '›', '❛', '❜', '＇'],
    b"'",
  ),
  // ‐  HYPHEN
  // ‑  NON-BREAKING HYPHEN
  // ‒  FIGURE DASH
  // –  EN DASH
  // —  EM DASH
  // ⁻  SUPERSCRIPT MINUS
  // ₋  SUBSCRIPT MINUS
  // －  FULLWIDTH HYPHEN-MINUS
  (&['‐', '‑', '‒', '–', '—', '⁻', '₋', '－'], b"-"),
  // ⁅  LEFT SQUARE BRACKET WITH QUILL
  // ❲  LIGHT LEFT TORTOISE SHELL BRACKET ORNAMENT
  // ［  FULLWIDTH LEFT SQUARE BRACKET
  (&['⁅', '❲', '［'], b"["),
  // ⁆  RIGHT SQUARE BRACKET WITH QUILL
  // ❳  LIGHT RIGHT TORTOISE SHELL BRACKET ORNAMENT
  // ］  FULLWIDTH RIGHT SQUARE BRACKET
  (&['⁆', '❳', '］'], b"]"),
  // ⁽  SUPERSCRIPT LEFT PARENTHESIS
  // ₍  SUBSCRIPT LEFT PARENTHESIS
  // ❨  MEDIUM LEFT PARENTHESIS ORNAMENT
  // ❪  MEDIUM FLATTENED LEFT PARENTHESIS ORNAMENT
  // （  FULLWIDTH LEFT PARENTHESIS
  (&['⁽', '₍', '❨', '❪', '（'], b"("),
  // ⸨  LEFT DOUBLE PARENTHESIS
  (&['⸨'], b"(("),
  // ⁾  SUPERSCRIPT RIGHT PARENTHESIS
  // ₎  SUBSCRIPT RIGHT PARENTHESIS
  // ❩  MEDIUM RIGHT PARENTHESIS ORNAMENT
  // ❫  MEDIUM FLATTENED RIGHT PARENTHESIS ORNAMENT
  // ）  FULLWIDTH RIGHT PARENTHESIS
  (&['⁾', '₎', '❩', '❫', '）'], b")"),
  // ⸩  RIGHT DOUBLE PARENTHESIS
  (&['⸩'], b"))"),
  // ❬  MEDIUM LEFT-POINTING ANGLE BRACKET ORNAMENT
  // ❰  HEAVY LEFT-POINTING ANGLE BRACKET ORNAMENT
  // ＜  FULLWIDTH LESS-THAN SIGN
  (&['❬', '❰', '＜'], b"<"),
  // ❭  MEDIUM RIGHT-POINTING ANGLE BRACKET ORNAMENT
  // ❱  HEAVY RIGHT-POINTING ANGLE BRACKET ORNAMENT
  // ＞  FULLWIDTH GREATER-THAN SIGN
  (&['❭', '❱', '＞'], b">"),
  // ❴  MEDIUM LEFT CURLY BRACKET ORNAMENT
  // ｛  FULLWIDTH LEFT CURLY BRACKET
  (&['❴', '｛'], b"{"),
  // ❵  MEDIUM RIGHT CURLY BRACKET ORNAMENT
  // ｝  FULLWIDTH RIGHT CURLY BRACKET
  (&['❵', '｝'], b"}"),
  // ⁺  SUPERSCRIPT PLUS SIGN
  // ₊  SUBSCRIPT PLUS SIGN
  // ＋  FULLWIDTH PLUS SIGN
  (&['⁺', '₊', '＋'], b"+"),
  // ⁼  SUPERSCRIPT EQUALS SIGN
  // ₌  SUBSCRIPT EQUALS SIGN
  // ＝  FULLWIDTH EQUALS SIGN
  (&['⁼', '₌', '＝'], b"="),
  // ！  FULLWIDTH EXCLAMATION MARK
  (&['！'], b"!"),
  // ‼  DOUBLE EXCLAMATION MARK
  (&['‼'], b"!!"),
  // ⁉  EXCLAMATION QUESTION MARK
  (&['⁉'], b"!?"),
  // ＃  FULLWIDTH NUMBER SIGN
  (&['＃'], b"#"),
  // ＄  FULLWIDTH DOLLAR SIGN
  (&['＄'], b"$"),
  // ⁒  COMMERCIAL MINUS SIGN
  // ％  FULLWIDTH PERCENT SIGN
  (&['⁒', '％'], b"%"),
  // ＆  FULLWIDTH AMPERSAND
  (&['＆'], b"&"),
  // ⁎  LOW ASTERISK
  // ＊  FULLWIDTH ASTERISK
  (&['⁎', '＊'], b"*"),
  // ，  FULLWIDTH COMMA
  (&['，'], b","),
  // ．  FULLWIDTH FULL STOP
  (&['．'], b"."),
  // ⁄  FRACTION SLASH
  // ／  FULLWIDTH SOLIDUS
  (&['⁄', '／'], b"/"),
  // ：  FULLWIDTH COLON
  (&['：'], b":"),
  // ⁏  REVERSED SEMICOLON
  // ；  FULLWIDTH SEMICOLON
  (&['⁏', '；'], b";"),
  // ？  FULLWIDTH QUESTION MARK
  (&['？'], b"?"),
  // ⁇  DOUBLE QUESTION MARK
  (&['⁇'], b"??"),
  // ⁈  QUESTION EXCLAMATION MARK
  (&['⁈'], b"?!"),
  // ＠  FULLWIDTH COMMERCIAL AT
  (&['＠'], b"@"),
  // ＼  FULLWIDTH REVERSE SOLIDUS
  (&['＼'], b"\\"),
  // ‸  CARET
  // ＾  FULLWIDTH CIRCUMFLEX ACCENT
  (&['‸', '＾'], b"^"),
  // ＿  FULLWIDTH LOW LINE
  (&['＿'], b"_"),
  // ⁓  SWUNG DASH
  // ～  FULLWIDTH TILDE
  (&['⁓', '～'], b"~"),
]);
