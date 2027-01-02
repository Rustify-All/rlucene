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
use crate::core::util::rolling_buffer::{Resettable, RollingBuffer};
use smallvec::SmallVec;
use std::borrow::Borrow;
use std::collections::VecDeque;
use std::sync::Arc;

/// Token type assigned to generated synonym terms. Preserved input tokens keep their original
/// types.
pub const TYPE_SYNONYM: &str = "SYNONYM";
type Output = BytesRef<Arc<Vec<u8>>>;

/// Expands the longest matching sequence of input tokens into parallel paths through a token
/// graph. For example, a rule that keeps `nyc` and adds `new york city` produces two paths with
/// the same start and end. The single token spans all three positions of the longer path.
///
/// Supply a linear stream. This filter cannot consume a graph. At query time, a graph-aware
/// consumer can follow each complete alternative. For indexing, follow this filter with
/// [`FlattenGraphFilter`](super::super::core::flatten_graph_filter::FlattenGraphFilter) because
/// the index does not store arbitrary position lengths.
pub struct SynonymGraphFilter<T, M = Arc<SynonymMap>> {
  base: TokenFilterBase<T>,
  synonyms: M,
  ignore_case: bool,
  fst: Arc<FST<ByteSequenceOutputs, SharedBytes>>,
  fst_reader: ReverseBytesReader<Arc<Vec<u8>>>,
  scratch_arc: FstArc<Output>,
  // Edges for the current match in emission order. Drain them before reading more input.
  output_buffer: VecDeque<BufferedOutputToken>,
  // Start node for the next graph fragment.
  next_node_out: i32,
  // Start of the previous output edge. Position increments are relative to this node.
  last_node_out: i32,
  max_lookahead_used: usize,
  capture_count: usize,
  // True while the most recently read token still resides in the input attributes.
  live_token: bool,
  // Generated terms share the offsets of the entire match, even on multi-token paths.
  match_start_offset: i32,
  match_end_offset: i32,
  // The input can be exhausted while replayable tokens remain in lookahead.
  finished: bool,
  // The next candidate match starts here. Speculative reads advance a separate cursor.
  lookahead_next_read: i32,
  // First unused absolute slot in the rolling input buffer.
  lookahead_next_write: i32,
  lookahead: RollingBuffer<BufferedInputToken>,
}

/// An input token saved for matching or replay. Its term is available without restoring the full
/// attribute state.
struct BufferedInputToken {
  term: Vec<char>,
  state: Option<State>,
  start_offset: i32,
  end_offset: i32,
}
impl Default for BufferedInputToken {
  fn default() -> Self {
    Self {
      term: Vec::new(),
      // Negative offsets expose any attempt to use a slot before it has been populated.
      state: None,
      start_offset: -1,
      end_offset: -1,
    }
  }
}
impl Resettable for BufferedInputToken {
  fn reset(&mut self) {
    self.state = None;
    self.term.clear();
    self.start_offset = -1;
    self.end_offset = -1;
  }
}
/// One edge in the output graph. An original token carries its saved state. A generated edge
/// carries only its replacement text.
struct BufferedOutputToken {
  state: Option<State>,
  term: SmallVec<char, 8>,
  start_node: i32,
  end_node: i32,
}

impl<T: TokenStream, M: Borrow<SynonymMap>> SynonymGraphFilter<T, M> {
  /// Accepts an owned, borrowed or shared [`SynonymMap`]. The map must contain a compiled FST. A
  /// factory can bypass this filter when the map is empty.
  ///
  /// With `ignore_case` enabled, lookup lowercases each input character. Build the map with
  /// lowercase input keys. Preserved tokens retain their original spelling.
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

