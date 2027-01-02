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
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::automation::automaton::{Automaton, Builder};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::rolling_buffer::{Resettable, RollingBuffer};

/// Converts a token stream into an automaton whose paths follow token positions and position
/// lengths. Each term contributes a sequence of byte or Unicode labels. [`POS_SEP`] separates
/// positions and [`HOLE`] represents a missing position.
pub struct TokenStreamToAutomaton {
  preserve_position_increments: bool,
  final_offset_gap_as_hole: bool,
  unicode_arcs: bool,
}
impl Default for TokenStreamToAutomaton {
  fn default() -> Self {
    Self::new()
  }
}
impl TokenStreamToAutomaton {
  /// Uses byte labels and preserves position gaps. A trailing offset gap alone adds no hole by
  /// default.
  pub fn new() -> Self {
    Self {
      preserve_position_increments: true,
      final_offset_gap_as_hole: false,
      unicode_arcs: false,
    }
  }
  /// Preserves gaps from position increments by default. Disabling this collapses increments
  /// above one to one and keeps zero increments for alternatives.
  pub fn set_preserve_position_increments(&mut self, enable: bool) {
    self.preserve_position_increments = enable;
  }
  /// When enabled, adds one trailing hole if the final offset exceeds every token end offset and
  /// the stream reports no trailing position increment.
  pub fn set_final_offset_gap_as_hole(&mut self, enable: bool) {
    self.final_offset_gap_as_hole = enable;
  }
  /// When enabled, decodes each term as UTF-8 and uses one label per Unicode scalar. The default
  /// emits one label per byte.
  pub fn set_unicode_arcs(&mut self, enable: bool) {
    self.unicode_arcs = enable;
  }
}

/// A position can have both incoming and outgoing tokens. A separator joins its two states. A
/// value of -1 means that side has not been reached yet.
struct Position {
  // Tokens ending at this position arrive here.
  arriving: i32,
  // Tokens starting at this position leave from here.
  leaving: i32,
}
impl Default for Position {
  fn default() -> Self {
    Self {
      arriving: -1,
      leaving: -1,
    }
  }
}
impl Resettable for Position {
  fn reset(&mut self) {
    *self = Self::default();
  }
}

/// Transition label separating adjacent token positions.
pub const POS_SEP: i32 = 0x001f;
/// Transition label for a skipped position.
pub const HOLE: i32 = 0x001e;

impl TokenStreamToAutomaton {
  /// Resets the stream, consumes its tokens and calls `end` on successful traversal. The caller
  /// retains responsibility for closing the stream. The first position increment must be
  /// positive.
  pub fn to_automaton<T: TokenStream + ?Sized>(&self, input: &mut T) -> Result<Automaton> {
    self.to_automaton_with_change(input, &mut (), |_, term| term)
  }

