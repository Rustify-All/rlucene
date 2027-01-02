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
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Folds full-width ASCII and half-width katakana, combining voiced marks.
pub struct CJKWidthFilter<T> {
  base: TokenFilterBase<T>,
}
pub(super) const KANA_NORM: [char; 59] = [
  '・', 'ヲ', 'ァ', 'ィ', 'ゥ', 'ェ', 'ォ', 'ャ', 'ュ', 'ョ', 'ッ', 'ー', 'ア', 'イ', 'ウ', 'エ',
  'オ', 'カ', 'キ', 'ク', 'ケ', 'コ', 'サ', 'シ', 'ス', 'セ', 'ソ', 'タ', 'チ', 'ツ', 'テ', 'ト',
  'ナ', 'ニ', 'ヌ', 'ネ', 'ノ', 'ハ', 'ヒ', 'フ', 'ヘ', 'ホ', 'マ', 'ミ', 'ム', 'メ', 'モ', 'ヤ',
  'ユ', 'ヨ', 'ラ', 'リ', 'ル', 'レ', 'ロ', 'ワ', 'ン', '゙', '゚',
];
impl<T: TokenStream> CJKWidthFilter<T> {
  pub fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      base: TokenFilterBase::new(input),
    }
  }
}

impl<T: TokenStream> TokenStream for CJKWidthFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    let text = att.buffer()?;
    let length = att.length()?;
    // Borrow mutably only when a width variant needs folding.
    let first = text[..length]
      .iter()
      .position(|&ch| ('！'..='ﾟ').contains(&ch))
      .unwrap_or(length);
    let mut pos = first;
    if first < length {
      let text = att.buffer_mut()?;
      for i in first..length {
        let ch = text[i];
        if ('！'..='～').contains(&ch) {
          text[pos] = char::from((ch as u32 - 0xfee0) as u8);
        } else if ('･'..='ﾟ').contains(&ch) {
          // Compact in place instead of shifting the tail on each combined mark.
          if (ch == 'ﾞ' || ch == 'ﾟ') && pos > 0 && combine(text, pos, ch) {
            continue;
          }
          text[pos] = KANA_NORM[ch as usize - 0xff65];
        } else if pos != i {
          text[pos] = ch;
        }
        pos += 1;
      }
    }
    att.set_length(pos)?;
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
}

impl<T: TokenStream> TokenFilter for CJKWidthFilter<T> {}

impl<T: TokenStream> Closeable for CJKWidthFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

pub(super) const KANA_COMBINE_VOICED: [u8; 88] = [
  78, 0, 0, 0, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 0, 1, 0,
  1, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 8, 8, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
];
pub(super) const KANA_COMBINE_HALF_VOICED: [u8; 88] = [
  0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 2, 0, 0, 2, 0, 0, 2, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

fn combine(text: &mut [char], pos: usize, ch: char) -> bool {
  let prev = text[pos - 1];
  if ('ウ'..='ヽ').contains(&prev) {
    let index = prev as usize - 0x30a6;
    let delta = if ch == 'ﾟ' {
      KANA_COMBINE_HALF_VOICED[index]
    } else {
      KANA_COMBINE_VOICED[index]
    };
    text[pos - 1] = char::from_u32(prev as u32 + u32::from(delta)).unwrap_or(prev);
    return text[pos - 1] != prev;
  }
  false
}
