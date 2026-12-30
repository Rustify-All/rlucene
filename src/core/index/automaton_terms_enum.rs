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
use crate::core::index::filtered_terms_enum::{
  AcceptStatus, FilteredTermsEnum, FilteredTermsEnumBase,
};
use crate::core::index::terms_enum::TermsEnum;
use crate::core::index::{BytesRef, BytesRefBuilder};
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::automation::compiled_automaton::{
  AutomatonEnum, AutomatonType, CompiledAutomaton,
};
use crate::core::util::automation::transition::Transition;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ints_ref_builder::IntsRefBuilder;
use std::borrow::Cow;
use std::sync::Arc;

/// Filters a term dictionary with a compiled automaton through [`FilteredTermsEnum`].
///
/// Check the common suffix, if any, before running the automaton. In seek mode,
/// request a new seek after both hits and misses. Advance the byte string in
/// lexicographic order and follow the smallest viable transitions. A cycle can
/// prevent that walk from reaching a first accepted string, so a seek target
/// may be just a viable prefix.
///
/// On detecting a cycle, scan the dictionary sequentially. Continue past hits
/// and past misses below the exclusive bound. A miss at or above that bound
/// requests another seek.
pub struct AutomatonTermsEnum {
  /// Supplies byte transitions and ordered transition ranges through either a
  /// byte automaton or an NFA runner that computes states on demand.
  automaton: AutomatonEnum,
  /// Optional byte suffix shared by all accepted terms.
  common_suffix_ref: Option<Arc<BytesRef<Vec<u8>>>>,
  // Whether the automaton accepts a finite language.
  finite: bool,
  // Record the generation of each state's last visit so most walks need no table reset.
  visited: Vec<u16>,
  cur_gen: u16,
  // Reusable buffer for the next dictionary seek target.
  seek_bytes_ref: BytesRefBuilder<Vec<u8>>,
  // When a cycle is detected, scan sequentially until a rejected term
  // reaches or passes `linear_upper_bound`.
  linear: bool,
  linear_upper_bound: BytesRef<Vec<u8>>,
  transition: Transition,
  saved_states: IntsRefBuilder<Vec<i32>>,
  start_term: Option<BytesRef<Vec<u8>>>,
}
impl AutomatonTermsEnum {
  /// Creates an experimental filtered iterator over `tenum` for a compiled automaton
  /// of type `Normal`. Other automaton types require their own enumeration strategy.
  pub fn new<TE>(tenum: TE, compiled: &CompiledAutomaton) -> Result<FilteredTermsEnum<TE, Self>>
  where
    TE: TermsEnum,
  {
    Self::with_start_term(tenum, compiled, None)
  }
  pub fn with_start_term<TE>(
    tenum: TE,
    compiled: &CompiledAutomaton,
    start_term: Option<&BytesRef<Vec<u8>>>,
  ) -> Result<FilteredTermsEnum<TE, Self>>
  where
    TE: TermsEnum,
  {
    if compiled.type_ != AutomatonType::Normal {
      return Err(LuceneError::illegal_argument(
        "please use CompiledAutomaton.get_terms_enum instead",
      ));
    }

    let byte_runnable = compiled.get_automaton()?;
    // A finite language has no productive cycles, so there is no need to track revisited
    // states.
    let visited = if compiled.finite {
      Vec::new()
    } else {
      vec![0u16; byte_runnable.get_size()?]
    };
    let sub = Self {
      // Use the same compiled automaton for byte transitions and ordered transition ranges.
      automaton: byte_runnable,
      common_suffix_ref: compiled.common_suffix_ref.clone(),
      finite: compiled.finite,
      visited,
      cur_gen: 0,
      seek_bytes_ref: BytesRefBuilder::new(),
      linear: false,
      linear_upper_bound: BytesRef::new(),
      transition: Transition::default(),
      saved_states: IntsRefBuilder::new(),
      start_term: start_term.cloned(),
    };
    Ok(FilteredTermsEnum::new(tenum, sub))
  }

  /// Marks this state for the current walk when cycle detection is enabled.
  fn set_visited(&mut self, state: i32) -> Result<()> {
    debug_assert!(state >= 0);
    let state = state as usize;
    if !self.finite {
      if state >= self.visited.len() {
        ArrayUtil::grow_with(&mut self.visited, state + 1, || 0)?;
      }
      self.visited[state] = self.cur_gen;
    }
    Ok(())
  }
  /// Reports whether cycle detection recorded this state during the current walk.
  fn is_visited(&self, state: i32) -> bool {
    debug_assert!(state >= 0);
    let state = state as usize;
    !self.finite && state < self.visited.len() && self.visited[state] == self.cur_gen
  }

