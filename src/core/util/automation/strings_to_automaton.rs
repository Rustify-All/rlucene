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
use std::borrow::Borrow;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::{Hash, Hasher};

use crate::core::index::{BytesRef, BytesRefBuilder, BytesRefValue};
use crate::core::util::access::ByteSource;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::automation::automata::Automata;
use crate::core::util::automation::automaton::{Automaton, Builder};
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::unicode_util::{UTF8CodePoint, UnicodeUtil};
/// Builds a minimal, deterministic [`Automaton`] that accepts a set of strings
/// using the algorithm described in [Incremental Construction of Minimal Acyclic Finite-State Automata by Daciuk, Mihov, Watson and Watson](https://aclanthology.org/J00-1002.pdf).
///
/// Construction requires sorted input and runs in nearly linear time in the
/// input size. [`Automata`] provides entry points for Unicode code points and
/// raw byte labels, accepting either slices or iterators.
///
/// - [`Automata::make_string_union`]
/// - [`Automata::make_binary_string_union`]
/// - [`Automata::make_string_union_from_iter`]
/// - [`Automata::make_binary_string_union_from_iter`]
pub(crate) struct StringsToAutomaton {
  /// A "registry" for state interning.
  pub(crate) state_registry: HashMap<State, usize>,
  /// All automaton states. State references are stored as indexes into this
  /// vector.
  pub(crate) all_states: Vec<State>,
  /// Root automaton state.
  pub(crate) root: usize,
  /// Used for input order checking (only through assertions right now)
  pub(crate) previous: Option<BytesRefBuilder<Vec<u8>>>,
}

impl StringsToAutomaton {
  pub(crate) fn new() -> Self {
    StringsToAutomaton {
      state_registry: HashMap::new(),
      all_states: vec![State::new()],
      root: 0,
      previous: None,
    }
  }
  /// Copies `current` into an internal buffer.
  fn set_previous<BS: ByteSource>(&mut self, current: &BytesRef<BS>) -> Result<()> {
    match &mut self.previous {
      Some(prev) => {
        prev.copy_bytes_from_ref(current)?;
      },
      None => {
        let mut builder = BytesRefBuilder::new();
        builder.copy_bytes_from_ref(current)?;
        self.previous = Some(builder);
      },
    }
    Ok(())
  }
  fn create_state(&mut self) -> usize {
    self.all_states.push(State::new());
    self.all_states.len() - 1
  }
  /// Internal recursive traversal for conversion.
  fn convert<const DENSE: bool>(
    a: &mut Builder,
    state: usize,
    all_states: &[State],
    visited: &mut HashMap<usize, i32>,
    dense: &mut [i32],
  ) -> Result<i32> {
    let converted = if DENSE {
      if dense[state] != -1 {
        return Ok(dense[state]);
      }
      let converted = a.create_state();
      a.set_accept(converted, all_states[state].is_final);
      dense[state] = converted;
      converted
    } else {
      match visited.entry(state) {
        Entry::Occupied(entry) => return Ok(*entry.get()),
        Entry::Vacant(entry) => {
          let converted = a.create_state();
          let s = &all_states[state];
          a.set_accept(converted, s.is_final);
          entry.insert(converted);
          converted
        },
      }
    };

    let s = &all_states[state];
    for (i, &target) in s.states.iter().enumerate() {
      let v = Self::convert::<DENSE>(a, target, all_states, visited, dense)?;
      a.add_transition_label(converted, v, s.labels[i])?;
    }

    Ok(converted)
  }
  /// Called after adding all terms. Performs final minimization and converts
  /// the result to an [`Automaton`].
  fn complete_and_convert(&mut self) -> Result<Automaton> {
    if self.all_states[self.root].has_children() {
      self.replace_or_register(self.root)?;
    }

    let num_states = self.state_registry.len() + 1;
    self.state_registry.clear();

    let mut a = Builder::new();
    // Interning may leave many unreachable old states. Bound the dense table
    // relative to the registered state count and keep -1 outside valid IDs.
    if self.all_states.len() <= num_states.saturating_mul(2)
      && self.all_states.len() <= i32::MAX as usize
    {
      Self::convert::<true>(
        &mut a,
        self.root,
        &self.all_states,
        &mut HashMap::new(),
        &mut vec![-1; self.all_states.len()],
      )?;
    } else {
      Self::convert::<false>(
        &mut a,
        self.root,
        &self.all_states,
        &mut HashMap::with_capacity(num_states),
        &mut [],
      )?;
    }
    a.finish()
  }
  /// Builds a minimal, deterministic automaton from a slice of [`BytesRef`]
  /// values in byte order. When `as_binary` is `true`, each transition label
  /// represents a byte. Otherwise, the input is decoded as UTF-8 and each
  /// transition label represents a Unicode code point.
  pub(crate) fn build<B>(input: &[B], as_binary: bool) -> Result<Automaton>
  where
    B: Borrow<BytesRef<Vec<u8>>>,
  {
    let mut builder = StringsToAutomaton::new();

    for b in input {
      builder.add(b.borrow(), as_binary)?;
    }

    builder.complete_and_convert()
  }
  /// Like [`Self::build`], taking a [`BytesRefIterator`] in byte order.
  pub(crate) fn build_from_iterator<B>(input: &mut B, as_binary: bool) -> Result<Automaton>
  where
    B: BytesRefIterator,
  {
    let mut builder = StringsToAutomaton::new();

    while let Some(b) = input.next()? {
      builder.add(&b.as_bytes_ref(), as_binary)?;
    }

    builder.complete_and_convert()
  }

