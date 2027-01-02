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
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::automation::automaton::Automaton;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::collections::VecDeque;

/// Converts a finite acyclic automaton into a token stream. Topological layers become token
/// positions. Transitions out of states in the same layer become alternatives at one position.
pub struct AutomatonToTokenStream;

impl AutomatonToTokenStream {
  /// Groups states into layers starting at state zero and expands each transition range into
  /// individual tokens. Returns an error if the start state is missing or has incoming edges, or
  /// if edges remain after the traversal.
  pub fn to_token_stream(automaton: &Automaton) -> Result<TopoTokenStream> {
    let mut position_nodes: Vec<Vec<usize>> = Vec::new();
    let transitions = automaton.get_sorted_transitions();
    let mut indegree = vec![0; transitions.len()];
    for edges in &transitions {
      for edge in edges {
        indegree[edge.dest as usize] += 1;
      }
    }
    if indegree.is_empty() {
      return Err(LuceneError::illegal_argument("Automaton has no start node"));
    }
    if indegree[0] != 0 {
      return Err(LuceneError::illegal_argument(
        "Start node has incoming edges, creating cycle",
      ));
    }
    let mut no_incoming_edges = VecDeque::new();
    let mut id_to_pos = vec![0; transitions.len()];
    no_incoming_edges.push_back(RemapNode { id: 0, pos: 0 });
    // Process layers in queue order. A destination joins the layer after its last predecessor, so
    // a shorter path can skip several positions.
    while let Some(curr_state) = no_incoming_edges.pop_front() {
      for edge in &transitions[curr_state.id] {
        let dest = edge.dest as usize;
        indegree[dest] -= 1;
        if indegree[dest] == 0 {
          no_incoming_edges.push_back(RemapNode {
            id: dest,
            pos: curr_state.pos + 1,
          });
        }
      }
      if position_nodes.len() == curr_state.pos {
        position_nodes.push(vec![curr_state.id]);
      } else {
        position_nodes[curr_state.pos].push(curr_state.id);
      }
      id_to_pos[curr_state.id] = curr_state.pos;
    }
    // All incoming edges from processed states have now been removed. A cycle prevents the
    // remaining nodes from becoming ready.
    if indegree.iter().any(|&n| n != 0) {
      return Err(LuceneError::illegal_argument("Cycle found in automaton"));
    }
    let mut edges_by_layer = Vec::with_capacity(position_nodes.len());
    for layer in &position_nodes {
      let mut edges = Vec::new();
      for &state in layer {
        for t in &transitions[state] {
          // A token carries one value. Expand an inclusive label range into parallel edges.
          for val in t.min..=t.max {
            let dest_layer = id_to_pos[t.dest as usize];
            edges.push(EdgeToken {
              destination: dest_layer,
              value: val,
            });
            // An accepting state may also have outgoing transitions. Add an edge
            // to the final layer so paths ending at this state are retained.
            if automaton.is_accept(t.dest) && dest_layer != position_nodes.len() - 1 {
              edges.push(EdgeToken {
                destination: position_nodes.len() - 1,
                value: val,
              });
            }
          }
        }
      }
      edges_by_layer.push(edges);
    }
    Ok(TopoTokenStream::new(edges_by_layer))
  }
}

/// Emits transitions in source-layer order. The source and destination layers supply synthetic
/// offsets, and their difference gives the position length.
pub struct TopoTokenStream {
  edges_by_pos: Vec<Vec<EdgeToken>>,
  current_pos: usize,
  current_edge_index: usize,
  attr: Attributes,
}
impl TopoTokenStream {
  fn new(edges_by_pos: Vec<Vec<EdgeToken>>) -> Self {
    let mut attr = Attributes::default();
    attr.ensure_packed_token_attributes(&[
      AttributeKey::CharTerm,
      AttributeKey::PositionIncrement,
      AttributeKey::PositionLength,
      AttributeKey::Offset,
    ]);
    Self {
      edges_by_pos,
      current_pos: 0,
      current_edge_index: 0,
      attr,
    }
  }
}
impl TokenStream for TopoTokenStream {
  type Attrs = Attributes;
  fn increment_token(&mut self) -> Result<bool> {
    self.attr.clear_attributes()?;
    while self.current_pos < self.edges_by_pos.len()
      && self.current_edge_index == self.edges_by_pos[self.current_pos].len()
    {
      self.current_edge_index = 0;
      self.current_pos += 1;
    }
    if self.current_pos == self.edges_by_pos.len() {
      return Ok(false);
    }
    let current_edge = &self.edges_by_pos[self.current_pos][self.current_edge_index];
    // Keep the low 16 bits of the label. An isolated surrogate cannot be represented by a Rust
    // `char`, so substitute U+FFFD.
    let ch =
      char::from_u32(u32::from(current_edge.value as u16)).unwrap_or(char::REPLACEMENT_CHARACTER);
    self.attr.append_char(ch)?;
    // Only the first edge in a layer advances the position. Other edges start alongside it.
    self
      .attr
      .set_position_increment(i32::from(self.current_edge_index == 0))?;
    self
      .attr
      .set_position_length((current_edge.destination - self.current_pos) as i32)?;
    self
      .attr
      .set_offset(self.current_pos as i32, current_edge.destination as i32)?;
    self.current_edge_index += 1;
    Ok(true)
  }
  fn reset(&mut self) -> Result<()> {
    self.default_reset()?;
    self.attr.clear_attributes()?;
    self.current_pos = 0;
    self.current_edge_index = 0;
    Ok(())
  }
  fn end(&mut self) -> Result<()> {
    self.attr.clear_attributes()?;
    self.attr.set_position_increment(0)?;
    // The terminal layer supplies the final offset but emits no further position.
    let last = self.edges_by_pos.len() as i32 - 1;
    self.attr.set_offset(last, last)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    &self.attr
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    &mut self.attr
  }
}
impl Closeable for TopoTokenStream {}
/// One label leaving the current layer and the layer where the token ends.
struct EdgeToken {
  destination: usize,
  value: i32,
}
/// Original state number paired with the position assigned during topological traversal.
struct RemapNode {
  id: usize,
  pos: usize,
}
