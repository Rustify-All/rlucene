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
use super::super::charfilter::base_char_filter::BaseCharFilter;
use crate::core::analysis::char_filter::CharFilter;
use crate::core::analysis::pattern::Pattern;
use crate::core::analysis::reader::{Reader, ReaderEnum, StringReader};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::sync::Arc;

/// Applies a regular expression to the entire input on the first read. For example, replacing
/// `(aa)\s+(bb)` with `$1#$2` joins the two words with a hash.
///
/// Length changes can make highlights imprecise inside a match. Replacing `(aa)\d+(bb)` with `$1
/// $2` in `aa123bb` can map the start of `bb` back into the digits.
#[derive(Debug, Clone)]
pub struct PatternReplaceCharFilter<R = ReaderEnum> {
  base: BaseCharFilter,
  pattern: Pattern,
  replacement: Arc<str>,
  input: R,
  transformed_input: Option<StringReader>,
}

impl<R: Reader> PatternReplaceCharFilter<R> {
  pub fn new<S: Into<Arc<str>>>(pattern: Pattern, replacement: S, input: R) -> Self {
    Self {
      base: BaseCharFilter::new(),
      pattern,
      replacement: replacement.into(),
      input,
      transformed_input: None,
    }
  }

  // Buffer once so a match can span any number of reader refills.
  fn fill(&mut self) -> Result<&mut StringReader> {
    if self.transformed_input.is_none() {
      let mut buffered = String::new();
      let mut temp = ['\0'; 1024];
      loop {
        let count = self.input.read_buf(&mut temp)?;
        if count <= 0 {
          break;
        }
        buffered.extend(&temp[..count as usize]);
      }
      let transformed = self.process_pattern(&buffered)?;
      self.transformed_input = Some(StringReader::from(transformed));
    }
    self
      .transformed_input
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("Missing transformed input"))
  }
}

impl<R: Reader> Reader for PatternReplaceCharFilter<R> {
  fn read_range(&mut self, buf: &mut [char], off: usize, len: usize) -> Result<i32> {
    self.fill()?.read_range(buf, off, len)
  }

  fn read(&mut self) -> Result<i32> {
    self.fill()?.read()
  }

  fn read_utf16(&mut self, buf: &mut [u16], pending_low: &mut Option<u16>) -> Result<i32> {
    self.fill()?.read_utf16(buf, pending_low)
  }

  fn correct_input_offset(&self, off: i32) -> i32 {
    self.correct_offset(off)
  }

  fn close(&mut self) -> Result<()> {
    CharFilter::close(self)
  }
}

impl<R: Reader> CharFilter<R> for PatternReplaceCharFilter<R> {
  fn get_reader(&self) -> &R {
    &self.input
  }

  fn get_reader_mut(&mut self) -> &mut R {
    &mut self.input
  }

  fn correct(&self, current_off: i32) -> i32 {
    self.base.correct(current_off).max(0)
  }
}

impl<R: Reader> PatternReplaceCharFilter<R> {
  // Build the replacement text and the offset correction map in the same pass.
  pub(crate) fn process_pattern(&mut self, input: &str) -> Result<String> {
    let mut from = 0;
    let mut output = String::with_capacity(input.len());
    let mut cumulative = 0;
    let mut last_match_end = 0;
    let mut output_length = 0;
    while let Some((found, groups)) = self.pattern.captures(input, &mut from)? {
      let group_size = found.as_str().encode_utf16().count() as i32;
      let skipped = &input[last_match_end..found.start()];
      last_match_end = found.end();
      // Unmatched text advances both offsets equally. Measure corrections in UTF-16 units even
      // though match ranges index UTF-8 bytes.
      let length_before = output_length + skipped.encode_utf16().count() as i32;
      output.push_str(skipped);
      let start = output.len();
      self
        .pattern
        .append_replacement(&mut output, &groups, &self.replacement)?;
      let replacement_size = output[start..].encode_utf16().count() as i32;
      output_length = length_before + replacement_size;
      if replacement_size < group_size {
        // At the end of a contraction, skip the removed input units in one step.
        cumulative += group_size - replacement_size;
        self.base.add_off_correct_map(output_length, cumulative);
      } else {
        // Map each extra output unit back to the last unit of the match.
        for i in group_size..replacement_size {
          cumulative -= 1;
          self.base.add_off_correct_map(length_before + i, cumulative);
        }
      }
    }
    // Copy the unmatched tail, or the entire input if nothing matched.
    output.push_str(&input[last_match_end..]);
    Ok(output)
  }
}

impl From<PatternReplaceCharFilter<ReaderEnum>> for ReaderEnum {
  fn from(filter: PatternReplaceCharFilter<ReaderEnum>) -> Self {
    Self::PatternReplace(Box::new(filter))
  }
}
