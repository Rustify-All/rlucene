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
use super::cjk_width_filter::{
  KANA_COMBINE_HALF_VOICED as KANA_COMBINE_SEMI_VOICED, KANA_COMBINE_VOICED, KANA_NORM,
};
use crate::analysis::common::analysis_impl::charfilter::base_char_filter::BaseCharFilter;
use crate::core::analysis::char_filter::CharFilter;
use crate::core::analysis::reader::{Reader, ReaderEnum};
use crate::core::util::error::lucene_error::{LuceneError, Result};
const HW_KATAKANA_VOICED_MARK: i32 = 0xff9e;
const HW_KATAKANA_SEMI_VOICED_MARK: i32 = 0xff9f;

/// Folds character widths before tokenization and corrects offsets for
/// half-width voice marks absorbed by the preceding kana.
#[derive(Clone, Debug)]
pub struct CJKWidthCharFilter<R = ReaderEnum> {
  input: R,
  base: BaseCharFilter,
  prev_char: i32,
  input_off: i32,
}

impl<R: Reader> CJKWidthCharFilter<R> {
  pub fn new(input: R) -> Self {
    Self {
      input,
      base: BaseCharFilter::new(),
      prev_char: -1,
      input_off: 0,
    }
  }

  fn combine_voice_mark(ch: i32, voice_mark: i32) -> i32 {
    debug_assert!(
      voice_mark == HW_KATAKANA_SEMI_VOICED_MARK || voice_mark == HW_KATAKANA_VOICED_MARK
    );
    if (0x30a6..=0x30fd).contains(&ch) {
      let index = (ch - 0x30a6) as usize;
      let delta = if voice_mark == HW_KATAKANA_SEMI_VOICED_MARK {
        KANA_COMBINE_SEMI_VOICED[index]
      } else {
        KANA_COMBINE_VOICED[index]
      };
      return ch + i32::from(delta);
    }
    ch
  }
}

impl<R: Reader> Reader for CJKWidthCharFilter<R> {
  fn read(&mut self) -> Result<i32> {
    loop {
      let ch = self.input.read()?;
      if ch == -1 {
        return Ok(std::mem::replace(&mut self.prev_char, -1));
      }
      // Offset corrections refer to UTF-16 input units.
      self.input_off += 1 + i32::from(ch > 0xffff);
      // A combined mark consumes another input unit but no output unit.
      if ch == HW_KATAKANA_SEMI_VOICED_MARK || ch == HW_KATAKANA_VOICED_MARK {
        let combined_char = Self::combine_voice_mark(self.prev_char, ch);
        if self.prev_char != combined_char {
          self.prev_char = -1;
          let prev_cumulative_diff = self.base.get_last_cumulative_diff();
          self.base.add_off_correct_map(
            self.input_off - 1 - prev_cumulative_diff,
            prev_cumulative_diff + 1,
          );
          return Ok(combined_char);
        }
      }
      let ret = self.prev_char;
      self.prev_char = if (0xff01..=0xff5e).contains(&ch) {
        ch - 0xfee0
      } else if (0xff65..=0xff9f).contains(&ch) {
        KANA_NORM[(ch - 0xff65) as usize] as i32
      } else {
        ch
      };
      if ret != -1 {
        return Ok(ret);
      }
    }
  }

  fn read_range(&mut self, cbuf: &mut [char], off: usize, len: usize) -> Result<i32> {
    let mut num_read = 0;
    for i in off..off.saturating_add(len) {
      let c = self.read()?;
      if c == -1 {
        break;
      }
      let slot = cbuf
        .get_mut(i)
        .ok_or_else(|| LuceneError::array_index_out_of_bounds("CJKWidthCharFilter output index"))?;
      *slot = char::from_u32(c as u32)
        .ok_or_else(|| LuceneError::illegal_state(format!("Invalid Unicode scalar {c}")))?;
      num_read += 1;
    }
    Ok(if num_read == 0 { -1 } else { num_read })
  }

  fn correct_input_offset(&self, off: i32) -> i32 {
    self.correct_offset(off)
  }

  fn close(&mut self) -> Result<()> {
    CharFilter::close(self)
  }
}

impl<R: Reader> CharFilter<R> for CJKWidthCharFilter<R> {
  fn get_reader(&self) -> &R {
    &self.input
  }

  fn get_reader_mut(&mut self) -> &mut R {
    &mut self.input
  }

  fn correct(&self, off: i32) -> i32 {
    self.base.correct(off)
  }
}

impl From<CJKWidthCharFilter<ReaderEnum>> for ReaderEnum {
  fn from(filter: CJKWidthCharFilter<ReaderEnum>) -> Self {
    Self::CJKWidth(Box::new(filter))
  }
}
