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
use super::super::SharedBytes;
use super::synonym_map::{SynonymMap, WORD_SEPARATOR};
use crate::core::analysis::character::Character;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::index::BytesRef;
use crate::core::store::byte_array_data_input::ByteArrayDataInput;
use crate::core::store::data_input::DataInput;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, State};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fst_impl::byte_sequence_outputs::ByteSequenceOutputs;
use crate::core::util::fst_impl::fst::{Arc as FstArc, FST};
use crate::core::util::fst_impl::outputs::Outputs;
use crate::core::util::fst_impl::reverse_bytes_reader::ReverseBytesReader;
use smallvec::SmallVec;
use std::borrow::Borrow;
use std::sync::Arc;

pub const TYPE_SYNONYM: &str = "SYNONYM";
type Output = BytesRef<Arc<Vec<u8>>>;

/// Greedily applies the longest synonym rule at each input position.
/// This legacy filter interleaves multi-token outputs. It cannot represent
/// arbitrary token graphs and expects a linear input stream.
pub struct SynonymFilter<T, M = Arc<SynonymMap>> {
  base: TokenFilterBase<T>,
  synonyms: M,
  ignore_case: bool,
  roll_buffer_size: usize,
  capture_count: usize,
  // Already matched inputs are not candidates for further rules.
  input_skip_count: usize,
  future_inputs: Vec<PendingInput>,
  future_outputs: Vec<PendingOutputs>,
  next_write: usize,
  next_read: usize,
  finished: bool,
  scratch_arc: FstArc<Output>,
  fst: Arc<FST<ByteSequenceOutputs, SharedBytes>>,
  fst_reader: ReverseBytesReader<Arc<Vec<u8>>>,
  last_start_offset: i32,
  last_end_offset: i32,
}
#[derive(Default)]
struct PendingInput {
  term: Vec<char>,
  state: Option<State>,
  keep_orig: bool,
  matched: bool,
  consumed: bool,
  start_offset: i32,
  end_offset: i32,
}
impl PendingInput {
  fn reset(&mut self) {
    self.state = None;
    self.consumed = true;
    self.keep_orig = false;
    self.matched = false;
  }
}

// Keep the output text and its two parallel attributes in one reusable slot.
#[derive(Default)]
struct PendingOutput {
  term: Vec<char>,
  end_offset: i32,
  pos_length: i32,
}
struct PendingOutputs {
  outputs: SmallVec<PendingOutput, 1>,
  upto: usize,
  count: usize,
  pos_incr: i32,
  last_end_offset: i32,
  last_pos_length: i32,
}
impl PendingOutputs {
  fn new() -> Self {
    Self {
      outputs: SmallVec::new(),
      upto: 0,
      count: 0,
      pos_incr: 1,
      last_end_offset: 0,
      last_pos_length: 0,
    }
  }
  fn reset(&mut self) {
    self.upto = 0;
    self.count = 0;
    self.pos_incr = 1;
  }
  fn pull_next(&mut self) -> &[char] {
    debug_assert!(self.upto < self.count);
    let index = self.upto;
    self.last_end_offset = self.outputs[index].end_offset;
    self.last_pos_length = self.outputs[index].pos_length;
    self.upto += 1;
    self.pos_incr = 0;
    if self.upto == self.count {
      self.reset();
    }
    &self.outputs[index].term
  }
  fn get_last_end_offset(&self) -> i32 {
    self.last_end_offset
  }
  fn get_last_pos_length(&self) -> i32 {
    self.last_pos_length
  }
  fn add(&mut self, output: &str, end_offset: i32, pos_length: i32) {
    if self.count == self.outputs.len() {
      self.outputs.push(PendingOutput::default());
    }
    let slot = &mut self.outputs[self.count];
    slot.term.clear();
    slot.term.extend(output.chars());
    slot.end_offset = end_offset;
    slot.pos_length = pos_length;
    self.count += 1;
  }
}

impl<T: TokenStream, M: Borrow<SynonymMap>> SynonymFilter<T, M> {
  /// Accepts an owned map, a borrowed map or a map shared by reusable streams.
  pub fn new(mut input: T, synonyms: M, ignore_case: bool) -> Result<Self> {
    Self::init_attributes(&mut input);
    let fst = synonyms
      .borrow()
      .fst
      .clone()
      .ok_or_else(|| LuceneError::illegal_argument("fst must be non-null"))?;

    Ok(Self::from_fst(input, synonyms, ignore_case, fst))
  }