  /// Enables sequential enumeration after a looping transition at `position`.
  /// Builds the exclusive bound for the range where even a rejected term can
  /// be followed by a sequential read.
  fn set_linear(&mut self, position: usize) -> Result<()> {
    debug_assert!(!self.linear);

    let mut state = 0;
    let mut max_interval = 0xFF;

    for i in 0..position {
      let byte = self.seek_bytes_ref.byte_at(i);
      state = self.automaton.step(state, byte as i32)?;
      debug_assert!(state >= 0, "state = {state}");
    }

    let num_transitions = self.automaton.get_num_transitions_with_state(state)?;
    self
      .automaton
      .init_transition(state, &mut self.transition)?;

    for _ in 0..num_transitions {
      self.automaton.get_next_transition(&mut self.transition)?;
      let ch = self.seek_bytes_ref.byte_at(position) as i32;
      if self.transition.min <= ch && ch <= self.transition.max {
        max_interval = self.transition.max as u8;
        break;
      }
    }
    // Saturate at 0xff. A miss at that byte will request a seek instead of
    // carrying into the prefix to extend the linear range.
    max_interval = max_interval.saturating_add(1);

    // Keep the prefix and append the saturated successor of the transition maximum.
    let length = position + 1;

    if self.linear_upper_bound.bytes.len() < length {
      ArrayUtil::grow_no_copy(&mut self.linear_upper_bound.bytes, length, || 0)?;
    }

    let (copy_target, copy_source, copy_offset) = (
      &mut (self.linear_upper_bound.bytes[..position])[..],
      &self.seek_bytes_ref.bytes().bytes[0..position],
      0,
    );
    copy_target[copy_offset..][..copy_source.len()].copy_from_slice(copy_source);
    self.linear_upper_bound.bytes[position] = max_interval;
    self.linear_upper_bound.length = length;
    self.linear = true;
    Ok(())
  }
  /// Advances the seek buffer to a lexicographically greater candidate. Returns
  /// `Ok(false)` when backtracking exhausts the possible prefixes.
  ///
  /// The walk relies on deterministic byte steps and transitions that cannot lead
  /// to dead states. It may stop at a cycle before the candidate is accepted.
  pub fn next_string(&mut self) -> Result<bool> {
    let mut state;
    let mut pos: usize = 0;

    self.saved_states.grow(self.seek_bytes_ref.length() + 1)?;
    self.saved_states.set_int_at(0, 0);

    loop {
      if !self.finite {
        self.cur_gen = self.cur_gen.wrapping_add(1);
        if self.cur_gen == 0 {
          // Reset the marks only on generation wraparound. The new generation is zero,
          // so no state marked with u16::MAX will appear visited in this pass.
          self.visited.fill(u16::MAX);
        }
      }

      self.linear = false;

      // Cache each state reached before the first rejected byte or the end of the term.
      state = self.saved_states.int_at(pos);
      while pos < self.seek_bytes_ref.length() {
        self.set_visited(state)?;
        let byte = self.seek_bytes_ref.byte_at(pos) as i32;
        let next_state = self.automaton.step(state, byte)?;
        if next_state == -1 {
          break;
        }
        self.saved_states.set_int_at(pos + 1, next_state);
        if !self.linear && self.is_visited(next_state) {
          // A repeated state in this prefix lets us scan the corresponding term range linearly.
          self.set_linear(pos)?;
        }
        state = next_state;
        pos += 1;
      }

      // Keep the viable prefix and try to extend it from its last state.
      if self.next_string_with_position(state, pos)? {
        return Ok(true);
      } else {
        /* No extension works here. Try incrementing an earlier byte. */
        let Some(previous_position) = self.backtrack(pos) else {
          /* No earlier byte can be incremented. */
          return Ok(false);
        };
        pos = previous_position;

        let prev_state = self.saved_states.int_at(pos);
        let byte = self.seek_bytes_ref.byte_at(pos) as i32;
        let new_state = self.automaton.step(prev_state, byte)?;

        if new_state >= 0 && self.automaton.is_accept(new_state)? {
          /* The incremented prefix is already accepted. */
          return Ok(true);
        }

        // After backtracking in an infinite language, replay the prefix so cycle detection sees
        // every state visited in this pass.
        if !self.finite {
          pos = 0;
        }
      }
    }
  }

