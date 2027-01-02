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
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, State};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::rolling_buffer::{Resettable, RollingBuffer};

/// Buffers tokens leaving one input position until the destinations of their paths are known.
struct InputNode {
  // Snapshots of all outgoing tokens in input order.
  tokens: Vec<Option<State>>,
  // Absolute input position, or -1 while this slot is unassigned.
  node: i32,
  // Farthest destination. Once the input reaches it, no later path can change these spans.
  max_to_node: i32,
  // Nearest destination. A jump beyond it may have crossed a hole.
  min_to_node: i32,
  // Current output position. A longer path can push this mapping forward until it is released.
  output_node: i32,
  // Index of the next outgoing token to restore.
  next_out: usize,
}
impl Default for InputNode {
  fn default() -> Self {
    Self {
      tokens: Vec::new(),
      node: -1,
      max_to_node: -1,
      min_to_node: i32::MAX,
      output_node: -1,
      next_out: 0,
    }
  }
}
impl Resettable for InputNode {
  fn reset(&mut self) {
    self.tokens.clear();
    self.node = -1;
    self.output_node = -1;
    self.max_to_node = -1;
    self.min_to_node = i32::MAX;
    self.next_out = 0;
  }
}

/// Groups the input positions currently mapped to a single output position.
struct OutputNode {
  input_nodes: Vec<i32>,
  // Absolute output position, or -1 before assignment.
  node: i32,
  // Index of the input position whose tokens are being released.
  next_out: usize,
  // Latest start offset among tokens leaving this output position.
  start_offset: i32,
  // Earliest end offset among tokens arriving here.
  end_offset: i32,
}
impl Default for OutputNode {
  fn default() -> Self {
    Self {
      input_nodes: Vec::new(),
      node: -1,
      next_out: 0,
      start_offset: -1,
      end_offset: -1,
    }
  }
}
impl Resettable for OutputNode {
  fn reset(&mut self) {
    self.input_nodes.clear();
    self.node = -1;
    self.next_out = 0;
    self.start_offset = -1;
    self.end_offset = -1;
  }
}