  pub(super) fn init_attributes(input: &mut T) {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::CharTerm,
        AttributeKey::PositionIncrement,
        AttributeKey::PositionLength,
        AttributeKey::Type,
        AttributeKey::Offset,
      ]);
  }

  // The factory has already checked for an empty map.
  pub(super) fn from_fst(
    input: T,
    synonyms: M,
    ignore_case: bool,
    fst: Arc<FST<ByteSequenceOutputs, SharedBytes>>,
  ) -> Self {
    let fst_reader = ReverseBytesReader::new(Arc::clone(&fst.fst_reader.0));

    // One extra slot distinguishes full lookahead from an empty buffer.
    let roll_buffer_size = 1 + synonyms.borrow().max_horizontal_context;
    let future_inputs = (0..roll_buffer_size)
      .map(|_| PendingInput {
        consumed: true,
        ..Default::default()
      })
      .collect();
    let future_outputs = (0..roll_buffer_size)
      .map(|_| PendingOutputs::new())
      .collect();
    let scratch_arc = fst.get_first_arc_owned();
    Self {
      base: TokenFilterBase::new(input),
      synonyms,
      ignore_case,
      roll_buffer_size,
      capture_count: 0,
      input_skip_count: 0,
      future_inputs,
      future_outputs,
      next_write: 0,
      next_read: 0,
      finished: false,
      scratch_arc,
      fst,
      fst_reader,
      last_start_offset: 0,
      last_end_offset: 0,
    }
  }
  fn capture(&mut self) -> Result<()> {
    self.capture_count += 1;
    let input = &mut self.future_inputs[self.next_write];
    let att = self.base.get_attribute_source();
    input.state = att.capture_state()?;
    input.consumed = false;
    let (len, term) = att.char_term_buffer()?;
    input.term.clear();
    input.term.extend_from_slice(&term[..len]);
    self.next_write = self.roll_incr(self.next_write);
    debug_assert_ne!(self.next_write, self.next_read);
    Ok(())
  }
  fn parse(&mut self) -> Result<()> {
    debug_assert_eq!(self.input_skip_count, 0);
    let mut cur_next_read = self.next_read;
    // Hold the longest match seen so far.
    let mut match_output = None;
    let mut match_input_length = 0;
    let mut match_end_offset = -1;
    let mut pending_output = None;
    self.fst.get_first_arc(&mut self.scratch_arc);
    debug_assert!(self.scratch_arc.output.is_none());
    let mut next_arc = FstArc::with_outputs(None, None);
    let mut token_count = 0;
    'by_token: loop {
      let buffer;
      let input_end_offset;
      if cur_next_read == self.next_write {
        if self.finished {
          break;
        }
        debug_assert!(self.future_inputs[self.next_write].consumed);
        if self.base.input.increment_token()? {
          let att = self.base.get_attribute_source();
          let term = att.buffer()?;
          let len = att.length()?;
          let input = &mut self.future_inputs[self.next_write];
          input.start_offset = att.start_offset()?;
          self.last_start_offset = input.start_offset;
          input.end_offset = att.end_offset()?;
          self.last_end_offset = input.end_offset;
          input_end_offset = input.end_offset;
          if self.next_read != self.next_write {
            self.capture()?;
            buffer = self.future_inputs[cur_next_read].term.as_slice();
          } else {
            input.consumed = false;
            buffer = &term[..len];
          }
        } else {
          self.finished = true;
          break;
        }
      } else {
        let input = &self.future_inputs[cur_next_read];
        buffer = input.term.as_slice();
        input_end_offset = input.end_offset;
      }
      token_count += 1;
      // Run each Unicode code point through the FST.
      for &ch in buffer {
        let label = if self.ignore_case {
          Character::to_lower_case(ch)
        } else {
          ch
        };
        if self
          .fst
          .find_target_arc(
            label as i32,
            &self.scratch_arc,
            &mut next_arc,
            &mut self.fst_reader,
          )?
          .is_none()
        {
          break 'by_token;
        }
        std::mem::swap(&mut self.scratch_arc, &mut next_arc);
        self
          .fst
          .outputs
          .add_assign(&mut pending_output, &mut self.scratch_arc.output);
      }
      if self.scratch_arc.is_final() {
        match_output = self
          .fst
          .outputs
          .add(&pending_output, &self.scratch_arc.next_final_output)
          .map(|v| v.into_owned());
        match_input_length = token_count;
        match_end_offset = input_end_offset;
      }
      // Only a separator arc requires reading another token.
      if self
        .fst
        .find_target_arc(
          WORD_SEPARATOR as i32,
          &self.scratch_arc,
          &mut next_arc,
          &mut self.fst_reader,
        )?
        .is_none()
      {
        break;
      }
      std::mem::swap(&mut self.scratch_arc, &mut next_arc);
      self
        .fst
        .outputs
        .add_assign(&mut pending_output, &mut self.scratch_arc.output);
      if self.next_read == self.next_write {
        self.capture()?;
      }
      cur_next_read = self.roll_incr(cur_next_read);
    }
    if self.next_read == self.next_write && !self.finished {
      self.next_write = self.roll_incr(self.next_write);
    }
    if let Some(bytes) = match_output {
      self.input_skip_count = match_input_length;
      self.add_output(&bytes, match_input_length, match_end_offset)?;
    } else if self.next_read != self.next_write {
      // Skip this unmatched token before trying to match again.
      self.input_skip_count = 1;
    } else {
      debug_assert!(self.finished);
    }
    Ok(())
  }

  // Interleave the output tokens at their future positions.
  fn add_output(
    &mut self,
    bytes: &Output,
    match_input_length: usize,
    match_end_offset: i32,
  ) -> Result<()> {
    let mut bytes_reader =
      ByteArrayDataInput::with_range(bytes.bytes.as_slice(), bytes.offset, bytes.length);
    let code = bytes_reader.read_vint()?;
    let keep_orig = code & 1 == 0;
    let count = (code as u32) >> 1;
    for _ in 0..count {
      let phrase = self.synonyms.borrow().word(bytes_reader.read_vint()?)?;
      let mut output_upto = self.next_read;
      for output in phrase.split(WORD_SEPARATOR) {
        debug_assert!(!output.is_empty(), "output contains empty string: {phrase}");
        let (end_offset, pos_len) = if output.len() == phrase.len() {
          // A single output spans the whole input match.
          (
            match_end_offset,
            if keep_orig {
              match_input_length as i32
            } else {
              1
            },
          )
        } else {
          // Each part inherits the end offset of the overlapping input.
          (-1, 1)
        };
        self.future_outputs[output_upto].add(output, end_offset, pos_len);
        output_upto = self.roll_incr(output_upto);
        debug_assert_eq!(self.future_outputs[output_upto].pos_incr, 1);
      }
    }
    let mut upto = self.next_read;
    for _ in 0..match_input_length {
      let input = &mut self.future_inputs[upto];
      input.keep_orig |= keep_orig;
      input.matched = true;
      upto = self.roll_incr(upto);
    }
    Ok(())
  }
  fn roll_incr(&self, count: usize) -> usize {
    let next = count + 1;
    if next == self.roll_buffer_size {
      0
    } else {
      next
    }
  }
  pub fn get_capture_count(&self) -> usize {
    self.capture_count
  }
}
impl<T: TokenStream, M: Borrow<SynonymMap>> TokenStream for SynonymFilter<T, M> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    loop {
      // Play back buffered inputs and outputs before parsing again.
      while self.input_skip_count != 0 {
        let input = &mut self.future_inputs[self.next_read];
        let outputs = &mut self.future_outputs[self.next_read];
        let att = self.base.get_attribute_source_mut();
        // Original tokens are returned first at each position.
        if !input.consumed && (input.keep_orig || !input.matched) {
          if let Some(state) = &input.state {
            att.restore_state(Some(state))?;
          } else {
            debug_assert_eq!(self.input_skip_count, 1);
          }
          input.reset();
          if outputs.count > 0 {
            outputs.pos_incr = 0;
          } else {
            self.next_read = self.roll_incr(self.next_read);
            self.input_skip_count -= 1;
          }
          return Ok(true);
        } else if outputs.upto < outputs.count {
          input.reset();
          let pos_incr = outputs.pos_incr;
          let output = outputs.pull_next();
          att.clear_attributes()?;
          att.copy_buffer(output, 0, output.len())?;
          att.set_type(TYPE_SYNONYM)?;
          let mut end_offset = outputs.get_last_end_offset();
          if end_offset == -1 {
            end_offset = input.end_offset;
          }
          att.set_offset(input.start_offset, end_offset)?;
          att.set_position_increment(pos_incr)?;
          att.set_position_length(outputs.get_last_pos_length())?;
          if outputs.count == 0 {
            self.next_read = self.roll_incr(self.next_read);
            self.input_skip_count -= 1;
          }
          return Ok(true);
        } else {
          input.reset();
          self.next_read = self.roll_incr(self.next_read);
          self.input_skip_count -= 1;
        }
      }
      // Output can extend past the final input token.
      if self.finished && self.next_read == self.next_write {
        let index = self.next_read;
        let next = self.roll_incr(index);
        let outputs = &mut self.future_outputs[index];
        if outputs.upto < outputs.count {
          let pos_incr = outputs.pos_incr;
          let last = outputs.upto + 1 == outputs.count;
          let output = outputs.pull_next();
          self.future_inputs[index].reset();
          if last {
            self.next_read = next;
            self.next_write = next;
          }
          let att = self.base.get_attribute_source_mut();
          att.clear_attributes()?;
          att.set_offset(self.last_start_offset, self.last_end_offset)?;
          att.copy_buffer(output, 0, output.len())?;
          att.set_type(TYPE_SYNONYM)?;
          att.set_position_increment(pos_incr)?;
          return Ok(true);
        }
        return Ok(false);
      }
      self.parse()?;
    }
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.capture_count = 0;
    self.finished = false;
    self.input_skip_count = 0;
    self.next_read = 0;
    self.next_write = 0;
    for input in &mut self.future_inputs {
      input.reset();
    }
    for output in &mut self.future_outputs {
      output.reset();
    }
    Ok(())
  }
  fn end(&mut self) -> Result<()> {
    self.base.end()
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
impl<T: TokenStream, M: Borrow<SynonymMap>> TokenFilter for SynonymFilter<T, M> {}
impl<T: TokenStream, M: Borrow<SynonymMap>> Closeable for SynonymFilter<T, M> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
