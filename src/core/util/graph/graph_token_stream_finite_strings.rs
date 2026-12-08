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
use crate::core::analysis::token_stream::TokenStream;
use crate::core::index::BytesRef;
use crate::core::index::term::Term;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::automation::automaton::{Automaton, Builder};
use crate::core::util::automation::finite_strings_iterator::FiniteStringsIterator;
use crate::core::util::automation::operations::Operations;
use crate::core::util::automation::transition::Transition;
use crate::core::util::automation::transition_accessor::TransitionAccessor;
use crate::core::util::close::Closeable;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use bit_set::BitSet;
use std::borrow::Cow;

/// Consumes a token stream and builds an automaton whose transition labels
/// identify the tokens. Provides helpers to explore the automaton's paths.
pub struct GraphTokenStreamFiniteStrings {
  tokens: Vec<Attributes>,
  det: Automaton,
}

/// Maximum level of recursion allowed in recursive operations.
const MAX_RECURSION_LEVEL: usize = 1000;

/// Replays the tokens on one finite path through the graph.
pub struct FiniteStringsTokenStream<'a> {
  tokens: &'a [Attributes],
  ids: Vec<i32>,
  offset: usize,
  attributes: Attributes,
}

impl<'a> FiniteStringsTokenStream<'a> {
  fn new(tokens: &'a [Attributes], ids: Vec<i32>) -> Result<Self> {
    Ok(Self {
      tokens,
      ids,
      offset: 0,
      attributes: tokens[0].clone_attributes()?,
    })
  }
}

impl Closeable for FiniteStringsTokenStream<'_> {}

impl TokenStream for FiniteStringsTokenStream<'_> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if self.offset < self.ids.len() {
      self.attributes.clear_attributes()?;
      let id = self.ids[self.offset];
      self.tokens[id as usize].copy_to(&mut self.attributes)?;
      self.offset += 1;
      return Ok(true);
    }
    Ok(false)
  }

  fn end(&mut self) -> Result<()> {
    self.default_end()
  }

  fn get_attribute_source(&self) -> &Attributes {
    &self.attributes
  }

  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    &mut self.attributes
  }
}

impl GraphTokenStreamFiniteStrings {
  pub fn new<S: TokenStream<Attrs = Attributes> + ?Sized>(input: &mut S) -> Result<Self> {
    let mut tokens = Vec::new();
    let aut = Self::build(input, &mut tokens)?;
    let det = match Operations::determinize(&aut, Operations::DEFAULT_DETERMINIZE_WORK_LIMIT)? {
      Cow::Owned(det) => det,
      Cow::Borrowed(_) => aut,
    };
    let det = match Operations::remove_dead_states(&det)? {
      Cow::Owned(det) => det,
      Cow::Borrowed(_) => det,
    };
    Ok(Self { tokens, det })
  }

  /// Returns whether `state` starts multiple side paths of different lengths, such as
  /// `new york` and `ny`.
  pub fn has_side_path(&self, state: i32) -> Result<bool> {
    CoreHelper::check_index(state, self.det.get_num_states())?;
    let mut transition = Transition::default();
    let num_transitions = self.det.init_transition(state, &mut transition);
    if num_transitions <= 1 {
      return Ok(false);
    }
    self.det.get_next_transition(&mut transition)?;
    let dest = transition.dest;
    for _ in 1..num_transitions {
      self.det.get_next_transition(&mut transition)?;
      if dest != transition.dest {
        return Ok(true);
      }
    }
    Ok(false)
  }

  /// Returns the tokens that start at `state`.
  pub fn get_terms(&mut self, state: i32) -> Result<Vec<&mut Attributes>> {
    CoreHelper::check_index(state, self.det.get_num_states())?;
    let mut transition = Transition::default();
    let num_transitions = self.det.init_transition(state, &mut transition);
    let mut tokens = Vec::new();
    let mut remaining = self.tokens.as_mut_slice();
    let mut offset = 0;
    // Deterministic transitions have sorted, disjoint label ranges.
    for _ in 0..num_transitions {
      self.det.get_next_transition(&mut transition)?;
      let start = transition.min as usize;
      let end = transition.max as usize + 1;
      let (_, tail) = remaining.split_at_mut(start - offset);
      let (range, rest) = tail.split_at_mut(end - start);
      tokens.extend(range);
      remaining = rest;
      offset = end;
    }
    Ok(tokens)
  }

  /// Returns the terms for `field` that start at `state`.
  pub fn get_terms_with_field(&mut self, field: &str, state: i32) -> Result<Vec<Term>> {
    self
      .get_terms(state)?
      .into_iter()
      .map(|token| {
        token.ensure_packed_token_attributes(&[AttributeKey::TermToBytesRef]);
        let bytes = token
          .get_bytes_ref()?
          .ok_or_else(|| LuceneError::illegal_state("token has no term bytes"))?;
        Ok(Term::new(field, BytesRef::deep_copy_of(bytes)?))
      })
      .collect()
  }

  /// Gets all finite strings from the automaton.
  pub fn get_finite_strings(
    &self,
  ) -> Result<impl Iterator<Item = Result<FiniteStringsTokenStream<'_>>> + '_> {
    self.get_finite_strings_with_start_end(0, -1)
  }