  /// Tries to advance the seek target while keeping the bytes before `position`.
  /// `state` is the state reached by that prefix. Choose the smallest viable byte
  /// above the current one, or start at zero when extending the buffer. Follow
  /// minimum transitions until an accepting state or a cycle is reached.
  ///
  /// On `Ok(false)` the caller must backtrack to try an earlier position.
  fn next_string_with_position(&mut self, mut state: i32, position: usize) -> Result<bool> {
    // Start at zero for a new byte, or strictly above the rejected byte at this position.
    let mut c = 0;
    if position < self.seek_bytes_ref.length() {
      c = self.seek_bytes_ref.byte_at(position);
      // No byte sorts after 0xff, so the caller must advance an earlier byte.
      if c == 0xFF {
        return Ok(false);
      }
      c += 1;
    }

    self.seek_bytes_ref.set_length(position);
    self.set_visited(state)?;

    let num_transitions = self.automaton.get_num_transitions_with_state(state)?;
    self
      .automaton
      .init_transition(state, &mut self.transition)?;

    // Find the first transition whose range contains a byte at least as large as c.
    let c = c as i32;
    for _ in 0..num_transitions {
      self.automaton.get_next_transition(&mut self.transition)?;
      if self.transition.max >= c {
        let next_char = self.transition.min.max(c);
        // Append the smallest byte in that range that meets the lower bound.
        self.seek_bytes_ref.append_byte(next_char as u8)?;
        state = self.transition.dest;
        // Follow minimum transitions until acceptance or a repeated state.
        while !self.is_visited(state) && !self.automaton.is_accept(state)? {
          self.set_visited(state)?;
          // Dead states have been removed, so a non-accepting state must have an outgoing transition.
          self
            .automaton
            .init_transition(state, &mut self.transition)?;
          self.automaton.get_next_transition(&mut self.transition)?;
          state = self.transition.dest;
          // Append the smallest byte of the first transition.
          self.seek_bytes_ref.append_byte(self.transition.min as u8)?;
          // A cycle lets us switch to a linear scan of this range.
          if !self.linear && self.is_visited(state) {
            self.set_linear(self.seek_bytes_ref.length() - 1)?;
          }
        }
        return Ok(true);
      }
    }

    Ok(false)
  }

  /// Increments the rightmost byte before `position` that is below `0xff` and
  /// truncates the buffer after it. Returns the index to recheck against the
  /// automaton, or `None` if the prefix cannot be incremented.
  fn backtrack(&mut self, mut position: usize) -> Option<usize> {
    debug_assert!(position < i32::MAX as usize);
    while position > 0 {
      position -= 1;
      let next_char = self.seek_bytes_ref.byte_at(position);
      // Skip 0xff bytes because they have no successor in byte order.
      if next_char != 0xFF {
        self.seek_bytes_ref.set_byte_at(position, next_char + 1);
        self.seek_bytes_ref.set_length(position + 1);
        return Some(position);
      }
    }
    None // all solutions exhausted
  }
}
impl FilteredTermsEnumBase for AutomatonTermsEnum {
  /// Tests the common suffix and automaton. The result also determines
  /// whether enumeration continues linearly or seeks to the next candidate.
  fn accept(&mut self, term: &BytesRef<&[u8]>, _ord: i64) -> Result<AcceptStatus> {
    let suffix_ok = match &self.common_suffix_ref {
      None => true,
      Some(suffix) => term.as_byte_slice().ends_with(suffix.as_byte_slice()),
    };

    let v = if suffix_ok {
      if self.automaton.run(term.bytes, term.offset, term.length)? {
        if self.linear {
          AcceptStatus::Yes
        } else {
          AcceptStatus::YesAndSeek
        }
      } else if self.linear && term.compare_to(&self.linear_upper_bound).is_lt() {
        AcceptStatus::No
      } else {
        AcceptStatus::NoAndSeek
      }
    } else if self.linear && term.compare_to(&self.linear_upper_bound).is_lt() {
      AcceptStatus::No
    } else {
      AcceptStatus::NoAndSeek
    };
    Ok(v)
  }

  fn next_seek_term(
    &mut self,
    term: Option<&BytesRef<&[u8]>>,
  ) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    if let Some(t) = term {
      self.seek_bytes_ref.copy_bytes_from_ref(t)?;
    } else {
      match self.start_term {
        Some(ref t) => self.seek_bytes_ref.copy_bytes_from_ref(t)?,
        None => {
          debug_assert_eq!(self.seek_bytes_ref.length(), 0);
          // Without a start term, include the empty term if the initial state accepts it.
          if self.automaton.is_accept(0)? {
            return Ok(Some(Cow::Borrowed(self.seek_bytes_ref.get_bytes_ref())));
          }
        },
      }
    }

    // Compute the next possible term and use its bytes to reposition the underlying iterator.
    let v = if self.next_string()? {
      Some(Cow::Borrowed(self.seek_bytes_ref.get_bytes_ref()))
    } else {
      // No later term can match the automaton.
      None
    };
    Ok(v)
  }
}
