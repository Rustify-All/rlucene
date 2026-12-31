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
use super::base_char_filter::{BaseCharFilter, CharFilterInput};
use super::normalize_char_map::NormalizeCharMap;
use crate::analysis::common::analysis_impl::util::rolling_char_buffer::RollingCharWindow;
use crate::core::analysis::char_filter::CharFilter;
use crate::core::analysis::reader::{Reader, ReaderEnum};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fst_impl::fst::{Arc as FstArc, target_has_arcs};
use crate::core::util::fst_impl::reverse_bytes_reader::ReverseBytesReader;
use std::sync::Arc;

/// Greedily applies a [`NormalizeCharMap`] to a reader. At each position the longest matching key
/// wins. Empty replacements delete the matched text. Offset corrections map the resulting UTF-16
/// positions back to the input.
#[derive(Clone, Debug)]
pub struct MappingCharFilter<R = ReaderEnum> {
  base: BaseCharFilter,
  norm_map: NormalizeCharMap,
  fst_reader: Option<ReverseBytesReader<Arc<Vec<u8>>>>,
  input: R,
  buffer: RollingCharWindow,
  replacement: Option<usize>,
  replacement_pointer: usize,
  input_off: usize,
  pending: Option<u16>,
}

impl<R: Reader> MappingCharFilter<R> {
  /// Creates a stream with its own FST cursor and lookahead buffer. Reads bypass the matcher for
  /// an empty map.
  pub fn new(norm_map: NormalizeCharMap, input: R) -> Self {
    let fst_reader = norm_map
      .map
      .as_ref()
      .map(|map| ReverseBytesReader::new(Arc::clone(&map.fst.fst_reader.0)));
    Self {
      base: BaseCharFilter::new(),
      input,
      buffer: RollingCharWindow::new(!norm_map.is_empty()),
      norm_map,
      fst_reader,
      replacement: None,
      replacement_pointer: 0,
      input_off: 0,
      pending: None,
    }
  }

  /// Rewind the same input before discarding lookahead and replacement state.
  pub fn reset(&mut self) -> Result<()> {
    self.input.reset()?;
    self.buffer.rewind();
    self.replacement = None;
    self.input_off = 0;
    self.pending = None;
    self.base = BaseCharFilter::new();
    Ok(())
  }
}

impl<R: Reader> CharFilterInput for MappingCharFilter<R> {
  fn pending_unit(&mut self) -> &mut Option<u16> {
    &mut self.pending
  }

  fn read_unit(&mut self) -> Result<i32> {
    if let Some(unit) = self.pending.take() {
      return Ok(i32::from(unit));
    }
    let map = self.norm_map.map.as_ref().ok_or_else(|| {
      LuceneError::illegal_state("Cannot look up a character in an empty mapping")
    })?;
    loop {
      if let Some(index) = self.replacement
        && let Some(&unit) = map.replacements[index].get(self.replacement_pointer)
      {
        self.replacement_pointer += 1;
        return Ok(i32::from(unit));
      }

      // Start a fresh search at each input position. A failure-link automaton such as
      // Aho–Corasick could reuse work across starts, but would still need to preserve
      // longest-match selection.
      let mut last_match_len = 0;
      let mut last_match = 0;
      let first_ch = self.buffer.get(&mut self.input, self.input_off)?;
      if first_ch != -1
        && let Some(root) = map.cached_root_arcs.get(&(first_ch as u16))
      {
        if !target_has_arcs(root) {
          // A root arc without children can only match this one UTF-16 unit.
          debug_assert!(root.is_final());
          last_match_len = 1;
          last_match = root.output().unwrap_or(0);
        } else {
          let reader = self.fst_reader.as_mut().ok_or_else(|| {
            LuceneError::illegal_state("Missing FST reader for character mapping")
          })?;
          let mut arc = root.clone();
          let mut scratch_arc = FstArc::default();
          let mut lookahead = 0;
          let mut output = arc.output().unwrap_or(0);
          loop {
            lookahead += 1;
            if arc.is_final() {
              // Save the final output as a fallback and continue looking for a longer match. Only
              // the winning prefix will be consumed.
              last_match_len = lookahead;
              last_match = output + arc.next_final_output().unwrap_or(0);
            }
            if !target_has_arcs(&arc) {
              break;
            }
            let ch = self
              .buffer
              .get(&mut self.input, self.input_off + lookahead)?;
            if ch == -1
              || map
                .fst
                .find_target_arc(ch, &arc, &mut scratch_arc, reader)?
                .is_none()
            {
              // End of input or a missing arc leaves the last complete match in force.
              break;
            }
            std::mem::swap(&mut arc, &mut scratch_arc);
            output += arc.output().unwrap_or(0);
          }
        }
      }

      if last_match_len != 0 {
        // FST outputs are one-based indices, including deletions.
        if !(1..=map.replacements.len() as i64).contains(&last_match) {
          return Err(LuceneError::illegal_state(format!(
            "Invalid character mapping output {last_match}"
          )));
        }
        let index = last_match as usize - 1;
        self.input_off += last_match_len;
        // A successful empty replacement still consumes the whole input pattern.
        self.buffer.free_before(self.input_off);
        let diff = last_match_len as i32 - map.replacements[index].len() as i32;
        if diff != 0 {
          let prev = self.base.get_last_cumulative_diff();
          if diff > 0 {
            // The input advances farther than the output. Apply the whole difference at the end
            // of the replacement.
            self
              .base
              .add_off_correct_map(self.input_off as i32 - diff - prev, prev + diff);
          } else {
            // Each extra output unit maps back to the last matched input unit. Decrease the
            // cumulative difference once per extra position.
            let output_start = self.input_off as i32 - prev;
            for extra in 0..-diff {
              self
                .base
                .add_off_correct_map(output_start + extra, prev - extra - 1);
            }
          }
        }
        self.replacement = Some(index);
        self.replacement_pointer = 0;
      } else {
        if first_ch != -1 {
          // No key matched. Emit just the first unit and retain the lookahead for the next
          // search.
          self.input_off += 1;
          self.buffer.free_before(self.input_off);
        }
        return Ok(first_ch);
      }
    }
  }
}

impl<R: Reader> Reader for MappingCharFilter<R> {
  fn read(&mut self) -> Result<i32> {
    if self.norm_map.is_empty() {
      return self.input.read();
    }
    self.read_scalar()
  }

  fn read_range(&mut self, buf: &mut [char], off: usize, len: usize) -> Result<i32> {
    if self.norm_map.is_empty() {
      return self.input.read_range(buf, off, len);
    }
    self.read_chars(buf, off, len)
  }

  fn read_utf16(&mut self, buf: &mut [u16], pending_low: &mut Option<u16>) -> Result<i32> {
    if self.norm_map.is_empty() {
      return self.input.read_utf16(buf, pending_low);
    }
    self.read_units(buf)
  }

  fn reset(&mut self) -> Result<()> {
    MappingCharFilter::reset(self)
  }

  fn correct_input_offset(&self, off: i32) -> i32 {
    self.correct_offset(off)
  }

  fn close(&mut self) -> Result<()> {
    CharFilter::close(self)
  }
}

impl<R: Reader> CharFilter<R> for MappingCharFilter<R> {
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

impl From<MappingCharFilter<ReaderEnum>> for ReaderEnum {
  fn from(filter: MappingCharFilter<ReaderEnum>) -> Self {
    if filter.norm_map.is_empty() {
      return filter.input;
    }
    Self::Mapping(Box::new(filter))
  }
}
