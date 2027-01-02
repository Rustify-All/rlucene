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
use std::borrow::{Borrow, Cow};

use bit_set::BitSet;

use crate::core::util::array_util::ArrayUtil;
use crate::core::util::automation::automaton::Automaton;
use crate::core::util::automation::transition::Transition;
use crate::core::util::automation::transition_accessor::TransitionAccessor;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ints_ref::IntsRef;
use crate::core::util::ints_ref_builder::IntsRefBuilder;

/// Borrows an automaton while enumerating its accepted paths. Use [`FiniteStringsIteratorImpl`]
/// with an owned automaton to keep it inside the iterator.
pub type FiniteStringsIterator<'a> = FiniteStringsIteratorImpl<&'a Automaton>;

/// Enumerates paths accepted by an automaton. Cycles may produce an error,
/// but detection is not guaranteed. The iteration order can change across
/// releases. Different paths through an NFA can yield the same string.
/// An accepting start state with outgoing transitions can also yield the
/// empty string twice, on entry and when its last path has been explored.
#[derive(Debug)]
pub struct FiniteStringsIteratorImpl<A> {
  /// The owned automaton or the reference used for every traversal step.
  a: A,
  /// Stop on reaching this destination even if it has outgoing transitions.
  /// Use `-1` to rely on acceptance alone.
  end_state: i32,
  /// Tracks which states are in the current path, for cycle detection.
  path_states: BitSet,
  /// Builder for current finite string.
  string: IntsRefBuilder<Vec<i32>>,
  /// Stack to hold our current state in the recursion/iteration.
  nodes: Vec<PathNode>,
  /// Emit empty string?
  emit_empty_string: bool,
}

impl<A: Borrow<Automaton>> FiniteStringsIteratorImpl<A> {
  /// Constructs an iterator for all finite strings of the automaton starting
  /// from 0
  pub fn new(a: A) -> Result<Self> {
    Self::with_start_end(a, 0, -1)
  }

  /// Starts at `start_state`. Reaching `end_state` after a transition yields
  /// the current string and stops that path, even if the state does not accept.
  /// Other accepting states still contribute strings. Use `-1` for no such stop.
  pub fn with_start_end(automaton: A, start_state: i32, end_state: i32) -> Result<Self> {
    let a = automaton.borrow();
    let num_states = a.get_num_states();
    let mut nodes = Vec::new();
    let mut path_states = BitSet::new();
    let mut string = IntsRefBuilder::new();

    let emit_empty_string = a.is_accept(start_state);

    // Seed the path with the requested start state if there are edges to explore.
    if num_states > start_state && a.get_num_transitions_with_state(start_state) > 0 {
      nodes.reserve_exact((num_states as usize).clamp(1, 16));
      let mut node = PathNode::new();
      node.reset_state(a, start_state);
      nodes.push(node);
      path_states = BitSet::with_capacity(num_states as usize);
      path_states.insert(start_state as usize);
      string.append(start_state)?;
    }

    Ok(Self {
      a: automaton,
      end_state,
      path_states,
      string,
      nodes,
      emit_empty_string,
    })
  }

  /// Grow path stack, if required.
  fn grow_stack(&mut self, depth: usize) -> Result<()> {
    if self.nodes.len() == depth {
      let min_target_size = self.nodes.len() + 1;
      ArrayUtil::grow_capacity(&mut self.nodes, min_target_size)?;
      self.nodes.push(PathNode::new());
    }
    Ok(())
  }

  /// Returns the next string or `None` when all paths have been explored.
  /// The initial empty string is owned. Other results borrow the reusable
  /// path buffer, so copy any such result needed across the next call.
  #[allow(clippy::should_implement_trait)]
  // std::Iterator cannot return the reused buffer borrowed from self.
  pub fn next(&mut self) -> Result<Option<Cow<'_, IntsRef<Vec<i32>>>>> {
    // Special case the empty string, as usual:
    if self.emit_empty_string {
      self.emit_empty_string = false;
      return Ok(Some(Cow::Owned(IntsRef::new())));
    }