  fn add<BS: ByteSource>(&mut self, current: &BytesRef<BS>, as_binary: bool) -> Result<()> {
    let bytes = current.bytes.as_slice();
    if current.length > Automata::MAX_STRING_UNION_TERM_LENGTH as usize {
      return Err(LuceneError::illegal_argument(format!(
        "This builder doesn't allow terms that are larger than {} UTF-8 bytes, got {:?}",
        Automata::MAX_STRING_UNION_TERM_LENGTH,
        current.as_byte_slice()
      )));
    }

    if let Some(prev) = &mut self.previous
      && prev.bytes_ref.as_byte_slice().cmp(current.as_byte_slice()) == std::cmp::Ordering::Greater
    {
      return Err(LuceneError::illegal_argument(format!(
        "Input must be in sorted UTF-8 order: {:?} >= {:?}",
        prev.bytes_ref.as_byte_slice(),
        current.as_byte_slice()
      )));
    }
    self.set_previous(current)?;
    // Reuse the decoded code point when traversing non-binary input.
    let mut code_point = UTF8CodePoint::default();

    let mut pos = current.offset;
    let max = current.offset + current.length;
    let mut state = self.root;
    let mut next;

    // Follow the common prefix. Sorted input guarantees that any matching edge is the last
    // child of its parent.
    if as_binary {
      while pos < max {
        let b = bytes[pos] as i32;
        next = self.all_states[state].last_child_with_label(b);
        if let Some(child) = next {
          state = child;
          pos += 1;
        } else {
          break;
        }
      }
    } else {
      while pos < max {
        code_point = *UnicodeUtil::code_point_at(bytes, pos, &mut code_point)?;
        next = self.all_states[state].last_child_with_label(code_point.code_point);
        if let Some(child) = next {
          state = child;
          pos += code_point.num_bytes;
        } else {
          break;
        }
      }
    }

    if self.all_states[state].has_children() {
      self.replace_or_register(state)?;
    }

    // The unmatched suffix requires new states, one per byte or code point.
    if as_binary {
      while pos < max {
        let b = bytes[pos] as i32;
        let new_state = self.new_state(state, b)?;
        state = new_state;
        pos += 1;
      }
    } else {
      while pos < max {
        code_point = *UnicodeUtil::code_point_at(bytes, pos, &mut code_point)?;
        let new_state = self.new_state(state, code_point.code_point)?;
        state = new_state;
        pos += code_point.num_bytes;
      }
    }

    self.all_states[state].is_final = true;

    Ok(())
  }
  fn new_state(&mut self, state: usize, label: i32) -> Result<usize> {
    let new_state = self.create_state();
    self.all_states[state].new_state(label, new_state)
  }
  /// Replaces the last child of `state` with an already registered state or
  /// registers the last child state into the state registry.
  fn replace_or_register(&mut self, state: usize) -> Result<()> {
    let child = self.all_states[state].last_child()?;

    if self.all_states[child].has_children() {
      self.replace_or_register(child)?;
    }
    if let Some(&registered) = self.state_registry.get(&self.all_states[child]) {
      self.all_states[state].replace_last_child(registered);
    } else {
      self
        .state_registry
        .insert(self.all_states[child].clone(), child);
    }
    Ok(())
  }
}