  /// Transforms term bytes before creating transitions, for example to escape a separator. The
  /// returned slice can borrow the input term or the caller's reusable scratch buffer.
  pub(crate) fn to_automaton_with_change<T: TokenStream + ?Sized, S, F>(
    &self,
    input: &mut T,
    scratch: &mut S,
    mut change_token: F,
  ) -> Result<Automaton>
  where
    F: for<'a> FnMut(&'a mut S, &'a [u8]) -> &'a [u8],
  {
    let mut builder = Builder::new();
    builder.create_state();
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::TermToBytesRef,
        AttributeKey::PositionIncrement,
        AttributeKey::PositionLength,
        AttributeKey::Offset,
      ]);
    input.reset()?;
    // Only hold positions that may still need holes filled in.
    let mut positions = RollingBuffer::<Position>::new();
    let mut pos = -1_i32;
    let mut freed_pos = 0;
    let mut max_offset = 0;
    while input.increment_token()? {
      let att = input.get_attribute_source_mut();
      let mut pos_inc = att.get_position_increment()?;
      if !self.preserve_position_increments && pos_inc > 1 {
        pos_inc = 1;
      }
      if pos < 0 && pos_inc <= 0 {
        return Err(LuceneError::illegal_argument(
          "first position increment must be positive",
        ));
      }
      // A positive increment starts a new position. Stacked alternatives reuse the existing
      // departure state.
      if pos_inc > 0 {
        pos = pos
          .checked_add(pos_inc)
          .ok_or_else(|| LuceneError::illegal_argument("position overflow"))?;
        let data = positions.get(pos)?;
        debug_assert_eq!(data.leaving, -1);
        if data.arriving == -1 {
          if pos == 0 {
            data.leaving = 0;
          } else {
            // No token arrived at this position, e.g. a stop word was removed.
            data.leaving = builder.create_state();
            Self::add_holes(&mut builder, &mut positions, pos)?;
          }
        } else {
          data.leaving = builder.create_state();
          builder.add_transition_label(data.arriving, data.leaving, POS_SEP)?;
          if pos_inc > 1 {
            // A token spanned a hole. Add the missing path underneath it.
            Self::add_holes(&mut builder, &mut positions, pos)?;
          }
        }
        // Release only a completed prefix. A missing arrival or departure may still need a hole
        // when a later token bridges the gap.
        while freed_pos <= pos {
          let free = positions.get(freed_pos)?;
          if free.arriving == -1 || free.leaving == -1 {
            break;
          }
          positions.free_before(freed_pos)?;
          freed_pos += 1;
        }
      }
      // A token can span several positions. Paths ending at the same position share its arrival
      // state.
      let end_pos = pos
        .checked_add(att.get_position_length()?)
        .ok_or_else(|| LuceneError::illegal_argument("end position overflow"))?;
      let term = att
        .get_bytes_ref()?
        .ok_or_else(|| LuceneError::illegal_state("missing term bytes"))?;
      let utf8 = change_token(scratch, term.as_byte_slice());
      let end_data = positions.get(end_pos)?;
      if end_data.arriving == -1 {
        end_data.arriving = builder.create_state();
      }
      let arriving = end_data.arriving;
      let leaving = positions.get(pos)?.leaving;
      if self.unicode_arcs {
        Self::add_term(
          &mut builder,
          leaving,
          arriving,
          std::str::from_utf8(utf8)?.chars().map(|ch| ch as i32),
        )?;
      } else {
        Self::add_term(
          &mut builder,
          leaving,
          arriving,
          utf8.iter().copied().map(i32::from),
        )?;
      }
      max_offset = max_offset.max(att.end_offset()?);
    }
    input.end()?;
    let att = input.get_attribute_source();
    let mut end_pos_inc = att.get_position_increment()?;
    // An offset gap supplies a single trailing hole only when the input did not already report a
    // final position increment.
    if end_pos_inc == 0 && self.final_offset_gap_as_hole && att.end_offset()? > max_offset {
      end_pos_inc = 1;
    } else if end_pos_inc > 0 && !self.preserve_position_increments {
      end_pos_inc = 0;
    }
    let mut end_state = -1;
    if end_pos_inc > 0 {
      // Build one shared tail of holes separated by position markers. Its last hole leads to the
      // accepting state.
      end_state = builder.create_state();
      let mut last_state = end_state;
      loop {
        let state1 = builder.create_state();
        builder.add_transition_label(last_state, state1, HOLE)?;
        end_pos_inc -= 1;
        if end_pos_inc == 0 {
          builder.set_accept(state1, true);
          break;
        }
        let state2 = builder.create_state();
        builder.add_transition_label(state1, state2, POS_SEP)?;
        last_state = state2;
      }
    }
    // Tokens starting together can end at different positions. Finish each surviving path
    // directly or connect it to the shared tail.
    pos += 1;
    while pos <= positions.get_max_pos() {
      let arriving = positions.get(pos)?.arriving;
      if arriving != -1 {
        if end_state != -1 {
          builder.add_transition_label(arriving, end_state, POS_SEP)?;
        } else {
          builder.set_accept(arriving, true);
        }
      }
      pos += 1;
    }
    builder.finish()
  }

  // Use private intermediate states for each term and send its last label to the shared
  // destination.
  fn add_term<I: Iterator<Item = i32>>(
    builder: &mut Builder,
    mut state: i32,
    arriving: i32,
    labels: I,
  ) -> Result<()> {
    let mut labels = labels.peekable();
    while let Some(label) = labels.next() {
      let next_state = if labels.peek().is_none() {
        arriving
      } else {
        builder.create_state()
      };
      builder.add_transition_label(state, next_state, label)?;
      state = next_state;
    }
    Ok(())
  }
  // Walk backwards, connecting missing positions to the closest preceding departure. A hole spans
  // one position even if another token jumps across that entire range.
  fn add_holes(
    builder: &mut Builder,
    positions: &mut RollingBuffer<Position>,
    mut pos: i32,
  ) -> Result<()> {
    let mut data = positions.get(pos)?;
    while pos > 0 {
      // Remember whether this position needed a hole before borrowing its predecessor.
      let missing_arrival = data.arriving == -1;
      if missing_arrival {
        data.arriving = builder.create_state();
        builder.add_transition_label(data.arriving, data.leaving, POS_SEP)?;
      }
      let arriving = data.arriving;
      let prev = positions.get(pos - 1)?;
      // Both sides of the boundary already exist, so no earlier gap needs filling from here.
      if !missing_arrival && prev.leaving != -1 {
        break;
      }
      if prev.leaving == -1 {
        prev.leaving = if pos == 1 { 0 } else { builder.create_state() };
        if prev.arriving != -1 {
          builder.add_transition_label(prev.arriving, prev.leaving, POS_SEP)?;
        }
      }
      builder.add_transition_label(prev.leaving, arriving, HOLE)?;
      pos -= 1;
      data = prev;
    }
    Ok(())
  }
}