/// Flattens a token graph for indexing. The index records positions but does not retain the
/// position lengths needed to reconstruct arbitrary paths. This filter merges input positions so
/// that alternatives share a linear sequence of output positions.
///
/// Flattening can admit sequences that were absent from the graph and remove valid sequences.
/// Keep the original graph for query parsers that can follow its paths.
pub struct FlattenGraphFilter<T> {
  base: TokenFilterBase<T>,
  input_nodes: RollingBuffer<InputNode>,
  output_nodes: RollingBuffer<OutputNode>,
  // Input position from which the most recently read token leaves.
  input_from: i32,
  // Output position currently being drained.
  output_from: i32,
  done: bool,
  // Position of the last emitted token, used to compute the next increment.
  last_output_from: i32,
  final_offset: i32,
  final_pos_inc: i32,
  max_lookahead_used: usize,
  last_start_offset: i32,
}
impl<T: TokenStream> FlattenGraphFilter<T> {
  /// Wraps an input graph and registers the offset, position increment and position length
  /// attributes.
  pub fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::PositionIncrement,
        AttributeKey::PositionLength,
        AttributeKey::Offset,
      ]);
    Self {
      base: TokenFilterBase::new(input),
      input_nodes: RollingBuffer::new(),
      output_nodes: RollingBuffer::new(),
      input_from: 0,
      output_from: 0,
      done: false,
      last_output_from: 0,
      final_offset: 0,
      final_pos_inc: 0,
      max_lookahead_used: 0,
      last_start_offset: 0,
    }
  }
  // Release one token when its destination can no longer move. Returning false can mean that more
  // input is needed, even when there are buffered tokens.
  fn release_buffered_token(&mut self) -> Result<bool> {
    while self.output_from < self.output_nodes.get_max_pos() {
      let max_pos = self.output_nodes.get_max_pos();
      let output = self.output_nodes.get(self.output_from)?;
      // Cross empty output positions without losing their contribution to the next increment.
      if output.input_nodes.is_empty() {
        self.output_from += 1;
        continue;
      }
      // All inputs merged here must be ready. Wait for the most distant destination, unless the
      // entire input has already been consumed.
      let mut max_to_node = -1;
      for &input_node_id in &output.input_nodes {
        let input_node = self.input_nodes.get(input_node_id)?;
        debug_assert_eq!(input_node.output_node, self.output_from);
        max_to_node = max_to_node.max(input_node.max_to_node);
      }
      if max_to_node > self.input_from && !self.done {
        return Ok(false);
      }
      let id = *output
        .input_nodes
        .get(output.next_out)
        .ok_or_else(|| LuceneError::illegal_state("missing input node for output position"))?;
      let input_node = self.input_nodes.get(id)?;
      if self.done && input_node.tokens.is_empty() && self.output_from >= max_pos {
        return Ok(false);
      }
      if input_node.tokens.is_empty() {
        debug_assert_eq!(input_node.next_out, 0);
        // A hole may be merged with several inputs. Do not free earlier
        // input nodes while later outputs can still depend on them.
        if output.input_nodes.len() > 1 {
          output.next_out += 1;
          if output.next_out < output.input_nodes.len() {
            continue;
          }
        }
        self.free_before()?;
        continue;
      }
      let state = input_node
        .tokens
        .get(input_node.next_out)
        .ok_or_else(|| LuceneError::illegal_state("missing buffered token"))?;
      let att = self.base.get_attribute_source_mut();
      att.restore_state(state.as_ref())?;
      debug_assert!(self.output_from >= self.last_output_from);
      // The first token advances past any holes. Further tokens from this output have increment
      // zero.
      att.set_position_increment(self.output_from - self.last_output_from)?;
      // Recover the destination in input coordinates before replacing the length with the span
      // between the two mapped output positions.
      let to_input_node_id = input_node
        .node
        .checked_add(att.get_position_length()?)
        .ok_or_else(|| LuceneError::illegal_argument("position overflow"))?;
      let to_output_node = self.input_nodes.get(to_input_node_id)?.output_node;
      debug_assert!(to_output_node > self.output_from);
      att.set_position_length(to_output_node - self.output_from)?;
      self.last_output_from = self.output_from;
      let input_node = self.input_nodes.get(id)?;
      input_node.next_out += 1;
      let input_exhausted = input_node.next_out == input_node.tokens.len();
      let output_start = output.start_offset;
      let output_end_node = self.output_nodes.get(to_output_node)?;
      // Replacements can have more terms than the original input. Keep
      // offsets monotonic even when the incoming offsets are broken.
      let start_offset = self.last_start_offset.max(output_start);
      let end_offset = start_offset.max(output_end_node.end_offset);
      att.set_offset(start_offset, end_offset)?;
      self.last_start_offset = start_offset;
      if input_exhausted {
        let output = self.output_nodes.get(self.output_from)?;
        output.next_out += 1;
        if output.next_out == output.input_nodes.len() {
          self.free_before()?;
        }
      }
      return Ok(true);
    }
    Ok(false)
  }
  // Retire the completed output position. Its inputs may have arrived out of order, so only
  // release input positions strictly before the smallest one in the group.
  fn free_before(&mut self) -> Result<()> {
    let output = self.output_nodes.get(self.output_from)?;
    self.output_from += 1;
    let free_before = output
      .input_nodes
      .iter()
      .copied()
      .min()
      .ok_or_else(|| LuceneError::no_such_element("no inputs for output node"))?;
    debug_assert!(
      self
        .output_nodes
        .get(self.output_from)?
        .input_nodes
        .iter()
        .all(|&n| free_before <= n)
    );
    self.input_nodes.free_before(free_before)?;
    self.output_nodes.free_before(self.output_from)
  }
}
impl<T: TokenStream> TokenStream for FlattenGraphFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    loop {
      // Drain any stable tokens before requesting more input, including after the input has
      // ended.
      if self.release_buffered_token()? {
        return Ok(true);
      }
      if self.done {
        return Ok(false);
      }
      if self.base.input.increment_token()? {
        let att = self.base.get_attribute_source();
        let position_increment = att.get_position_increment()?;
        self.input_from = self
          .input_from
          .checked_add(position_increment)
          .ok_or_else(|| LuceneError::illegal_argument("position overflow"))?;
        let start_offset = att.start_offset()?;
        let end_offset = att.end_offset()?;
        let input_to = self
          .input_from
          .checked_add(att.get_position_length()?)
          .ok_or_else(|| LuceneError::illegal_argument("position overflow"))?;
        // The input node this token leaves from.
        let src = self.input_nodes.get(self.input_from)?;
        if src.node == -1 {
          self.recover_from_hole(start_offset, position_increment)?;
        } else {
          let src_output = src.output_node;
          let mut out_src = self.output_nodes.get(src_output)?;
          // A long arc may already have mapped this source next to the previous output, hiding a
          // hole on a shorter path. Reassign it before buffering its first outgoing token.
          if position_increment > 1
            && src_output
              - self
                .input_nodes
                .get(self.input_from - position_increment)?
                .output_node
              <= 1
            && self
              .input_nodes
              .get(self.input_from - position_increment)?
              .min_to_node
              != self.input_from
          {
            debug_assert!(self.input_nodes.get(self.input_from)?.tokens.is_empty());
            if let Some(index) = out_src
              .input_nodes
              .iter()
              .position(|&n| n == self.input_from)
            {
              out_src.input_nodes.remove(index);
            }
            self.input_nodes.get(self.input_from)?.output_node = -1;
            // The node already has incoming tokens. Preserve their end offset across the move.
            let prev_end_offset = out_src.end_offset;
            out_src = self.recover_from_hole(start_offset, position_increment)?;
            out_src.end_offset = prev_end_offset;
          }
          // Use the latest outgoing start here and the earliest incoming end at the destination.
          // This keeps the most restrictive bounds of the original tokens.
          if out_src.start_offset == -1 || start_offset > out_src.start_offset {
            out_src.start_offset = start_offset.max(out_src.start_offset);
          }
        }
        let src = self.input_nodes.get(self.input_from)?;
        // Save all attributes before advancing the input. Both destination bounds are needed
        // while other paths can still merge here.
        src
          .tokens
          .push(self.base.get_attribute_source().capture_state()?);
        src.max_to_node = src.max_to_node.max(input_to);
        src.min_to_node = src.min_to_node.min(input_to);
        let src_output = src.output_node;
        self.max_lookahead_used = self
          .max_lookahead_used
          .max(self.input_nodes.get_buffer_size());
        let dest = self.input_nodes.get(input_to)?;
        if dest.node == -1 {
          dest.node = input_to;
        }
        // Number output nodes sequentially. Each destination can be pushed
        // forward as longer paths arrive, merging inputs at the same depth.
        let output_end_node = src_output + 1;
        if output_end_node > dest.output_node {
          // Move the destination out of its former group before attaching it to the longer path.
          if dest.output_node != -1 {
            let previous = &mut self.output_nodes.get(dest.output_node)?.input_nodes;
            let idx = previous
              .iter()
              .position(|&n| n == input_to)
              .ok_or_else(|| LuceneError::illegal_state("destination not mapped to output"))?;
            previous.remove(idx);
          }
          self
            .output_nodes
            .get(output_end_node)?
            .input_nodes
            .push(input_to);
          dest.output_node = output_end_node;
          debug_assert!(output_end_node <= input_to);
        }
        let out_dest = self.output_nodes.get(dest.output_node)?;
        if out_dest.end_offset == -1 || end_offset < out_dest.end_offset {
          out_dest.end_offset = end_offset;
        }
      } else {
        // Save the end attributes now. Restoring buffered tokens will overwrite them.
        self.base.input.end()?;
        let att = self.base.get_attribute_source();
        self.final_pos_inc = att.get_position_increment()?;
        self.final_offset = att.end_offset()?;
        // Release all buffered tokens before returning false.
        self.done = true;
      }
    }
  }
  fn end(&mut self) -> Result<()> {
    if !self.done {
      self.base.end()?;
    }
    // On normal exhaustion the input has already ended in increment_token.
    let att = self.base.get_attribute_source_mut();
    att.clear_attributes()?;
    // Only a completed input has valid saved end attributes.
    if self.done {
      att.set_position_increment(self.final_pos_inc)?;
      att.set_offset(self.final_offset, self.final_offset)
    } else {
      self.base.end()
    }
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.input_from = -1;
    self.input_nodes.reset();
    // Seed the mapping with position zero even if the first token follows a gap.
    let input = self.input_nodes.get(0)?;
    input.node = 0;
    input.output_node = 0;
    self.output_nodes.reset();
    let out = self.output_nodes.get(0)?;
    out.node = 0;
    out.input_nodes.push(0);
    out.start_offset = 0;
    self.output_from = 0;
    self.last_output_from = -1;
    self.done = false;
    self.final_pos_inc = -1;
    self.final_offset = -1;
    self.last_start_offset = 0;
    self.max_lookahead_used = 0;
    Ok(())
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
impl<T: TokenStream> FlattenGraphFilter<T> {
  // Assign a position to a disconnected source. Reconnect just beyond an earlier reachable
  // destination when possible, so the new mapping leaves room for the intervening hole.
  fn recover_from_hole(&mut self, start_offset: i32, pos_inc: i32) -> Result<&mut OutputNode> {
    // The source was never a destination. A hole removed the dependencies
    // normally used to assign output IDs.
    let src = self.input_nodes.get(self.input_from)?;
    debug_assert_eq!(src.output_node, -1);
    src.node = self.input_from;
    let previous_input_from = self.input_from - pos_inc;
    let out_index = if previous_input_from >= 0 {
      let min_to = self.input_nodes.get(previous_input_from)?.min_to_node;
      if min_to < self.input_from {
        // Leave one position after a possible path to avoid disconnecting it.
        self.input_nodes.get(min_to)?.output_node + 1
      } else {
        // No information about the old connection, so connect to the end.
        self.output_nodes.get_max_pos()
      }
    } else {
      // The first token in the stream follows a hole.
      self.output_nodes.get_max_pos() + 1
    };
    let out_src = self.output_nodes.get(out_index)?;
    self.input_nodes.get(self.input_from)?.output_node = out_index;
    if out_src.node == -1 {
      out_src.node = out_index;
      out_src.start_offset = start_offset;
    } else {
      out_src.start_offset = start_offset.max(out_src.start_offset);
    }
    out_src.input_nodes.push(self.input_from);
    Ok(out_src)
  }
  /// Largest number of live input positions observed while buffering tokens since the last reset.
  pub fn get_max_lookahead_used(&self) -> usize {
    self.max_lookahead_used
  }
}
impl<T: TokenStream> TokenFilter for FlattenGraphFilter<T> {}
impl<T: TokenStream> Closeable for FlattenGraphFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