  /// Gets all finite strings from `start_state` to `end_state`, where `-1` permits any
  /// accept state.
  pub fn get_finite_strings_with_start_end(
    &self,
    start_state: i32,
    end_state: i32,
  ) -> Result<impl Iterator<Item = Result<FiniteStringsTokenStream<'_>>> + '_> {
    if start_state < 0 {
      CoreHelper::check_index(start_state, self.det.get_num_states())?;
    }
    let mut it = FiniteStringsIterator::with_start_end(&self.det, start_state, end_state)?;
    let tokens = self.tokens.as_slice();
    Ok(
      std::iter::from_fn(move || {
        let ids = match it.next() {
          Ok(Some(ids)) if ids.length > 0 => ids,
          Ok(_) => return None,
          Err(error) => return Some(Err(error)),
        };
        // The finite strings iterator reuses its buffer. Each stream owns its path IDs.
        let path = ids.ints[ids.offset..ids.offset + ids.length].to_vec();
        Some(FiniteStringsTokenStream::new(tokens, path))
      })
      .fuse(),
    )
  }

  /// Returns the articulation points (cut vertices) of the graph.
  pub fn articulation_points(&self) -> Result<Vec<i32>> {
    let num_states = self.det.get_num_states();
    if num_states == 0 {
      return Ok(Vec::new());
    }

    let mut undirected = Builder::new();
    undirected.copy(&self.det)?;
    let mut transition = Transition::default();
    for state in 0..num_states {
      let num_transitions = self.det.init_transition(state, &mut transition);
      for _ in 0..num_transitions {
        self.det.get_next_transition(&mut transition)?;
        undirected.add_transition_label(transition.dest, state, transition.min)?;
      }
    }
    let num_states = num_states as usize;
    let mut visited = BitSet::with_capacity(num_states);
    let mut depth = vec![0; num_states];
    let mut low = vec![0; num_states];
    let mut parent = vec![-1; num_states];
    let mut points = Vec::new();
    Self::articulation_points_recurse(
      &undirected.finish()?,
      0,
      0,
      &mut depth,
      &mut low,
      &mut parent,
      &mut visited,
      &mut points,
    )?;
    points.reverse();
    Ok(points)
  }

  /// Builds an automaton from the provided token stream.
  fn build<S: TokenStream<Attrs = Attributes> + ?Sized>(
    input: &mut S,
    tokens: &mut Vec<Attributes>,
  ) -> Result<Automaton> {
    let mut builder = Builder::new();
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::PositionIncrement,
        AttributeKey::PositionLength,
      ]);
    input.reset()?;

    let mut pos = -1;
    let mut prev_incr = 1;
    let mut state = -1;
    let mut gap = 0;
    while input.increment_token()? {
      let attributes = input.get_attribute_source();
      let current_incr = attributes.get_position_increment()?;
      if pos == -1 && current_incr < 1 {
        return Err(LuceneError::illegal_state(
          "Malformed TokenStream, start token can't have increment less than 1",
        ));
      }

      if current_incr == 0 {
        if gap > 0 {
          pos -= gap;
        }
      } else {
        pos += 1;
        gap = current_incr - 1;
      }

      let end_pos = pos + attributes.get_position_length()? + gap;
      while state < end_pos {
        state = builder.create_state();
      }

      let id = tokens.len() as i32;
      let mut token = attributes.clone_attributes()?;
      builder.add_transition_label(pos, end_pos, id)?;
      pos += gap;

      // Finite strings produce linear token graphs, so adjust position length and increment.
      token.set_position_length(1)?;
      if current_incr == 0 {
        // A stacked token uses the same increment as the original token at this position.
        token.set_position_increment(prev_incr)?;
      }
      tokens.push(token);

      // Keep the last nonzero increment across multiple stacked tokens.
      if current_incr > 0 {
        prev_incr = current_incr;
      }
    }

    input.end()?;
    if state != -1 {
      builder.set_accept(state, true);
    }
    builder.finish()
  }

  #[allow(clippy::too_many_arguments)]
  fn articulation_points_recurse(
    automaton: &Automaton,
    state: i32,
    d: usize,
    depth: &mut [usize],
    low: &mut [usize],
    parent: &mut [i32],
    visited: &mut BitSet,
    points: &mut Vec<i32>,
  ) -> Result<()> {
    let index = state as usize;
    visited.insert(index);
    depth[index] = d;
    low[index] = d;
    let mut child_count = 0;
    let mut is_articulation = false;
    let mut transition = Transition::default();
    let num_transitions = automaton.init_transition(state, &mut transition);
    for _ in 0..num_transitions {
      automaton.get_next_transition(&mut transition)?;
      let dest = transition.dest as usize;
      if !visited.contains(dest) {
        parent[dest] = state;
        if d < MAX_RECURSION_LEVEL {
          Self::articulation_points_recurse(
            automaton,
            transition.dest,
            d + 1,
            depth,
            low,
            parent,
            visited,
            points,
          )?;
        } else {
          return Err(LuceneError::illegal_argument(
            "Exceeded maximum recursion level during graph analysis",
          ));
        }
        child_count += 1;
        if low[dest] >= depth[index] {
          is_articulation = true;
        }
        low[index] = low[index].min(low[dest]);
      } else if transition.dest != parent[index] {
        low[index] = low[index].min(depth[dest]);
      }
    }
    if (parent[index] != -1 && is_articulation) || (parent[index] == -1 && child_count > 1) {
      points.push(state);
    }
    Ok(())
  }
}
