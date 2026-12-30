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

/// Folds letters, numbers and symbols with ASCII equivalents, leaving all other
/// characters unchanged. Each folded character produces at most four ASCII characters.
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

  /// Optionally emits the original token at the same position after a changed token.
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
    // Worst-case length required.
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

  fn need_to_preserve(input: &[char], output: &[char]) -> bool {
    input != output
  }

  /// Folds a subrange into a caller-provided buffer and returns the new output position.
  /// Reserve up to four output characters for each input character.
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

// The switch covers 14 BMP pages. Index zero denotes an unchanged character.
// Build the page and replacement indices at compile time in source case order.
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

static FOLDINGS: Foldings = Foldings::new(&[
  (
    &[
      'À', 'Á', 'Â', 'Ã', 'Ä', 'Å', 'Ā', 'Ă', 'Ą', 'Ə', 'Ǎ', 'Ǟ', 'Ǡ', 'Ǻ', 'Ȁ', 'Ȃ', 'Ȧ', 'Ⱥ',
      'ᴀ', 'Ḁ', 'Ạ', 'Ả', 'Ấ', 'Ầ', 'Ẩ', 'Ẫ', 'Ậ', 'Ắ', 'Ằ', 'Ẳ', 'Ẵ', 'Ặ', 'Ⓐ', 'Ａ',
    ],
    b"A",
  ),
  (
    &[
      'à', 'á', 'â', 'ã', 'ä', 'å', 'ā', 'ă', 'ą', 'ǎ', 'ǟ', 'ǡ', 'ǻ', 'ȁ', 'ȃ', 'ȧ', 'ɐ', 'ə',
      'ɚ', 'ᶏ', 'ᶕ', 'ḁ', 'ẚ', 'ạ', 'ả', 'ấ', 'ầ', 'ẩ', 'ẫ', 'ậ', 'ắ', 'ằ', 'ẳ', 'ẵ', 'ặ', 'ₐ',
      'ₔ', 'ⓐ', 'ⱥ', 'Ɐ', 'ａ',
    ],
    b"a",
  ),
  (&['Ꜳ'], b"AA"),
  (&['Æ', 'Ǣ', 'Ǽ', 'ᴁ'], b"AE"),
  (&['Ꜵ'], b"AO"),
  (&['Ꜷ'], b"AU"),
  (&['Ꜹ', 'Ꜻ'], b"AV"),
  (&['Ꜽ'], b"AY"),
  (&['⒜'], b"(a)"),
  (&['ꜳ'], b"aa"),
  (&['æ', 'ǣ', 'ǽ', 'ᴂ'], b"ae"),
  (&['ꜵ'], b"ao"),
  (&['ꜷ'], b"au"),
  (&['ꜹ', 'ꜻ'], b"av"),
  (&['ꜽ'], b"ay"),
  (&['Ɓ', 'Ƃ', 'Ƀ', 'ʙ', 'ᴃ', 'Ḃ', 'Ḅ', 'Ḇ', 'Ⓑ', 'Ｂ'], b"B"),
  (&['ƀ', 'ƃ', 'ɓ', 'ᵬ', 'ᶀ', 'ḃ', 'ḅ', 'ḇ', 'ⓑ', 'ｂ'], b"b"),
  (&['⒝'], b"(b)"),
  (
    &['Ç', 'Ć', 'Ĉ', 'Ċ', 'Č', 'Ƈ', 'Ȼ', 'ʗ', 'ᴄ', 'Ḉ', 'Ⓒ', 'Ｃ'],
    b"C",
  ),
  (
    &[
      'ç', 'ć', 'ĉ', 'ċ', 'č', 'ƈ', 'ȼ', 'ɕ', 'ḉ', 'ↄ', 'ⓒ', 'Ꜿ', 'ꜿ', 'ｃ',
    ],
    b"c",
  ),
  (&['⒞'], b"(c)"),
  (
    &[
      'Ð', 'Ď', 'Đ', 'Ɖ', 'Ɗ', 'Ƌ', 'ᴅ', 'ᴆ', 'Ḋ', 'Ḍ', 'Ḏ', 'Ḑ', 'Ḓ', 'Ⓓ', 'Ꝺ', 'Ｄ',
    ],
    b"D",
  ),
  (
    &[
      'ð', 'ď', 'đ', 'ƌ', 'ȡ', 'ɖ', 'ɗ', 'ᵭ', 'ᶁ', 'ᶑ', 'ḋ', 'ḍ', 'ḏ', 'ḑ', 'ḓ', 'ⓓ', 'ꝺ', 'ｄ',
    ],
    b"d",
  ),
  (&['Ǆ', 'Ǳ'], b"DZ"),
  (&['ǅ', 'ǲ'], b"Dz"),
  (&['⒟'], b"(d)"),
  (&['ȸ'], b"db"),
  (&['ǆ', 'ǳ', 'ʣ', 'ʥ'], b"dz"),
  (
    &[
      'È', 'É', 'Ê', 'Ë', 'Ē', 'Ĕ', 'Ė', 'Ę', 'Ě', 'Ǝ', 'Ɛ', 'Ȅ', 'Ȇ', 'Ȩ', 'Ɇ', 'ᴇ', 'Ḕ', 'Ḗ',
      'Ḙ', 'Ḛ', 'Ḝ', 'Ẹ', 'Ẻ', 'Ẽ', 'Ế', 'Ề', 'Ể', 'Ễ', 'Ệ', 'Ⓔ', 'ⱻ', 'Ｅ',
    ],
    b"E",
  ),
  (
    &[
      'è', 'é', 'ê', 'ë', 'ē', 'ĕ', 'ė', 'ę', 'ě', 'ǝ', 'ȅ', 'ȇ', 'ȩ', 'ɇ', 'ɘ', 'ɛ', 'ɜ', 'ɝ',
      'ɞ', 'ʚ', 'ᴈ', 'ᶒ', 'ᶓ', 'ᶔ', 'ḕ', 'ḗ', 'ḙ', 'ḛ', 'ḝ', 'ẹ', 'ẻ', 'ẽ', 'ế', 'ề', 'ể', 'ễ',
      'ệ', 'ₑ', 'ⓔ', 'ⱸ', 'ｅ',
    ],
    b"e",
  ),
  (&['⒠'], b"(e)"),
  (&['Ƒ', 'Ḟ', 'Ⓕ', 'ꜰ', 'Ꝼ', 'ꟻ', 'Ｆ'], b"F"),
  (&['ƒ', 'ᵮ', 'ᶂ', 'ḟ', 'ẛ', 'ⓕ', 'ꝼ', 'ｆ'], b"f"),
  (&['⒡'], b"(f)"),
  (&['ﬀ'], b"ff"),
  (&['ﬃ'], b"ffi"),
  (&['ﬄ'], b"ffl"),
  (&['ﬁ'], b"fi"),
  (&['ﬂ'], b"fl"),
  (
    &[
      'Ĝ', 'Ğ', 'Ġ', 'Ģ', 'Ɠ', 'Ǥ', 'ǥ', 'Ǧ', 'ǧ', 'Ǵ', 'ɢ', 'ʛ', 'Ḡ', 'Ⓖ', 'Ᵹ', 'Ꝿ', 'Ｇ',
    ],
    b"G",
  ),
  (
    &[
      'ĝ', 'ğ', 'ġ', 'ģ', 'ǵ', 'ɠ', 'ɡ', 'ᵷ', 'ᵹ', 'ᶃ', 'ḡ', 'ⓖ', 'ꝿ', 'ｇ',
    ],
    b"g",
  ),
  (&['⒢'], b"(g)"),
  (
    &[
      'Ĥ', 'Ħ', 'Ȟ', 'ʜ', 'Ḣ', 'Ḥ', 'Ḧ', 'Ḩ', 'Ḫ', 'Ⓗ', 'Ⱨ', 'Ⱶ', 'Ｈ',
    ],
    b"H",
  ),
  (
    &[
      'ĥ', 'ħ', 'ȟ', 'ɥ', 'ɦ', 'ʮ', 'ʯ', 'ḣ', 'ḥ', 'ḧ', 'ḩ', 'ḫ', 'ẖ', 'ⓗ', 'ⱨ', 'ⱶ', 'ｈ',
    ],
    b"h",
  ),
  (&['Ƕ'], b"HV"),
  (&['⒣'], b"(h)"),
  (&['ƕ'], b"hv"),
  (
    &[
      'Ì', 'Í', 'Î', 'Ï', 'Ĩ', 'Ī', 'Ĭ', 'Į', 'İ', 'Ɩ', 'Ɨ', 'Ǐ', 'Ȉ', 'Ȋ', 'ɪ', 'ᵻ', 'Ḭ', 'Ḯ',
      'Ỉ', 'Ị', 'Ⓘ', 'ꟾ', 'Ｉ',
    ],
    b"I",
  ),
  (
    &[
      'ì', 'í', 'î', 'ï', 'ĩ', 'ī', 'ĭ', 'į', 'ı', 'ǐ', 'ȉ', 'ȋ', 'ɨ', 'ᴉ', 'ᵢ', 'ᵼ', 'ᶖ', 'ḭ',
      'ḯ', 'ỉ', 'ị', 'ⁱ', 'ⓘ', 'ｉ',
    ],
    b"i",
  ),
  (&['Ĳ'], b"IJ"),
  (&['⒤'], b"(i)"),
  (&['ĳ'], b"ij"),
  (&['Ĵ', 'Ɉ', 'ᴊ', 'Ⓙ', 'Ｊ'], b"J"),
  (&['ĵ', 'ǰ', 'ȷ', 'ɉ', 'ɟ', 'ʄ', 'ʝ', 'ⓙ', 'ⱼ', 'ｊ'], b"j"),
  (&['⒥'], b"(j)"),
  (
    &[
      'Ķ', 'Ƙ', 'Ǩ', 'ᴋ', 'Ḱ', 'Ḳ', 'Ḵ', 'Ⓚ', 'Ⱪ', 'Ꝁ', 'Ꝃ', 'Ꝅ', 'Ｋ',
    ],
    b"K",
  ),
  (
    &[
      'ķ', 'ƙ', 'ǩ', 'ʞ', 'ᶄ', 'ḱ', 'ḳ', 'ḵ', 'ⓚ', 'ⱪ', 'ꝁ', 'ꝃ', 'ꝅ', 'ｋ',
    ],
    b"k",
  ),
  (&['⒦'], b"(k)"),
  (
    &[
      'Ĺ', 'Ļ', 'Ľ', 'Ŀ', 'Ł', 'Ƚ', 'ʟ', 'ᴌ', 'Ḷ', 'Ḹ', 'Ḻ', 'Ḽ', 'Ⓛ', 'Ⱡ', 'Ɫ', 'Ꝇ', 'Ꝉ', 'Ꞁ',
      'Ｌ',
    ],
    b"L",
  ),
  (
    &[
      'ĺ', 'ļ', 'ľ', 'ŀ', 'ł', 'ƚ', 'ȴ', 'ɫ', 'ɬ', 'ɭ', 'ᶅ', 'ḷ', 'ḹ', 'ḻ', 'ḽ', 'ⓛ', 'ⱡ', 'ꝇ',
      'ꝉ', 'ꞁ', 'ｌ',
    ],
    b"l",
  ),
  (&['Ǉ'], b"LJ"),
  (&['Ỻ'], b"LL"),
  (&['ǈ'], b"Lj"),
  (&['⒧'], b"(l)"),
  (&['ǉ'], b"lj"),
  (&['ỻ'], b"ll"),
  (&['ʪ'], b"ls"),
  (&['ʫ'], b"lz"),
  (&['Ɯ', 'ᴍ', 'Ḿ', 'Ṁ', 'Ṃ', 'Ⓜ', 'Ɱ', 'ꟽ', 'ꟿ', 'Ｍ'], b"M"),
  (&['ɯ', 'ɰ', 'ɱ', 'ᵯ', 'ᶆ', 'ḿ', 'ṁ', 'ṃ', 'ⓜ', 'ｍ'], b"m"),
  (&['⒨'], b"(m)"),
  (
    &[
      'Ñ', 'Ń', 'Ņ', 'Ň', 'Ŋ', 'Ɲ', 'Ǹ', 'Ƞ', 'ɴ', 'ᴎ', 'Ṅ', 'Ṇ', 'Ṉ', 'Ṋ', 'Ⓝ', 'Ｎ',
    ],
    b"N",
  ),
  (
    &[
      'ñ', 'ń', 'ņ', 'ň', 'ŉ', 'ŋ', 'ƞ', 'ǹ', 'ȵ', 'ɲ', 'ɳ', 'ᵰ', 'ᶇ', 'ṅ', 'ṇ', 'ṉ', 'ṋ', 'ⁿ',
      'ⓝ', 'ｎ',
    ],
    b"n",
  ),
  (&['Ǌ'], b"NJ"),
  (&['ǋ'], b"Nj"),
  (&['⒩'], b"(n)"),
  (&['ǌ'], b"nj"),
  (
    &[
      'Ò', 'Ó', 'Ô', 'Õ', 'Ö', 'Ø', 'Ō', 'Ŏ', 'Ő', 'Ɔ', 'Ɵ', 'Ơ', 'Ǒ', 'Ǫ', 'Ǭ', 'Ǿ', 'Ȍ', 'Ȏ',
      'Ȫ', 'Ȭ', 'Ȯ', 'Ȱ', 'ᴏ', 'ᴐ', 'Ṍ', 'Ṏ', 'Ṑ', 'Ṓ', 'Ọ', 'Ỏ', 'Ố', 'Ồ', 'Ổ', 'Ỗ', 'Ộ', 'Ớ',
      'Ờ', 'Ở', 'Ỡ', 'Ợ', 'Ⓞ', 'Ꝋ', 'Ꝍ', 'Ｏ',
    ],
    b"O",
  ),
  (
    &[
      'ò', 'ó', 'ô', 'õ', 'ö', 'ø', 'ō', 'ŏ', 'ő', 'ơ', 'ǒ', 'ǫ', 'ǭ', 'ǿ', 'ȍ', 'ȏ', 'ȫ', 'ȭ',
      'ȯ', 'ȱ', 'ɔ', 'ɵ', 'ᴖ', 'ᴗ', 'ᶗ', 'ṍ', 'ṏ', 'ṑ', 'ṓ', 'ọ', 'ỏ', 'ố', 'ồ', 'ổ', 'ỗ', 'ộ',
      'ớ', 'ờ', 'ở', 'ỡ', 'ợ', 'ₒ', 'ⓞ', 'ⱺ', 'ꝋ', 'ꝍ', 'ｏ',
    ],
    b"o",
  ),
  (&['Œ', 'ɶ'], b"OE"),
  (&['Ꝏ'], b"OO"),
  (&['Ȣ', 'ᴕ'], b"OU"),
  (&['⒪'], b"(o)"),
  (&['œ', 'ᴔ'], b"oe"),
  (&['ꝏ'], b"oo"),
  (&['ȣ'], b"ou"),
  (&['Ƥ', 'ᴘ', 'Ṕ', 'Ṗ', 'Ⓟ', 'Ᵽ', 'Ꝑ', 'Ꝓ', 'Ꝕ', 'Ｐ'], b"P"),
  (
    &['ƥ', 'ᵱ', 'ᵽ', 'ᶈ', 'ṕ', 'ṗ', 'ⓟ', 'ꝑ', 'ꝓ', 'ꝕ', 'ꟼ', 'ｐ'],
    b"p",
  ),
  (&['⒫'], b"(p)"),
  (&['Ɋ', 'Ⓠ', 'Ꝗ', 'Ꝙ', 'Ｑ'], b"Q"),
  (&['ĸ', 'ɋ', 'ʠ', 'ⓠ', 'ꝗ', 'ꝙ', 'ｑ'], b"q"),
  (&['⒬'], b"(q)"),
  (&['ȹ'], b"qp"),
  (
    &[
      'Ŕ', 'Ŗ', 'Ř', 'Ȑ', 'Ȓ', 'Ɍ', 'ʀ', 'ʁ', 'ᴙ', 'ᴚ', 'Ṙ', 'Ṛ', 'Ṝ', 'Ṟ', 'Ⓡ', 'Ɽ', 'Ꝛ', 'Ꞃ',
      'Ｒ',
    ],
    b"R",
  ),
  (
    &[
      'ŕ', 'ŗ', 'ř', 'ȑ', 'ȓ', 'ɍ', 'ɼ', 'ɽ', 'ɾ', 'ɿ', 'ᵣ', 'ᵲ', 'ᵳ', 'ᶉ', 'ṙ', 'ṛ', 'ṝ', 'ṟ',
      'ⓡ', 'ꝛ', 'ꞃ', 'ｒ',
    ],
    b"r",
  ),
  (&['⒭'], b"(r)"),
  (
    &[
      'Ś', 'Ŝ', 'Ş', 'Š', 'Ș', 'Ṡ', 'Ṣ', 'Ṥ', 'Ṧ', 'Ṩ', 'Ⓢ', 'ꜱ', 'ꞅ', 'Ｓ',
    ],
    b"S",
  ),
  (
    &[
      'ś', 'ŝ', 'ş', 'š', 'ſ', 'ș', 'ȿ', 'ʂ', 'ᵴ', 'ᶊ', 'ṡ', 'ṣ', 'ṥ', 'ṧ', 'ṩ', 'ẜ', 'ẝ', 'ⓢ',
      'Ꞅ', 'ｓ',
    ],
    b"s",
  ),
  (&['ẞ'], b"SS"),
  (&['⒮'], b"(s)"),
  (&['ß'], b"ss"),
  (&['ﬆ'], b"st"),
  (
    &[
      'Ţ', 'Ť', 'Ŧ', 'Ƭ', 'Ʈ', 'Ț', 'Ⱦ', 'ᴛ', 'Ṫ', 'Ṭ', 'Ṯ', 'Ṱ', 'Ⓣ', 'Ꞇ', 'Ｔ',
    ],
    b"T",
  ),
  (
    &[
      'ţ', 'ť', 'ŧ', 'ƫ', 'ƭ', 'ț', 'ȶ', 'ʇ', 'ʈ', 'ᵵ', 'ṫ', 'ṭ', 'ṯ', 'ṱ', 'ẗ', 'ⓣ', 'ⱦ', 'ｔ',
    ],
    b"t",
  ),
  (&['Þ', 'Ꝧ'], b"TH"),
  (&['Ꜩ'], b"TZ"),
  (&['⒯'], b"(t)"),
  (&['ʨ'], b"tc"),
  (&['þ', 'ᵺ', 'ꝧ'], b"th"),
  (&['ʦ'], b"ts"),
  (&['ꜩ'], b"tz"),
  (
    &[
      'Ù', 'Ú', 'Û', 'Ü', 'Ũ', 'Ū', 'Ŭ', 'Ů', 'Ű', 'Ų', 'Ư', 'Ǔ', 'Ǖ', 'Ǘ', 'Ǚ', 'Ǜ', 'Ȕ', 'Ȗ',
      'Ʉ', 'ᴜ', 'ᵾ', 'Ṳ', 'Ṵ', 'Ṷ', 'Ṹ', 'Ṻ', 'Ụ', 'Ủ', 'Ứ', 'Ừ', 'Ử', 'Ữ', 'Ự', 'Ⓤ', 'Ｕ',
    ],
    b"U",
  ),
  (
    &[
      'ù', 'ú', 'û', 'ü', 'ũ', 'ū', 'ŭ', 'ů', 'ű', 'ų', 'ư', 'ǔ', 'ǖ', 'ǘ', 'ǚ', 'ǜ', 'ȕ', 'ȗ',
      'ʉ', 'ᵤ', 'ᶙ', 'ṳ', 'ṵ', 'ṷ', 'ṹ', 'ṻ', 'ụ', 'ủ', 'ứ', 'ừ', 'ử', 'ữ', 'ự', 'ⓤ', 'ｕ',
    ],
    b"u",
  ),
  (&['⒰'], b"(u)"),
  (&['ᵫ'], b"ue"),
  (&['Ʋ', 'Ʌ', 'ᴠ', 'Ṽ', 'Ṿ', 'Ỽ', 'Ⓥ', 'Ꝟ', 'Ꝩ', 'Ｖ'], b"V"),
  (
    &['ʋ', 'ʌ', 'ᵥ', 'ᶌ', 'ṽ', 'ṿ', 'ⓥ', 'ⱱ', 'ⱴ', 'ꝟ', 'ｖ'],
    b"v",
  ),
  (&['Ꝡ'], b"VY"),
  (&['⒱'], b"(v)"),
  (&['ꝡ'], b"vy"),
  (
    &['Ŵ', 'Ƿ', 'ᴡ', 'Ẁ', 'Ẃ', 'Ẅ', 'Ẇ', 'Ẉ', 'Ⓦ', 'Ⱳ', 'Ｗ'],
    b"W",
  ),
  (
    &['ŵ', 'ƿ', 'ʍ', 'ẁ', 'ẃ', 'ẅ', 'ẇ', 'ẉ', 'ẘ', 'ⓦ', 'ⱳ', 'ｗ'],
    b"w",
  ),
  (&['⒲'], b"(w)"),
  (&['Ẋ', 'Ẍ', 'Ⓧ', 'Ｘ'], b"X"),
  (&['ᶍ', 'ẋ', 'ẍ', 'ₓ', 'ⓧ', 'ｘ'], b"x"),
  (&['⒳'], b"(x)"),
  (
    &[
      'Ý', 'Ŷ', 'Ÿ', 'Ƴ', 'Ȳ', 'Ɏ', 'ʏ', 'Ẏ', 'Ỳ', 'Ỵ', 'Ỷ', 'Ỹ', 'Ỿ', 'Ⓨ', 'Ｙ',
    ],
    b"Y",
  ),
  (
    &[
      'ý', 'ÿ', 'ŷ', 'ƴ', 'ȳ', 'ɏ', 'ʎ', 'ẏ', 'ẙ', 'ỳ', 'ỵ', 'ỷ', 'ỹ', 'ỿ', 'ⓨ', 'ｙ',
    ],
    b"y",
  ),
  (&['⒴'], b"(y)"),
  (
    &[
      'Ź', 'Ż', 'Ž', 'Ƶ', 'Ȝ', 'Ȥ', 'ᴢ', 'Ẑ', 'Ẓ', 'Ẕ', 'Ⓩ', 'Ⱬ', 'Ꝣ', 'Ｚ',
    ],
    b"Z",
  ),
  (
    &[
      'ź', 'ż', 'ž', 'ƶ', 'ȝ', 'ȥ', 'ɀ', 'ʐ', 'ʑ', 'ᵶ', 'ᶎ', 'ẑ', 'ẓ', 'ẕ', 'ⓩ', 'ⱬ', 'ꝣ', 'ｚ',
    ],
    b"z",
  ),
  (&['⒵'], b"(z)"),
  (&['⁰', '₀', '⓪', '⓿', '０'], b"0"),
  (&['¹', '₁', '①', '⓵', '❶', '➀', '➊', '１'], b"1"),
  (&['⒈'], b"1."),
  (&['⑴'], b"(1)"),
  (&['²', '₂', '②', '⓶', '❷', '➁', '➋', '２'], b"2"),
  (&['⒉'], b"2."),
  (&['⑵'], b"(2)"),
  (&['³', '₃', '③', '⓷', '❸', '➂', '➌', '３'], b"3"),
  (&['⒊'], b"3."),
  (&['⑶'], b"(3)"),
  (&['⁴', '₄', '④', '⓸', '❹', '➃', '➍', '４'], b"4"),
  (&['⒋'], b"4."),
  (&['⑷'], b"(4)"),
  (&['⁵', '₅', '⑤', '⓹', '❺', '➄', '➎', '５'], b"5"),
  (&['⒌'], b"5."),
  (&['⑸'], b"(5)"),
  (&['⁶', '₆', '⑥', '⓺', '❻', '➅', '➏', '６'], b"6"),
  (&['⒍'], b"6."),
  (&['⑹'], b"(6)"),
  (&['⁷', '₇', '⑦', '⓻', '❼', '➆', '➐', '７'], b"7"),
  (&['⒎'], b"7."),
  (&['⑺'], b"(7)"),
  (&['⁸', '₈', '⑧', '⓼', '❽', '➇', '➑', '８'], b"8"),
  (&['⒏'], b"8."),
  (&['⑻'], b"(8)"),
  (&['⁹', '₉', '⑨', '⓽', '❾', '➈', '➒', '９'], b"9"),
  (&['⒐'], b"9."),
  (&['⑼'], b"(9)"),
  (&['⑩', '⓾', '❿', '➉', '➓'], b"10"),
  (&['⒑'], b"10."),
  (&['⑽'], b"(10)"),
  (&['⑪', '⓫'], b"11"),
  (&['⒒'], b"11."),
  (&['⑾'], b"(11)"),
  (&['⑫', '⓬'], b"12"),
  (&['⒓'], b"12."),
  (&['⑿'], b"(12)"),
  (&['⑬', '⓭'], b"13"),
  (&['⒔'], b"13."),
  (&['⒀'], b"(13)"),
  (&['⑭', '⓮'], b"14"),
  (&['⒕'], b"14."),
  (&['⒁'], b"(14)"),
  (&['⑮', '⓯'], b"15"),
  (&['⒖'], b"15."),
  (&['⒂'], b"(15)"),
  (&['⑯', '⓰'], b"16"),
  (&['⒗'], b"16."),
  (&['⒃'], b"(16)"),
  (&['⑰', '⓱'], b"17"),
  (&['⒘'], b"17."),
  (&['⒄'], b"(17)"),
  (&['⑱', '⓲'], b"18"),
  (&['⒙'], b"18."),
  (&['⒅'], b"(18)"),
  (&['⑲', '⓳'], b"19"),
  (&['⒚'], b"19."),
  (&['⒆'], b"(19)"),
  (&['⑳', '⓴'], b"20"),
  (&['⒛'], b"20."),
  (&['⒇'], b"(20)"),
  (
    &['«', '»', '“', '”', '„', '″', '‶', '❝', '❞', '❮', '❯', '＂'],
    b"\"",
  ),
  (
    &['‘', '’', '‚', '‛', '′', '‵', '‹', '›', '❛', '❜', '＇'],
    b"'",
  ),
  (&['‐', '‑', '‒', '–', '—', '⁻', '₋', '－'], b"-"),
  (&['⁅', '❲', '［'], b"["),
  (&['⁆', '❳', '］'], b"]"),
  (&['⁽', '₍', '❨', '❪', '（'], b"("),
  (&['⸨'], b"(("),
  (&['⁾', '₎', '❩', '❫', '）'], b")"),
  (&['⸩'], b"))"),
  (&['❬', '❰', '＜'], b"<"),
  (&['❭', '❱', '＞'], b">"),
  (&['❴', '｛'], b"{"),
  (&['❵', '｝'], b"}"),
  (&['⁺', '₊', '＋'], b"+"),
  (&['⁼', '₌', '＝'], b"="),
  (&['！'], b"!"),
  (&['‼'], b"!!"),
  (&['⁉'], b"!?"),
  (&['＃'], b"#"),
  (&['＄'], b"$"),
  (&['⁒', '％'], b"%"),
  (&['＆'], b"&"),
  (&['⁎', '＊'], b"*"),
  (&['，'], b","),
  (&['．'], b"."),
  (&['⁄', '／'], b"/"),
  (&['：'], b":"),
  (&['⁏', '；'], b";"),
  (&['？'], b"?"),
  (&['⁇'], b"??"),
  (&['⁈'], b"?!"),
  (&['＠'], b"@"),
  (&['＼'], b"\\"),
  (&['‸', '＾'], b"^"),
  (&['＿'], b"_"),
  (&['⁓', '～'], b"~"),
]);
