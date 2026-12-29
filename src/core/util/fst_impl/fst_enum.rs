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
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fst_impl::fst::{
  ARCS_FOR_BINARY_SEARCH, ARCS_FOR_CONTINUOUS, ARCS_FOR_DIRECT_ADDRESSING, Arc, BitTable,
  END_LABEL, FST,
};
use crate::core::util::fst_impl::fst_reader::FstReader;
use crate::core::util::fst_impl::outputs::{Outputs, OutputsBound};
use crate::core::util::fst_impl::util::Util;

/// Enumerates terms in an FST and seeks to an exact term, its floor or its ceiling.
pub struct FSTEnum<O, F>
where
  O: Outputs,
  F: FstReader,
{
  pub fst: FST<O, F>,
  pub(crate) arcs: Vec<Arc<O::V>>,
  // Each entry accumulates output along the path from the root to this depth.
  pub(crate) output: Vec<Option<O::V>>,

  pub(crate) fst_reader: F::FstBytesReader,
  pub(crate) upto: usize,
  pub(crate) target_length: usize,
}
impl<O, F> FSTEnum<O, F>
where
  O: Outputs,
  F: FstReader,
{
  /// Initializes the enumeration stack at the root of `fst`.
  pub(crate) fn new(fst: FST<O, F>) -> Result<Self> {
    let fst_reader = fst.get_bytes_reader()?;
    let mut arcs = Vec::with_capacity(10);
    let mut output = Vec::with_capacity(10);
    let root = fst.get_first_arc_owned();
    arcs.push(root);
    output.push(None);

    Ok(Self {
      fst,
      arcs,
      output,
      fst_reader,
      upto: 0,
      target_length: 0,
    })
  }
  fn set_output(
    outputs: &O,
    slots: &mut Vec<Option<O::V>>,
    upto: usize,
    arc_output: &Option<O::V>,
  ) {
    if upto < slots.len() {
      let (prefix, current) = slots.split_at_mut(upto);
      match outputs.add(&prefix[upto - 1], arc_output) {
        None => current[0] = None,
        Some(std::borrow::Cow::Borrowed(output)) => {
          if let Some(current) = &mut current[0] {
            current.assign_from(output);
          } else {
            current[0] = Some(output.clone());
          }
        },
        Some(std::borrow::Cow::Owned(output)) => current[0] = Some(output),
      }
    } else {
      let output = outputs
        .add(&slots[upto - 1], arc_output)
        .map(std::borrow::Cow::into_owned);
      slots.push(output);
    }
  }

  /// Rewinds enum state to match the shared prefix between current term and
  /// target term.
  fn rewind_prefix<FB>(&mut self, sub: &mut FB, target: &FB::V) -> Result<()>
  where
    FB: FSTEnumBase<O, F>,
  {
    if self.upto == 0 {
      self.upto = 1;
      self.grow_slots();
      let (left, right) = self.arcs.split_at_mut(1);
      let arc0 = &left[0];
      let arc1 = &mut right[0];
      self
        .fst
        .read_first_target_arc(arc0, arc1, &mut self.fst_reader)?;
      return Ok(());
    }

    let current_limit = self.upto;
    self.upto = 1;

    {
      // The saved arcs of the common prefix are still valid.
      while self.upto < current_limit && self.upto <= self.target_length + 1 {
        let cmp = sub.get_current_label(self)? - sub.get_target_label(self, target)?;
        if cmp < 0 {
          // The target is ahead. Continue scanning from the current arc.
          break;
        } else if cmp > 0 {
          // The target is behind. Restart at the first outgoing arc of this node.
          let (left, right) = self.arcs.split_at_mut(self.upto);
          let arc_prev = &left[self.upto - 1];
          let arc = &mut right[0];
          self
            .fst
            .read_first_target_arc(arc_prev, arc, &mut self.fst_reader)?;
          break;
        }
        self.upto += 1;
      }
    }

    Ok(())
  }
  /// Advances to the next accepted term, unwinding exhausted branches first.
  pub(crate) fn do_next<FB>(&mut self, sub: &mut FB) -> Result<()>
  where
    FB: FSTEnumBase<O, F>,
  {
    if self.upto == 0 {
      self.upto = 1;
      self.grow_slots();
      let (left, right) = self.arcs.split_at_mut(1);
      let arc0 = &left[0];
      let arc1 = &mut right[0];
      self
        .fst
        .read_first_target_arc(arc0, arc1, &mut self.fst_reader)?;
    } else {
      // Pop the path until an arc has a successor or the entire FST is exhausted.
      while self.arcs[self.upto].is_last() {
        self.upto -= 1;
        if self.upto == 0 {
          return Ok(());
        }
      }

      let arc = &mut self.arcs[self.upto];
      self.fst.read_next_arc(arc, &mut self.fst_reader)?;
    }
    self.push_first(sub)?;
    Ok(())
  }
  /// Seeks to the smallest term greater than or equal to `target`.
  pub(crate) fn do_seek_ceil<FB>(&mut self, sub: &mut FB, target: &FB::V) -> Result<()>
  where
    FB: FSTEnumBase<O, F>,
  {
    // TODO: Returning an explicit match, miss or end status from ceiling and floor seeks
    // could avoid a separate equality check by callers.
    // Reuse the current path up to the shared prefix. A caller intersecting
    // with its own automaton may already know this prefix length.
    self.rewind_prefix(sub, target)?;
    let mut upto = self.upto;

    let mut fst_reader = None;
    // Now scan forward, matching the new suffix of the target
    loop {
      let target_label = sub.get_target_label(self, target)?;
      let arc = &mut self.arcs[upto];

      if arc.bytes_per_arc() != 0 && arc.label() != END_LABEL {
        // Fixed-width arcs admit indexed access. The node flags select the layout.
        let node_flags = arc.node_flags();
        let fst_reader = match &mut fst_reader {
          Some(reader) => reader,
          slot @ None => slot.insert(self.fst.get_bytes_reader()?),
        };
        let result = match node_flags {
          ARCS_FOR_DIRECT_ADDRESSING => {
            match self.do_seek_ceil_array_direct_addressing(upto, target_label, fst_reader, sub)? {
              Some(index) => {
                upto = index;
                Some(())
              },
              None => None,
            }
          },
          ARCS_FOR_BINARY_SEARCH => {
            match self.do_seek_ceil_array_packed(upto, target_label, fst_reader, sub)? {
              Some(index) => {
                upto = index;
                Some(())
              },
              None => None,
            }
          },
          ARCS_FOR_CONTINUOUS => {
            match self.do_seek_ceil_array_continuous(upto, target_label, fst_reader, sub)? {
              Some(index) => {
                upto = index;
                Some(())
              },
              None => None,
            }
          },
          _ => Some(()),
        };

        match result {
          Some(_) => continue,
          None => break,
        }
      } else {
        // Variable-width arcs and the synthetic end label require a linear scan.
        let result = self.do_seek_ceil_list(upto, target_label, sub)?;
        match result {
          Some(index) => {
            upto = index;
          },
          None => break,
        }
      }
    }

    Ok(())
  }

  fn do_seek_ceil_array_continuous<FB>(
    &mut self,
    arc_index: usize,
    target_label: i32,
    reader: &mut F::FstBytesReader,
    sub: &mut FB,
  ) -> Result<Option<usize>>
  where
    FB: FSTEnumBase<O, F>,
  {
    let arc = &mut self.arcs[arc_index];
    let target_index = target_label - arc.first_label();

    if target_index >= arc.num_arcs() {
      // No label in this node reaches the target. Advance at the last fork.
      self.rollback_to_last_fork_then_push(sub)?;
      return Ok(None);
    }

    if target_index < 0 {
      // All labels are greater. Complete the smallest suffix from the first arc.
      self.fst.read_arc_by_continuous(arc, reader, 0)?;
      debug_assert!(arc.label() > target_label);
      self.push_first(sub)?;
      Ok(None)
    } else {
      {
        // A continuous label range gives the exact arc offset directly.
        self.fst.read_arc_by_continuous(arc, reader, target_index)?;
        debug_assert_eq!(arc.label(), target_label);

        Self::set_output(&self.fst.outputs, &mut self.output, self.upto, &arc.output);

        if target_label == END_LABEL {
          return Ok(None);
        }

        sub.set_current_label(arc.label(), self)?;
        self.incr(sub)?;
      }
      debug_assert!(self.upto > arc_index);
      let (left, right) = self.arcs.split_at_mut(self.upto);
      let arc = &left[arc_index];
      let next_arc = &mut right[0];
      self
        .fst
        .read_first_target_arc(arc, next_arc, &mut self.fst_reader)?;
      Ok(Some(self.upto))
    }
  }
  fn do_seek_ceil_array_direct_addressing<FB>(
    &mut self,
    arc_index: usize,
    target_label: i32,
    reader: &mut F::FstBytesReader,
    sub: &mut FB,
  ) -> Result<Option<usize>>
  where
    FB: FSTEnumBase<O, F>,
  {
    let arc = &mut self.arcs[arc_index];
    // The label selects a presence bit. Count earlier set bits to locate the arc.
    let mut target_index = target_label - arc.first_label();

    if target_index >= arc.num_arcs() {
      self.rollback_to_last_fork_then_push(sub)?;
      return Ok(None);
    }

    if target_index < 0 {
      target_index = -1;
    } else if BitTable::is_bit_set(target_index, arc, reader)? {
      {
        // The presence bit confirms an exact match. Read this arc and continue with the next
        // label.
        self
          .fst
          .read_arc_by_direct_addressing(arc, reader, target_index)?;
        debug_assert_eq!(arc.label(), target_label);

        Self::set_output(&self.fst.outputs, &mut self.output, self.upto, &arc.output);

        if target_label == END_LABEL {
          return Ok(None);
        }

        sub.set_current_label(arc.label(), self)?;
        self.incr(sub)?;
      }
      debug_assert!(self.upto > arc_index);
      let (left, right) = self.arcs.split_at_mut(self.upto);
      let arc = &left[arc_index];
      let next_arc = &mut right[0];
      self
        .fst
        .read_first_target_arc(arc, next_arc, &mut self.fst_reader)?;
      return Ok(Some(self.upto));
    }

    // A missing label rounds up to the next present arc.
    let ceil_index = BitTable::next_bit_set(target_index, arc, reader)?;
    debug_assert_ne!(ceil_index, -1);

    self
      .fst
      .read_arc_by_direct_addressing(arc, reader, ceil_index)?;
    debug_assert!(arc.label() > target_label);
    self.push_first(sub)?;
    Ok(None)
  }
  fn do_seek_ceil_array_packed<FB>(
    &mut self,
    arc_index: usize,
    target_label: i32,
    reader: &mut F::FstBytesReader,
    sub: &mut FB,
  ) -> Result<Option<usize>>
  where
    FB: FSTEnumBase<O, F>,
  {
    let arc = &mut self.arcs[arc_index];
    // Packed fixed-width arcs are sorted by label and support binary search.
    let mut idx = Util::binary_search(&self.fst, arc, target_label)?;

    if idx >= 0 {
      // An exact label match lets the search continue at the next depth.
      self.fst.read_arc_by_index(arc, reader, idx)?;
      debug_assert_eq!(arc.arc_idx(), idx);
      debug_assert_eq!(arc.label(), target_label);

      Self::set_output(&self.fst.outputs, &mut self.output, self.upto, &arc.output);

      if target_label == END_LABEL {
        return Ok(None);
      }

      sub.set_current_label(arc.label(), self)?;
      self.incr(sub)?;
      debug_assert!(self.upto > arc_index);
      let (left, right) = self.arcs.split_at_mut(self.upto);
      let arc = &left[arc_index];
      let next_arc = &mut right[0];
      self
        .fst
        .read_first_target_arc(arc, next_arc, &mut self.fst_reader)?;
      return Ok(Some(self.upto));
    }

    idx = -1 - idx;
    if idx == arc.num_arcs() {
      // The insertion point is past the last arc. Restore that arc before backtracking.
      self.fst.read_arc_by_index(arc, reader, idx - 1)?;
      debug_assert!(arc.is_last());

      if self.upto == 0 {
        return Ok(None);
      }
      // Backtrack to the nearest parent with another arc, then follow its smallest completion.
      if self.upto == 0 {
        return Err(LuceneError::illegal_state("upto should be greater than 0"));
      }
      self.upto -= 1;
      while self.upto > 0 {
        let prev_arc = &mut self.arcs[self.upto];
        if !prev_arc.is_last() {
          self.fst.read_next_arc(prev_arc, &mut self.fst_reader)?;
          self.push_first(sub)?;
          return Ok(None);
        }
        self.upto -= 1;
      }
      Ok(None)
    } else {
      // Ceiling - arc with least higher label
      self.fst.read_arc_by_index(arc, reader, idx)?;
      debug_assert!(arc.label() > target_label);
      self.push_first(sub)?;
      Ok(None)
    }
  }
  fn do_seek_ceil_list<FB>(
    &mut self,
    arc_index: usize,
    target_label: i32,
    sub: &mut FB,
  ) -> Result<Option<usize>>
  where
    FB: FSTEnumBase<O, F>,
  {
    let upto = arc_index;
    let arc = &mut self.arcs[upto];
    if arc.label() == target_label {
      Self::set_output(&self.fst.outputs, &mut self.output, self.upto, &arc.output);

      if target_label == END_LABEL {
        return Ok(None);
      }

      // This label matches. Descend one level to compare the next label.
      sub.set_current_label(arc.label(), self)?;
      self.incr(sub)?;
      debug_assert!(self.upto > arc_index);
      let (left, right) = self.arcs.split_at_mut(self.upto);
      let arc = &left[arc_index];
      let next_arc = &mut right[0];
      self
        .fst
        .read_first_target_arc(arc, next_arc, &mut self.fst_reader)?;
      Ok(Some(self.upto))
    } else if arc.label() > target_label {
      self.push_first(sub)?;
      Ok(None)
    } else if arc.is_last() {
      // The target is beyond the last arc. Backtrack to the nearest fork
      // with a larger outgoing label, then take the smallest completion.
      if self.upto == 0 {
        return Err(LuceneError::illegal_state("upto should be greater than 0"));
      }
      self.upto -= 1;
      while self.upto > 0 {
        let prev_arc = &mut self.arcs[self.upto];
        if !prev_arc.is_last() {
          self.fst.read_next_arc(prev_arc, &mut self.fst_reader)?;
          self.push_first(sub)?;
          return Ok(None);
        }
        self.upto -= 1;
      }
      Ok(None)
    } else {
      // Still below the target. Scan the next arc in this list.
      self.fst.read_next_arc(arc, &mut self.fst_reader)?;
      Ok(Some(upto))
    }
  }
  /// Seeks to the largest term less than or equal to `target`.
  pub(crate) fn do_seek_floor<FB>(&mut self, sub: &mut FB, target: &FB::V) -> Result<()>
  where
    FB: FSTEnumBase<O, F>,
  {
    // As in ceiling and exact seeks, an intersecting caller may already know the shared
    // prefix length.
    // Resume at the end of the common prefix and match only the new suffix.
    self.rewind_prefix(sub, target)?;
    let mut upto = self.upto;

    let mut fst_reader = None;

    loop {
      let target_label = sub.get_target_label(self, target)?;
      let arc = &mut self.arcs[upto];

      if arc.bytes_per_arc() != 0 && arc.label() != END_LABEL {
        // Dispatch by the array layout of this fixed-width node.
        let node_flags = arc.node_flags();
        let fst_reader = match &mut fst_reader {
          Some(reader) => reader,
          slot @ None => slot.insert(self.fst.get_bytes_reader()?),
        };
        let result = match node_flags {
          ARCS_FOR_DIRECT_ADDRESSING => {
            match self.do_seek_floor_array_direct_addressing(
              upto,
              target_label,
              fst_reader,
              sub,
              target,
            )? {
              Some(index) => {
                upto = index;
                Some(())
              },
              None => None,
            }
          },
          ARCS_FOR_BINARY_SEARCH => {
            match self.do_seek_floor_array_packed(upto, target_label, fst_reader, sub, target)? {
              Some(index) => {
                upto = index;
                Some(())
              },
              None => None,
            }
          },
          ARCS_FOR_CONTINUOUS => {
            match self.do_seek_floor_continuous(upto, target_label, fst_reader, sub, target)? {
              Some(index) => {
                upto = index;
                Some(())
              },
              None => None,
            }
          },
          _ => Some(()),
        };

        match result {
          Some(_) => {
            continue;
          },
          None => break,
        }
      } else {
        let result = self.do_seek_floor_list(upto, target_label, sub, target)?;
        match result {
          Some(index) => {
            upto = index;
          },
          None => break,
        }
      }
    }

    Ok(())
  }
  fn do_seek_floor_continuous<FB>(
    &mut self,
    arc_index: usize,
    target_label: i32,
    reader: &mut F::FstBytesReader,
    sub: &mut FB,
    target: &FB::V,
  ) -> Result<Option<usize>>
  where
    FB: FSTEnumBase<O, F>,
  {
    let upto = arc_index;
    let arc = &mut self.arcs[upto];
    let target_index = target_label - arc.first_label();

    if target_index < 0 {
      // The target precedes the first arc. Find an earlier branch.
      let result = self.backtrack_to_floor_arc(arc_index, target_label, reader, sub, target)?;
      debug_assert!(result.is_none());
      Ok(None)
    } else if target_index >= arc.num_arcs() {
      // The target follows the last arc. Take its largest completion.
      self.fst.read_last_arc_by_continuous(arc, reader)?;
      debug_assert!(arc.label() < target_label);
      debug_assert!(arc.is_last());
      self.push_last(sub)?;
      Ok(None)
    } else {
      // Every label in a continuous range has an arc.
      self.fst.read_arc_by_continuous(arc, reader, target_index)?;
      debug_assert_eq!(arc.label(), target_label);

      Self::set_output(&self.fst.outputs, &mut self.output, self.upto, &arc.output);

      if target_label == END_LABEL {
        return Ok(None);
      }

      sub.set_current_label(arc.label(), self)?;
      self.incr(sub)?;
      let (left, right) = self.arcs.split_at_mut(self.upto);
      let arc = &left[arc_index];
      let next_arc = &mut right[0];
      self
        .fst
        .read_first_target_arc(arc, next_arc, &mut self.fst_reader)?;
      Ok(Some(self.upto))
    }
  }
  fn do_seek_floor_array_direct_addressing<FB>(
    &mut self,
    arc_index: usize,
    target_label: i32,
    reader: &mut F::FstBytesReader,
    sub: &mut FB,
    target: &FB::V,
  ) -> Result<Option<usize>>
  where
    FB: FSTEnumBase<O, F>,
  {
    let upto = arc_index;
    let arc = &mut self.arcs[upto];
    // Use the label offset in the presence table to address this node.
    let target_index = target_label - arc.first_label();

    if target_index < 0 {
      // No outgoing arc here can supply the floor. Try the preceding fork.
      let result = self.backtrack_to_floor_arc(upto, target_label, reader, sub, target)?;
      debug_assert!(result.is_none());
      Ok(None)
    } else if target_index >= arc.num_arcs() {
      // The target lies past the label range. Follow the final arc.
      self.fst.read_last_arc_by_direct_addressing(arc, reader)?;
      debug_assert!(arc.label() < target_label);
      debug_assert!(arc.is_last());
      self.push_last(sub)?;
      Ok(None)
    } else {
      // A set bit marks an exact match. Otherwise search backward for the floor.
      if BitTable::is_bit_set(target_index, arc, reader)? {
        self
          .fst
          .read_arc_by_direct_addressing(arc, reader, target_index)?;
        debug_assert_eq!(arc.label(), target_label);

        Self::set_output(&self.fst.outputs, &mut self.output, self.upto, &arc.output);

        if target_label == END_LABEL {
          return Ok(None);
        }

        sub.set_current_label(arc.label(), self)?;
        self.incr(sub)?;
        let (left, right) = self.arcs.split_at_mut(self.upto);
        let arc = &left[arc_index];
        let next_arc = &mut right[0];
        self
          .fst
          .read_first_target_arc(arc, next_arc, &mut self.fst_reader)?;
        return Ok(Some(self.upto));
      }
      // Scan backwards to find a floor arc.
      let floor_index = BitTable::previous_bit_set(target_index, arc, reader)?;
      debug_assert_ne!(floor_index, -1);

      self
        .fst
        .read_arc_by_direct_addressing(arc, reader, floor_index)?;
      debug_assert!(arc.label() < target_label);
      debug_assert!(arc.is_last() || self.fst.read_next_arc_label(arc, reader)? > target_label);
      self.push_last(sub)?;
      Ok(None)
    }
  }
  /// Target is beyond the last arc, out of label range. Dead end (target is
  /// after the last arc); rollback to last fork then push.
  fn rollback_to_last_fork_then_push<FB>(&mut self, sub: &mut FB) -> Result<()>
  where
    FB: FSTEnumBase<O, F>,
  {
    if self.upto == 0 {
      return Err(LuceneError::illegal_state("upto should be greater than 0"));
    }
    self.upto -= 1;
    while self.upto > 0 {
      let upto = self.upto;
      let prev_arc = &mut self.arcs[upto];
      if !prev_arc.is_last() {
        self.fst.read_next_arc(prev_arc, &mut self.fst_reader)?;
        self.push_first(sub)?;
        return Ok(());
      }
      self.upto -= 1;
    }
    Ok(())
  }
  /// Backtracks until it finds a node whose first arc is before our target
  /// label. Then on that node, finds the arc just before the
  /// `target_label`.
  ///
  ///
  /// # Returns
  ///
  /// `None` to continue the seek floor recursion loop.
  fn backtrack_to_floor_arc<FB>(
    &mut self,
    arc_index: usize,
    mut target_label: i32,
    reader: &mut F::FstBytesReader,
    sub: &mut FB,
    target: &FB::V,
  ) -> Result<Option<Arc<O::V>>>
  where
    FB: FSTEnumBase<O, F>,
  {
    let mut upto = arc_index;
    loop {
      let (label, is_last, bytes_per_arc, node_flags) = {
        let (left, right) = self.arcs.split_at_mut(upto);
        let prev_arc = &left[self.upto - 1];
        let arc = &mut right[0];
        // First, walk backwards until we find a node which first arc is
        // before our target label.
        self
          .fst
          .read_first_target_arc(prev_arc, arc, &mut self.fst_reader)?;
        (
          arc.label(),
          arc.is_last(),
          arc.bytes_per_arc(),
          arc.node_flags(),
        )
      };

      // Backtrack until the first arc is strictly below the target label.
      if label < target_label {
        if !is_last {
          // Find the last eligible arc before the target at this depth.
          if bytes_per_arc != 0 && label != END_LABEL {
            if node_flags == ARCS_FOR_BINARY_SEARCH {
              self.find_next_floor_arc_binary_search(upto, target_label, reader)?;
            } else if node_flags == ARCS_FOR_DIRECT_ADDRESSING {
              self.find_next_floor_arc_direct_addressing(upto, target_label, reader)?;
            } else if node_flags == ARCS_FOR_CONTINUOUS {
              self.find_next_floor_arc_continuous(upto, target_label, reader)?;
            } else {
              return Err(LuceneError::corrupt_index(format!(
                "invalid FST node flags: {node_flags}"
              )));
            }
          } else {
            let arc = &mut self.arcs[upto];
            while !is_last && self.fst.read_next_arc_label(arc, reader)? < target_label {
              self.fst.read_next_arc(arc, &mut self.fst_reader)?;
            }
          }
        }
        let arc = &mut self.arcs[upto];

        debug_assert!(arc.label() < target_label);
        debug_assert!(arc.is_last() || self.fst.read_next_arc_label(arc, reader)? >= target_label);
        self.push_last(sub)?;
        return Ok(None);
      }

      self.upto -= 1;
      if self.upto == 0 {
        return Ok(None);
      }
      target_label = sub.get_target_label(self, target)?;
      upto = self.upto;
    }
  }
  /// Finds and reads an arc on the current node whose label is strictly less
  /// than the given label. Skips the first arc, finds the next floor arc;
  /// or none if the floor arc is the first arc itself (in this case it
  /// has already been read).
  ///
  ///
  /// Precondition: the given arc is the first arc of the node.
  fn find_next_floor_arc_direct_addressing(
    &mut self,
    arc_index: usize,
    target_label: i32,
    reader: &mut F::FstBytesReader,
  ) -> Result<()> {
    let arc = &mut self.arcs[arc_index];
    debug_assert_eq!(arc.node_flags(), ARCS_FOR_DIRECT_ADDRESSING);
    debug_assert_ne!(arc.label(), END_LABEL);
    debug_assert_eq!(arc.label(), arc.first_label());

    if arc.num_arcs() > 1 {
      let target_index = target_label - arc.first_label();
      debug_assert!(target_index >= 0);
      if target_index >= arc.num_arcs() {
        // Beyond last arc. Take last arc.
        self.fst.read_last_arc_by_direct_addressing(arc, reader)?;
      } else {
        // Take the preceding arc, even if the target is present.
        let floor_index = BitTable::previous_bit_set(target_index, arc, reader)?;
        if floor_index > 0 {
          self
            .fst
            .read_arc_by_direct_addressing(arc, reader, floor_index)?;
        }
      }
    }

    Ok(())
  }

  /// Same as [`find_next_floor_arc_direct_addressing`](Self::find_next_floor_arc_direct_addressing) for continuous node.
  fn find_next_floor_arc_continuous(
    &mut self,
    arc_index: usize,
    target_label: i32,
    reader: &mut F::FstBytesReader,
  ) -> Result<()> {
    let arc = &mut self.arcs[arc_index];
    debug_assert_eq!(arc.node_flags(), ARCS_FOR_CONTINUOUS);
    debug_assert_ne!(arc.label(), END_LABEL);
    debug_assert_eq!(arc.label(), arc.first_label());

    if arc.num_arcs() > 1 {
      let target_index = target_label - arc.first_label();
      debug_assert!(target_index >= 0);

      if target_index >= arc.num_arcs() {
        // Beyond last arc. Take last arc.
        self.fst.read_last_arc_by_continuous(arc, reader)?;
      } else {
        // Choose the predecessor even if the target label itself exists.
        self
          .fst
          .read_arc_by_continuous(arc, reader, target_index - 1)?;
      }
    }

    Ok(())
  }
  /// Same as [`find_next_floor_arc_direct_addressing`](Self::find_next_floor_arc_direct_addressing) for binary search node.
  fn find_next_floor_arc_binary_search(
    &mut self,
    arc_index: usize,
    target_label: i32,
    reader: &mut F::FstBytesReader,
  ) -> Result<()> {
    let arc = &mut self.arcs[arc_index];
    debug_assert_eq!(arc.node_flags(), ARCS_FOR_BINARY_SEARCH);
    debug_assert_ne!(arc.label(), END_LABEL);
    debug_assert_eq!(arc.arc_idx(), 0);

    if arc.num_arcs() > 1 {
      let idx = Util::binary_search(&self.fst, arc, target_label)?;
      debug_assert_ne!(idx, -1);
      if idx > 1 {
        self.fst.read_arc_by_index(arc, reader, idx - 1)?;
      } else if idx < -2 {
        self.fst.read_arc_by_index(arc, reader, -2 - idx)?;
      }
    }

    Ok(())
  }
  fn do_seek_floor_array_packed<FB>(
    &mut self,
    arc_index: usize,
    target_label: i32,
    reader: &mut F::FstBytesReader,
    sub: &mut FB,
    target: &FB::V,
  ) -> Result<Option<usize>>
  where
    FB: FSTEnumBase<O, F>,
  {
    let upto = arc_index;
    let arc = &mut self.arcs[upto];
    // Use binary search over the packed fixed-width arc array.
    let idx = Util::binary_search(&self.fst, arc, target_label)?;

    if idx >= 0 {
      // Continue matching the suffix after an exact label match.
      self.fst.read_arc_by_index(arc, reader, idx)?;
      debug_assert_eq!(arc.arc_idx(), idx);
      debug_assert_eq!(
        arc.label(),
        target_label,
        "arc.label()={} vs target_label={} mid={}",
        arc.label(),
        target_label,
        idx
      );
      Self::set_output(&self.fst.outputs, &mut self.output, self.upto, &arc.output);

      if target_label == END_LABEL {
        return Ok(None);
      }

      sub.set_current_label(arc.label(), self)?;
      self.incr(sub)?;
      let (left, right) = self.arcs.split_at_mut(self.upto);
      let arc = &left[arc_index];
      let next_arc = &mut right[0];
      self
        .fst
        .read_first_target_arc(arc, next_arc, &mut self.fst_reader)?;
      Ok(Some(self.upto))
    } else if idx == -1 {
      // Insertion point zero places the target before the first arc.
      let result = self.backtrack_to_floor_arc(upto, target_label, reader, sub, target)?;
      debug_assert!(result.is_none());
      Ok(None)
    } else {
      // The negative result encodes -(insertion_point + 1). The floor
      // is the arc immediately before that insertion point.
      let floor_idx = -2 - idx;
      self.fst.read_arc_by_index(arc, reader, floor_idx)?;
      debug_assert!(arc.is_last() || self.fst.read_next_arc_label(arc, reader)? > target_label);
      debug_assert!(
        arc.label() < target_label,
        "arc.label()={} vs target_label={}",
        arc.label(),
        target_label
      );
      self.push_last(sub)?;
      Ok(None)
    }
  }
  fn do_seek_floor_list<FB>(
    &mut self,
    arc_index: usize,
    mut target_label: i32,
    sub: &mut FB,
    target: &FB::V,
  ) -> Result<Option<usize>>
  where
    FB: FSTEnumBase<O, F>,
  {
    let upto = arc_index;
    let arc = &mut self.arcs[upto];
    if arc.label() == target_label {
      Self::set_output(&self.fst.outputs, &mut self.output, self.upto, &arc.output);

      if target_label == END_LABEL {
        return Ok(None);
      }

      // An exact label match lets the floor search continue with the next input label.
      sub.set_current_label(arc.label(), self)?;
      self.incr(sub)?;
      let (left, right) = self.arcs.split_at_mut(self.upto);
      let arc = &left[arc_index];
      let next_arc = &mut right[0];
      self
        .fst
        .read_first_target_arc(arc, next_arc, &mut self.fst_reader)?;
      Ok(Some(self.upto))
    } else if arc.label() > target_label {
      // Variable-width arcs have no backward link. Rescan from the start
      // to locate the predecessor. A ceiling seek only needs the next arc.
      let mut upto = upto;
      loop {
        let (left, right) = self.arcs.split_at_mut(upto);
        let prev_arc = &left[self.upto - 1];
        let arc = &mut right[0];
        // First, walk backwards until we find a first arc
        // that's before our target label:
        self
          .fst
          .read_first_target_arc(prev_arc, arc, &mut self.fst_reader)?;
        if arc.label() < target_label {
          // Then, scan forwards to the arc just before
          // the target label:
          while !arc.is_last()
            && self.fst.read_next_arc_label(arc, &mut self.fst_reader)? < target_label
          {
            self.fst.read_next_arc(arc, &mut self.fst_reader)?;
          }
          self.push_last(sub)?;
          return Ok(None);
        }

        self.upto -= 1;
        if self.upto == 0 {
          return Ok(None);
        }
        target_label = sub.get_target_label(self, target)?;
        upto = self.upto;
      }
    } else if !arc.is_last() {
      let next_label = self.fst.read_next_arc_label(arc, &mut self.fst_reader)?;
      if next_label > target_label {
        self.push_last(sub)?;
        Ok(None)
      } else {
        // The next arc is still at or below the target.
        self.fst.read_next_arc(arc, &mut self.fst_reader)?;
        Ok(Some(upto))
      }
    } else {
      self.push_last(sub)?;
      Ok(None)
    }
  }
  /// Seeks to `target` and returns whether the exact term exists.
  pub(crate) fn do_seek_exact<FB>(&mut self, sub: &mut FB, target: &FB::V) -> Result<bool>
  where
    FB: FSTEnumBase<O, F>,
  {
    // Start at the first label after the current and target terms diverge.
    self.rewind_prefix(sub, target)?;
    let mut upto = self.upto - 1;
    let mut target_label = sub.get_target_label(self, target)?;
    let mut fst_reader = self.fst.get_bytes_reader()?;
    loop {
      let (left, right) = self.arcs.split_at_mut(self.upto);
      let arc = &left[upto];
      let next_arc = &mut right[0];

      let found = self
        .fst
        .find_target_arc(target_label, arc, next_arc, &mut fst_reader)?;

      if found.is_none() {
        // fallback: reset to first arc for correct state
        self
          .fst
          .read_first_target_arc(arc, next_arc, &mut fst_reader)?;
        return Ok(false);
      }

      Self::set_output(
        &self.fst.outputs,
        &mut self.output,
        self.upto,
        &next_arc.output,
      );

      if target_label == END_LABEL {
        // The entire term matched, including its end label.
        return Ok(true);
      }

      // Save the matched label and descend to its successor arcs.
      sub.set_current_label(target_label, self)?;
      upto = self.upto;
      self.incr(sub)?;
      target_label = sub.get_target_label(self, target)?;
    }
  }
  fn incr<FB>(&mut self, sub: &mut FB) -> Result<()>
  where
    FB: FSTEnumBase<O, F>,
  {
    // Existing arcs also have input slots: growth fills the input first,
    // and neither enum context shrinks its buffer.
    if self.upto + 1 < self.arcs.len() {
      self.upto += 1;
      Ok(())
    } else {
      self.incr_and_grow(sub)
    }
  }
  fn incr_and_grow<FB>(&mut self, sub: &mut FB) -> Result<()>
  where
    FB: FSTEnumBase<O, F>,
  {
    self.upto += 1;
    sub.grow(self)?;
    debug_assert!(self.upto <= i32::MAX as usize);
    self.grow_slots();
    Ok(())
  }
  fn grow_slots(&mut self) {
    // A new depth needs one slot; leave spare Vec capacity uninitialized.
    if self.arcs.len() <= self.upto {
      self.arcs.push(Arc::with_outputs(None, None));
    }
  }
  // Append the current arc, then follow first arcs until the end label completes the
  // lexicographically smallest suffix.
  fn push_first<FB>(&mut self, sub: &mut FB) -> Result<()>
  where
    FB: FSTEnumBase<O, F>,
  {
    let mut upto = self.upto;
    let mut label = self.arcs[upto].label();
    loop {
      if self.output.len() == self.upto {
        let output = self
          .fst
          .outputs
          .add(&self.output[self.upto - 1], &self.arcs[self.upto].output)
          .map(std::borrow::Cow::into_owned);
        self.output.push(output);
      } else {
        let (prefix, current) = self.output.split_at_mut(self.upto);
        match self
          .fst
          .outputs
          .add(&prefix[self.upto - 1], &self.arcs[self.upto].output)
        {
          None => current[0] = None,
          Some(std::borrow::Cow::Borrowed(output)) => {
            if let Some(value) = current[0].as_mut() {
              value.assign_from(output);
            } else {
              current[0] = Some(output.clone());
            }
          },
          Some(std::borrow::Cow::Owned(output)) => current[0] = Some(output),
        }
      }

      // The synthetic end label completes the lexicographically first term.
      if label == END_LABEL {
        break;
      }
      sub.set_current_label(label, self)?;
      upto = self.upto;
      self.incr(sub)?;
      let (left, right) = self.arcs.split_at_mut(self.upto);
      let arc = &left[upto];
      let next_arc = &mut right[0];
      self
        .fst
        .read_first_target_arc(arc, next_arc, &mut self.fst_reader)?;
      label = next_arc.label();
    }
    Ok(())
  }
  // Append the current arc and follow last arcs to the end label of the lexicographically largest
  // completion.
  fn push_last<FB>(&mut self, sub: &mut FB) -> Result<()>
  where
    FB: FSTEnumBase<O, F>,
  {
    let mut upto = self.upto;
    let mut label = self.arcs[upto].label();
    loop {
      sub.set_current_label(label, self)?;
      if self.output.len() == self.upto {
        let output = self
          .fst
          .outputs
          .add(&self.output[self.upto - 1], &self.arcs[self.upto].output)
          .map(std::borrow::Cow::into_owned);
        self.output.push(output);
      } else {
        let (prefix, current) = self.output.split_at_mut(self.upto);
        match self
          .fst
          .outputs
          .add(&prefix[self.upto - 1], &self.arcs[self.upto].output)
        {
          None => current[0] = None,
          Some(std::borrow::Cow::Borrowed(output)) => {
            if let Some(value) = current[0].as_mut() {
              value.assign_from(output);
            } else {
              current[0] = Some(output.clone());
            }
          },
          Some(std::borrow::Cow::Owned(output)) => current[0] = Some(output),
        }
      }

      // Stop at the end label of the lexicographically last completion.
      if label == END_LABEL {
        break;
      }
      upto = self.upto;
      self.incr(sub)?;

      let (left, right) = self.arcs.split_at_mut(self.upto);
      let arc = &left[upto];
      let next_arc = &mut right[0];
      self
        .fst
        .read_last_target_arc(arc, next_arc, &mut self.fst_reader)?;
      label = next_arc.label();
    }

    Ok(())
  }
}
pub(crate) trait FSTEnumBase<O, F>
where
  O: Outputs,
  F: FstReader,
{
  type V;
  fn get_target_label(&self, base: &FSTEnum<O, F>, target: &Self::V) -> Result<i32>;
  fn get_current_label(&self, base: &FSTEnum<O, F>) -> Result<i32>;
  fn set_current_label(&mut self, label: i32, base: &FSTEnum<O, F>) -> Result<()>;
  fn grow(&mut self, base: &FSTEnum<O, F>) -> Result<()>;
}
/// Holds a single input + output pair, parameterized by its output payload type.
#[derive(Clone)]
pub struct InputOutput<T, I> {
  pub input: I,
  pub output: Option<T>,
}