/// A deterministic automaton state with an integer label on each outgoing transition.
#[derive(Debug, Clone)]
pub(crate) struct State {
  /// Labels of outgoing transitions. Indexed identically to [`State::states`].
  /// Labels must be sorted lexicographically.
  pub labels: Vec<i32>,
  /// States reachable from outgoing transitions. Indexed identically to
  /// [`State::labels`].
  pub states: Vec<usize>,
  /// `true` if this state corresponds to the end of at least one input
  /// sequence.
  pub is_final: bool,
}

impl State {
  pub(crate) fn new() -> Self {
    State {
      labels: Vec::new(),
      states: Vec::new(),
      is_final: false,
    }
  }
  /// Returns the target state of a transition leaving this state and labeled
  /// with `label`. If no such transition exists, returns `None`.
  pub(crate) fn get_state(&self, label: i32) -> Option<usize> {
    match self.labels.binary_search(&label) {
      Ok(index) => self.states.get(index).copied(),
      Err(_) => None,
    }
  }
  /// Returns `true` if this state has any children (outgoing transitions).
  pub(crate) fn has_children(&self) -> bool {
    !self.labels.is_empty()
  }
  /// Creates a new outgoing transition labeled `label` and returns the newly
  /// created target state for this transition.
  pub(crate) fn new_state(&mut self, label: i32, new_state: usize) -> Result<usize> {
    debug_assert!(
      self.labels.binary_search(&label).is_err(),
      "State already has transition labeled: {label}"
    );
    if self.labels.len() == self.labels.capacity() {
      let min_size = self.labels.len() + 1;
      ArrayUtil::grow_capacity(&mut self.labels, min_size)?;
    }
    if self.states.len() == self.states.capacity() {
      let min_size = self.states.len() + 1;
      ArrayUtil::grow_capacity(&mut self.states, min_size)?;
    }
    self.labels.push(label);
    self.states.push(new_state);
    Ok(new_state)
  }
  /// Returns the most recent transition's target state.
  pub(crate) fn last_child(&self) -> Result<usize> {
    self
      .states
      .last()
      .copied()
      .ok_or_else(|| LuceneError::illegal_state("state has no outgoing transitions"))
  }
  /// Returns the associated state if the most recent transition is labeled
  /// with `label`.
  pub(crate) fn last_child_with_label(&self, label: i32) -> Option<usize> {
    let index = self.labels.len();
    let state = if index > 0 && self.labels[index - 1] == label {
      Some(self.states[index - 1])
    } else {
      None
    };
    debug_assert_eq!(state, self.get_state(label));
    state
  }
  /// Replace the last added outgoing transition's target state with the given
  /// state.
  pub(crate) fn replace_last_child(&mut self, state: usize) {
    debug_assert!(self.has_children(), "No outgoing transitions.");
    let len = self.states.len();
    self.states[len - 1] = state;
  }
}

impl PartialEq for State {
  fn eq(&self, other: &Self) -> bool {
    // Interned child indices identify entire right languages. Comparing them avoids
    // recursively comparing all suffix paths.
    self.is_final == other.is_final && self.labels == other.labels && self.states == other.states
  }
}

impl Eq for State {}

impl Hash for State {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.is_final.hash(state);
    self.labels.hash(state);
    self.states.hash(state);
  }
}
