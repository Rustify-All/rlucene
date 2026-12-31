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
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Offset corrections for a single character filter. Each entry applies up
/// to the next output offset. The upstream filter applies its corrections last.
#[derive(Clone, Debug, Default)]
pub struct BaseCharFilter {
  corrections: Vec<(i32, i32)>,
}

impl BaseCharFilter {
  pub fn new() -> Self {
    Self::default()
  }

  /// Maps a UTF-16 output offset back to this filter’s input. Offsets before the first correction
  /// pass through unchanged. The enclosing filter then applies upstream corrections.
  pub fn correct(&self, current_off: i32) -> i32 {
    // The preceding entry is the exact hit or the last offset below current_off.
    let index = self
      .corrections
      .partition_point(|&(off, _)| off <= current_off);
    if index == 0 {
      return current_off;
    }
    current_off.wrapping_add(self.corrections[index - 1].1)
  }

  /// Returns the cumulative input length minus output length, initially zero.
  pub fn get_last_cumulative_diff(&self) -> i32 {
    self.corrections.last().map_or(0, |&(_, diff)| diff)
  }

  /// Records a correction at output offset `off`. Add `cumulative_diff` to output offsets from
  /// this point onwards to recover input offsets. Supply offsets in nondecreasing order. A
  /// repeated offset replaces the previous correction.
  pub fn add_off_correct_map(&mut self, off: i32, cumulative_diff: i32) {
    if let Some((last, diff)) = self.corrections.last_mut() {
      debug_assert!(off >= *last);
      // Overwrite the diff at the last recorded offset.
      if off == *last {
        *diff = cumulative_diff;
        return;
      }
    } else {
      self.corrections.reserve(64);
    }
    self.corrections.push((off, cumulative_diff));
  }
}

/// Scan UTF-16 units and decode pairs only for scalar reads. Replace unpaired surrogates with
/// U+FFFD, retaining a nonmatching second unit for the next read.
pub(super) trait CharFilterInput {
  fn read_unit(&mut self) -> Result<i32>;
  fn pending_unit(&mut self) -> &mut Option<u16>;

  fn read_scalar(&mut self) -> Result<i32> {
    let first = self.read_unit()?;
    if !(0xd800..=0xdfff).contains(&first) {
      return Ok(first);
    }
    if first < 0xdc00 {
      let second = self.read_unit()?;
      if (0xdc00..=0xdfff).contains(&second) {
        return Ok(0x10000 + ((first - 0xd800) << 10) + second - 0xdc00);
      }
      if second >= 0 {
        *self.pending_unit() = Some(second as u16);
      }
    }
    Ok(char::REPLACEMENT_CHARACTER as i32)
  }

  fn read_chars(&mut self, buf: &mut [char], off: usize, len: usize) -> Result<i32> {
    let dest = buf.get_mut(off..off.saturating_add(len)).ok_or_else(|| {
      LuceneError::illegal_argument("IndexOutOfBounds: off+len exceeds buffer length")
    })?;
    for (i, slot) in dest.iter_mut().enumerate() {
      let ch = self.read_scalar()?;
      if ch == -1 {
        return Ok(if i == 0 { -1 } else { i as i32 });
      }
      *slot = char::from_u32(ch as u32)
        .ok_or_else(|| LuceneError::illegal_state(format!("Invalid Unicode scalar {ch}")))?;
    }
    Ok(len as i32)
  }

  fn read_units(&mut self, buf: &mut [u16]) -> Result<i32> {
    for (i, slot) in buf.iter_mut().enumerate() {
      let unit = self.read_unit()?;
      if unit == -1 {
        return Ok(if i == 0 { -1 } else { i as i32 });
      }
      *slot = unit as u16;
    }
    Ok(buf.len() as i32)
  }
}