    let mut depth = self.string.length();

    while depth > 0 {
      let node = &mut self.nodes[depth - 1];

      // Get next label leaving current node
      let label = node.next_label(self.a.borrow());
      if label != -1 {
        self.string.set_int_at(depth - 1, label);

        let to = node.to;
        if self.a.borrow().get_num_transitions_with_state(to) != 0 && to != self.end_state {
          // The destination has outgoing transitions. Check for a cycle before descending.
          if self.path_states.contains(to as usize) {
            return Err(LuceneError::illegal_argument("automaton has cycles"));
          }
          self.path_states.insert(to as usize);
          // Push node onto stack:
          self.grow_stack(depth)?;
          self.nodes[depth].reset_state(self.a.borrow(), to);
          depth += 1;
          self.string.set_length(depth);
          self.string.grow(depth)?;
        } else if self.end_state == to || self.a.borrow().is_accept(to) {
          // Yield the current string at the requested end state or an accepting leaf.
          return Ok(Some(Cow::Borrowed(self.string.get())));
        }
      } else {
        // No more transitions leaving this state, pop/return back to previous state:
        let state = node.state;
        debug_assert!(self.path_states.contains(state as usize));
        self.path_states.remove(state as usize);

        depth -= 1;
        self.string.set_length(depth);

        if self.a.borrow().is_accept(state) {
          // After exploring all extensions, yield this state's prefix if it is accepted.
          return Ok(Some(Cow::Borrowed(self.string.get())));
        }
      }
      depth = self.string.length();
    }
    // Finished iteration.
    Ok(None)
  }
}

#[cfg(test)]
impl FiniteStringsIteratorBase for FiniteStringsIterator<'_> {
  fn next(&mut self) -> Result<Option<Cow<'_, IntsRef<Vec<i32>>>>> {
    FiniteStringsIterator::next(self)
  }
}

#[cfg(test)]
pub(crate) trait FiniteStringsIteratorBase {
  /// Returns the next string, or `None` at exhaustion. A borrowed result
  /// must be used or copied before advancing the iterator again.
  fn next(&mut self) -> Result<Option<Cow<'_, IntsRef<Vec<i32>>>>>;
}

/// An entry in the stack of states along the current path.
#[derive(Debug)]
pub(crate) struct PathNode {
  /// Which state the path node ends on, whose transitions we are enumerating.
  pub(crate) state: i32,
  /// Which state the current transition leads to.
  pub(crate) to: i32,
  /// Which transition we are on.
  pub(crate) transition: i32,
  /// Next label to emit in the current inclusive range. Advance to the next
  /// transition once the label exceeds the maximum.
  pub(crate) label: i32,
  t: Transition,
}
impl Default for PathNode {
  fn default() -> Self {
    PathNode::new()
  }
}
impl PathNode {
  pub fn new() -> Self {
    Self {
      state: 0,
      to: 0,
      transition: 0,
      label: 0,
      t: Transition::default(),
    }
  }

  /// Resets this node to start enumerating transitions leaving given state.
  pub fn reset_state(&mut self, a: &Automaton, state: i32) {
    debug_assert!(a.get_num_transitions_with_state(state) != 0);
    self.state = state;
    self.transition = 0;
    a.get_transition(state, 0, &mut self.t);
    self.label = self.t.min;
    self.to = self.t.dest;
  }

  /// Returns next label of current transition, or advances to next
  /// transition. If there are no more transitions, returns -1.
  pub fn next_label(&mut self, a: &Automaton) -> i32 {
    if self.label > self.t.max {
      // All labels on this transition have been used. Advance to the next transition.
      self.transition += 1;
      if self.transition >= a.get_num_transitions_with_state(self.state) {
        // We're done iterating transitions leaving this state
        self.label = -1;
        return -1;
      }
      a.get_transition(self.state, self.transition, &mut self.t);
      self.label = self.t.min;
      self.to = self.t.dest;
    }
    let ret = self.label;
    self.label += 1;
    ret
  }
}