  // Both the constructor and the factory check for a compiled FST before creating the per-stream
  // reader.
  pub(super) fn from_fst(
    input: T,
    synonyms: M,
    ignore_case: bool,
    fst: Arc<FST<ByteSequenceOutputs, SharedBytes>>,
  ) -> Self {
    let fst_reader = ReverseBytesReader::new(Arc::clone(&fst.fst_reader.0));

    let scratch_arc = fst.get_first_arc_owned();
    Self {
      base: TokenFilterBase::new(input),
      synonyms,
      ignore_case,
      fst,
      fst_reader,
      scratch_arc,
      output_buffer: VecDeque::new(),
      next_node_out: 0,
      last_node_out: -1,
      max_lookahead_used: 0,
      capture_count: 0,
      live_token: false,
      match_start_offset: -1,
      match_end_offset: -1,
      finished: false,
      lookahead_next_read: 0,
      lookahead_next_write: 0,
      lookahead: RollingBuffer::new(),
    }
  }
}
impl<T: TokenStream, M: Borrow<SynonymMap>> TokenStream for SynonymGraphFilter<T, M> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    debug_assert!(self.last_node_out <= self.next_node_out);
    // All pending edges use the current match offsets. Finish them before looking for another
    // match.
    if !self.output_buffer.is_empty() {
      self.release_buffered_token()?;
      debug_assert!(!self.live_token);
      return Ok(true);
    }
    if self.parse()? {
      self.release_buffered_token()?;
      debug_assert!(!self.live_token);
      return Ok(true);
    }
    // No match. Pass through the live input or replay the first lookahead token.
    if self.lookahead_next_read == self.lookahead_next_write {
      if self.finished {
        return Ok(false);
      }
      // The input cannot start a rule. Return its live attributes without capturing them.
      debug_assert!(self.live_token);
      self.live_token = false;
    } else {
      debug_assert!(self.lookahead_next_read < self.lookahead_next_write);
      let token = self.lookahead.get(self.lookahead_next_read)?;
      self.lookahead_next_read += 1;
      self
        .base
        .get_attribute_source_mut()
        .restore_state(token.state.as_ref())?;
      self.lookahead.free_before(self.lookahead_next_read)?;
      debug_assert!(!self.live_token);
    }
    // The original increment is already relative to the last emitted start. Advance the next
    // fragment past this token using its position length.
    let att = self.base.get_attribute_source();
    self.last_node_out += att.get_position_increment()?;
    self.next_node_out = self.last_node_out + att.get_position_length()?;
    Ok(true)
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.lookahead.reset();
    self.lookahead_next_write = 0;
    self.lookahead_next_read = 0;
    self.capture_count = 0;
    self.last_node_out = -1;
    self.next_node_out = 0;
    self.match_start_offset = -1;
    self.match_end_offset = -1;
    self.finished = false;
    self.live_token = false;
    self.output_buffer.clear();
    self.max_lookahead_used = 0;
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
impl<T: TokenStream, M: Borrow<SynonymMap>> TokenFilter for SynonymGraphFilter<T, M> {}
impl<T: TokenStream, M: Borrow<SynonymMap>> Closeable for SynonymGraphFilter<T, M> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream, M: Borrow<SynonymMap>> SynonymGraphFilter<T, M> {
  // Translate one queued edge into attributes shared with the consumer.
  fn release_buffered_token(&mut self) -> Result<()> {
    let token = self
      .output_buffer
      .pop_front()
      .ok_or_else(|| LuceneError::illegal_state("no buffered synonym token"))?;
    let att = self.base.get_attribute_source_mut();
    // Restore the full state for an original token. A generated token starts with cleared
    // attributes so payloads and flags from the input cannot leak into it.
    if let Some(state) = &token.state {
      att.restore_state(Some(state))?;
    } else {
      att.clear_attributes()?;
      att.copy_buffer(&token.term, 0, token.term.len())?;
      debug_assert_ne!(self.match_start_offset, -1);
      att.set_offset(self.match_start_offset, self.match_end_offset)?;
      att.set_type(TYPE_SYNONYM)?;
    }
    // Edges leaving the same node have increment zero after the first. The distance to the
    // destination gives each edge its own position length.
    att.set_position_increment(token.start_node - self.last_node_out)?;
    self.last_node_out = token.start_node;
    att.set_position_length(token.end_node - token.start_node)?;
    Ok(())
  }

