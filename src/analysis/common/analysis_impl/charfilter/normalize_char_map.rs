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
use crate::core::store::dummy::dummy_index_output::DummyIndexOutput;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fst_impl::fst::{Arc as FstArc, FST, InputType, target_has_arcs};
use crate::core::util::fst_impl::fst_compiler::Builder as FSTCompilerBuilder;
use crate::core::util::fst_impl::positive_int_outputs::PositiveIntOutputs;
use crate::core::util::ints_ref_builder::IntsRefBuilder;
use std::collections::{BTreeMap, HashMap, btree_map::Entry};
use std::fmt;
use std::sync::Arc;

/// A compiled character map shared by filters. FST outputs are one-based
/// indices into the replacement table so even a deletion has a final output.
#[derive(Clone, Default)]
pub struct NormalizeCharMap {
  pub(super) map: Option<Arc<CompiledMap>>,
}

impl fmt::Debug for NormalizeCharMap {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("NormalizeCharMap")
      .field(
        "entries",
        &self.map.as_ref().map_or(0, |m| m.replacements.len()),
      )
      .finish()
  }
}

pub(super) struct CompiledMap {
  pub(super) fst: FST<PositiveIntOutputs, SharedBytes>,
  pub(super) cached_root_arcs: HashMap<u16, FstArc<i64>>,
  pub(super) replacements: Vec<Box<[u16]>>,
}

impl NormalizeCharMap {
  fn new(fst: FST<PositiveIntOutputs, SharedBytes>, replacements: Vec<Box<[u16]>>) -> Result<Self> {
    // Cache the first arc for each possible starting unit present in the FST. Most unmatched
    // positions then need only one map lookup.
    let mut cached_root_arcs = HashMap::new();
    let mut scratch_arc = fst.get_first_arc_owned();
    let mut reader = fst.get_bytes_reader()?;
    if target_has_arcs(&scratch_arc) {
      fst.read_first_real_target_arc(scratch_arc.target(), &mut scratch_arc, &mut reader)?;
      loop {
        debug_assert_ne!(scratch_arc.label(), -1);
        cached_root_arcs.insert(scratch_arc.label() as u16, scratch_arc.clone());
        if scratch_arc.is_last() {
          break;
        }
        fst.read_next_real_arc(&mut scratch_arc, &mut reader)?;
      }
    }
    Ok(Self {
      map: Some(Arc::new(CompiledMap {
        fst,
        cached_root_arcs,
        replacements,
      })),
    })
  }

  pub fn is_empty(&self) -> bool {
    self.map.is_none()
  }
}

/// Collects mappings in the UTF-16 order required by the two-byte FST. Call [`Self::add`] for
/// each rule, then [`Self::build`] to compile the map.
#[derive(Default)]
pub struct Builder {
  pending_pairs: BTreeMap<Box<[u16]>, Box<[u16]>>,
}

impl Builder {
  pub fn new() -> Self {
    Self::default()
  }

  /// Replaces each matching `pattern` with `replacement`, which may be empty. Returns an error
  /// for an empty pattern or a duplicate key.
  pub fn add(&mut self, pattern: &str, replacement: &str) -> Result<()> {
    self.add_utf16(
      pattern.encode_utf16().collect(),
      replacement.encode_utf16().collect(),
    )
  }

  pub(super) fn add_utf16(&mut self, pattern: Box<[u16]>, replacement: Box<[u16]>) -> Result<()> {
    if pattern.is_empty() {
      return Err(LuceneError::illegal_argument(
        "cannot match the empty string",
      ));
    }
    let entry = self.pending_pairs.entry(pattern);
    let Entry::Vacant(slot) = entry else {
      return Err(LuceneError::illegal_argument(format!(
        "match \"{}\" was already added",
        String::from_utf16_lossy(entry.key())
      )));
    };
    slot.insert(replacement);
    Ok(())
  }

  /// Compiles the pending mappings, returning an empty map if none were added. The FST stores
  /// one-based ordinals in the same order in which the replacements are drained from the sorted
  /// map.
  pub fn build(&mut self) -> Result<NormalizeCharMap> {
    let mut compiler =
      FSTCompilerBuilder::<_, DummyIndexOutput>::new(InputType::Byte2, PositiveIntOutputs)
        .build()?;
    let mut scratch = IntsRefBuilder::new();
    for (index, key) in self.pending_pairs.keys().enumerate() {
      scratch.clear();
      for &unit in key {
        scratch.append(i32::from(unit))?;
      }
      compiler.add(scratch.get(), Some(index as i64 + 1))?;
    }
    let Some(metadata) = compiler.compile()? else {
      return Ok(NormalizeCharMap::default());
    };
    // Freeze the compiled bytes once. Each mapping filter can then traverse the same FST with its
    // own cursor.
    let store = SharedBytes::from_output(compiler.get_fst_reader()?)?;
    let fst = FST::new(metadata, store);
    let replacements = std::mem::take(&mut self.pending_pairs)
      .into_values()
      .collect();
    NormalizeCharMap::new(fst, replacements)
  }
}