  // Try a rule at the current read position. Return true only after queuing a complete
  // replacement.
  fn parse(&mut self) -> Result<bool> {
    // Keep the longest complete match while the FST can consume more input.
    let mut match_output = None;
    let mut match_input_length = 0;
    let mut pending_output = None;
    self.fst.get_first_arc(&mut self.scratch_arc);
    debug_assert!(self.scratch_arc.output.is_none());
    let mut next_arc = FstArc::with_outputs(None, None);
    let mut match_length = 0;
    let mut do_final_capture = false;
    let mut lookahead_upto = self.lookahead_next_read;
    self.match_start_offset = -1;
    'by_token: loop {
      let buffer;
      let input_end_offset;
      // An earlier match may have read past its end. Try those saved tokens before pulling fresh
      // input.
      if lookahead_upto <= self.lookahead.get_max_pos() {
        let token = self.lookahead.get(lookahead_upto)?;
        lookahead_upto += 1;
        buffer = token.term.as_slice();
        input_end_offset = token.end_offset;
        if self.match_start_offset == -1 {
          self.match_start_offset = token.start_offset;
        }
      } else {
        debug_assert!(self.finished || !self.live_token);
        if self.finished {
          break;
        } else if self.base.input.increment_token()? {
          self.live_token = true;
          let att = self.base.get_attribute_source();
          let term = att.buffer()?;
          let len = att.length()?;
          buffer = &term[..len];
          if self.match_start_offset == -1 {
            self.match_start_offset = att.start_offset()?;
          }
          input_end_offset = att.end_offset()?;
          lookahead_upto += 1;
        } else {
          self.finished = true;
          break;
        }
      }
      match_length += 1;
      // Follow one FST arc per Unicode scalar. Failure anywhere in this token ends the search for
      // a longer phrase.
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
      // Save the final output and end offset together. A later failed extension must leave this
      // shorter match available.
      if self.scratch_arc.is_final() {
        match_output = self
          .fst
          .outputs
          .add(&pending_output, &self.scratch_arc.next_final_output)
          .map(|v| v.into_owned());
        match_input_length = match_length;
        self.match_end_offset = input_end_offset;
      }
      // A separator arc permits another input token. Its output also contributes to the encoded
      // rule.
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

      do_final_capture = true;
      if self.live_token {
        self.capture()?;
      }
    }
    // Once lookahead has started, save the last live token even when it broke the match. A later
    // call may need to retry it as the start of another rule.
    if do_final_capture && self.live_token && !self.finished {
      self.capture()?;
    }
    if let Some(bytes) = match_output {
      // A single-token match may still be live.
      if self.live_token {
        self.capture()?;
      }
      self.buffer_output_tokens(&bytes, match_input_length)?;
      // Consume only the winning prefix. Extra lookahead remains available for the next match.
      self.lookahead_next_read += match_input_length;
      self.lookahead.free_before(self.lookahead_next_read)?;
      return Ok(true);
    }
    Ok(false)
  }

  // Decode the winning rule and queue all its alternatives with disjoint intermediate nodes.
  fn buffer_output_tokens(&mut self, bytes: &Output, match_input_length: i32) -> Result<()> {
    let mut bytes_reader =
      ByteArrayDataInput::with_range(bytes.bytes.as_slice(), bytes.offset, bytes.length);
    let code = bytes_reader.read_vint()?;
    // A clear low bit retains the original path. The remaining bits count the replacement
    // phrases.
    let keep_orig = code & 1 == 0;
    // Each path with n tokens needs n - 1 private nodes. Summing these counts fixes the common
    // end node before any edge is emitted.
    let mut total_path_nodes = if keep_orig {
      debug_assert!(match_input_length > 0);
      match_input_length - 1
    } else {
      0
    };
    let count = (code as u32) >> 1;
    // Borrow phrases from the map. Only the queued terms need their own characters.
    let synonyms = self.synonyms.borrow();
    let mut paths = SmallVec::<(&str, i32), 4>::new();
    for _ in 0..count {
      let word_id = bytes_reader.read_vint()?;
      let phrase = synonyms.word(word_id)?;
      // Each separator marks one intermediate node. Counting its single byte avoids splitting the
      // phrase into owned words here.
      let nodes = phrase
        .bytes()
        .filter(|&b| b == WORD_SEPARATOR as u8)
        .count() as i32;
      paths.push((phrase, nodes));
      total_path_nodes += nodes;
    }
    let start_node = self.next_node_out;
    let end_node = start_node + total_path_nodes + 1;
    let mut new_node_count = 0;
    // Queue the first edge of every replacement before continuing any of its paths. A one-token
    // replacement goes directly to the common end.
    for &(phrase, nodes) in &paths {
      let path_end_node = if nodes == 0 {
        end_node
      } else {
        let node = self.next_node_out + new_node_count + 1;
        new_node_count += nodes;
        node
      };
      let first = phrase
        .split_once(WORD_SEPARATOR)
        .map_or(phrase, |(first, _)| first);
      self.output_buffer.push_back(BufferedOutputToken {
        state: None,
        term: first.chars().collect(),
        start_node,
        end_node: path_end_node,
      });
    }
    // Place the original path after the generated paths so its later start offsets cannot precede
    // a generated term with the match start offset. Move the saved state into the queue.
    if keep_orig {
      let token = self.lookahead.get(self.lookahead_next_read)?;
      let input_end_node = if match_input_length == 1 {
        end_node
      } else {
        self.next_node_out + new_node_count + 1
      };
      self.output_buffer.push_back(BufferedOutputToken {
        state: token.state.take(),
        term: SmallVec::new(),
        start_node,
        end_node: input_end_node,
      });
    }
    self.next_node_out = end_node;
    // Resume each multi-token replacement at the destination of its first edge. Its last edge
    // skips the nodes reserved for the other alternatives.
    for (path_id, &(phrase, nodes)) in paths.iter().enumerate() {
      if nodes > 0 {
        let first_node = self.output_buffer[path_id].end_node;
        for (idx, term) in phrase.split(WORD_SEPARATOR).skip(1).enumerate() {
          let last_node = first_node + idx as i32;
          self.output_buffer.push_back(BufferedOutputToken {
            state: None,
            term: term.chars().collect(),
            start_node: last_node,
            end_node: if idx + 1 == nodes as usize {
              end_node
            } else {
              last_node + 1
            },
          });
        }
      }
    }
    // Complete the original side path, if present.
    if keep_orig && match_input_length > 1 {
      let first_node = self.output_buffer[paths.len()].end_node;
      for i in 1..match_input_length {
        let last_node = first_node + (i - 1);
        let token = self.lookahead.get(self.lookahead_next_read + i)?;
        self.output_buffer.push_back(BufferedOutputToken {
          state: token.state.take(),
          term: SmallVec::new(),
          start_node: last_node,
          end_node: if i == match_input_length - 1 {
            end_node
          } else {
            last_node + 1
          },
        });
      }
    }
    Ok(())
  }
  // Save the live attributes once and copy the active characters into a reusable slot so a later
  // input read cannot overwrite them.
  fn capture(&mut self) -> Result<()> {
    debug_assert!(self.live_token);
    self.live_token = false;
    let token = self.lookahead.get(self.lookahead_next_write)?;
    self.lookahead_next_write += 1;
    let att = self.base.get_attribute_source();
    token.state = att.capture_state()?;
    token.start_offset = att.start_offset()?;
    token.end_offset = att.end_offset()?;
    debug_assert!(token.term.is_empty());
    let (len, buffer) = att.char_term_buffer()?;
    token.term.extend_from_slice(&buffer[..len]);
    self.capture_count += 1;
    self.max_lookahead_used = self
      .max_lookahead_used
      .max(self.lookahead.get_buffer_size());
    Ok(())
  }
  /// Returns the number of input states captured since the last reset. An unmatched token
  /// returned directly from the input needs no capture.
  pub fn get_capture_count(&self) -> usize {
    self.capture_count
  }
  /// Returns the largest number of lookahead slots in use at once since the last reset.
  pub fn get_max_lookahead_used(&self) -> usize {
    self.max_lookahead_used
  }
}
