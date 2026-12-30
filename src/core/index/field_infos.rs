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
use crate::core::index::doc_values_skip_index_type::DocValuesSkipIndexType;
use crate::core::index::doc_values_type::DocValuesType;
use crate::core::index::field_info::FieldInfo;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::vector_encoding::VectorEncoding;
use crate::core::index::vector_similarity_function::VectorSimilarityFunction;
use crate::core::util::TryIntoInt;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use parking_lot::Mutex;
use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;

/// Experimental collection of segment field metadata, indexed by name and number.
#[derive(Default)]
pub struct FieldInfos {
  has_freq: bool,
  has_postings: bool,
  has_prox: bool,
  has_payloads: bool,
  has_offsets: bool,
  has_term_vectors: bool,
  has_norms: bool,
  has_doc_values: bool,
  has_point_values: bool,
  has_vector_values: bool,
  soft_deletes_field: Option<Arc<FieldInfo>>,

  parent_field: Option<Arc<FieldInfo>>,
  // Optional mapping from field numbers to entries in the sorted field list.
  by_number: Option<Box<[u32]>>,
  search_by_number: bool,
  by_name: HashMap<Box<str>, Arc<FieldInfo>>,
  name_slots: Box<[u32]>,
  /// Field metadata in ascending field number order.
  values: Box<[Arc<FieldInfo>]>,
  pub(crate) hook: FieldInfosHook,
}

#[derive(Default)]
pub(crate) enum FieldInfosHook {
  #[default]
  Default,
  Filter(FilterFieldInfosHook),
}

pub(crate) struct FilterFieldInfosHook {
  pub(crate) filtered_names: Arc<HashSet<String>>,
  pub(crate) filtered: Box<[Arc<FieldInfo>]>,

  // Capabilities recomputed for the selected fields in a per-field merge.
  // The vectors flag here refers to term vectors.
  pub(crate) filtered_has_vectors: bool,
  pub(crate) filtered_has_postings: bool,
  pub(crate) filtered_has_prox: bool,
  pub(crate) filtered_has_payloads: bool,
  pub(crate) filtered_has_offsets: bool,
  pub(crate) filtered_has_freq: bool,
  pub(crate) filtered_has_norms: bool,
  pub(crate) filtered_has_doc_values: bool,
  pub(crate) filtered_has_point_values: bool,
}

struct AvailableFieldNames<'a>(&'a HashSet<String>);

impl std::fmt::Display for AvailableFieldNames<'_> {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    for (index, name) in self.0.iter().enumerate() {
      if index != 0 {
        f.write_str(", ")?;
      }
      f.write_str(name)?;
    }
    Ok(())
  }
}

// The immutable word table checks the full field name and falls back to
// the normal map for short names and slots shared by more than one name.
const NAME_SLOT_EMPTY: u32 = u32::MAX;
const NAME_SLOT_COLLISION: u32 = u32::MAX - 1;

macro_rules! field_name_slot {
  ($name:expr, $mask:expr) => {{
    let bytes = $name.as_bytes();
    bytes
      .first_chunk::<8>()
      .zip(bytes.last_chunk::<8>())
      .map(|(first, last)| {
        let first = u64::from_le_bytes(*first);
        let last = u64::from_le_bytes(*last);
        let mixed = (first ^ last.rotate_left(23)).wrapping_mul(0x9e3779b97f4a7c15);
        (((mixed ^ (mixed >> 32)) as usize) & $mask, first, last)
      })
  }};
}

struct FieldInfosDefaults;

impl FieldInfosDefaults {
  fn has_freq(in_: &FieldInfos) -> bool {
    in_.has_freq
  }

  fn has_postings(in_: &FieldInfos) -> bool {
    in_.has_postings
  }

  fn has_prox(in_: &FieldInfos) -> bool {
    in_.has_prox
  }

  fn has_payloads(in_: &FieldInfos) -> bool {
    in_.has_payloads
  }

  fn has_offsets(in_: &FieldInfos) -> bool {
    in_.has_offsets
  }

  fn has_term_vectors(in_: &FieldInfos) -> bool {
    in_.has_term_vectors
  }

  fn has_norms(in_: &FieldInfos) -> bool {
    in_.has_norms
  }

  fn has_doc_values(in_: &FieldInfos) -> bool {
    in_.has_doc_values
  }

  fn has_point_values(in_: &FieldInfos) -> bool {
    in_.has_point_values
  }

  fn size(in_: &FieldInfos) -> usize {
    in_.values.len()
  }

  fn values(in_: &FieldInfos) -> &[Arc<FieldInfo>] {
    &in_.values
  }

  #[inline(always)]
  fn field_info_by_name<'a>(
    in_: &'a FieldInfos,
    field_name: &str,
  ) -> Result<Option<&'a Arc<FieldInfo>>> {
    if !in_.name_slots.is_empty()
      && let Some((slot, first, last)) = field_name_slot!(field_name, in_.name_slots.len() - 1)
    {
      match in_.name_slots[slot] {
        NAME_SLOT_EMPTY => return Ok(None),
        NAME_SLOT_COLLISION => {},
        index => {
          let candidate = &in_.values[index as usize];
          let bytes = candidate.name.as_bytes();
          let same = bytes.len() == field_name.len()
            && if bytes.len() <= 2 * size_of::<u64>() {
              // The two machine words cover the full name, including any overlap.
              bytes.first_chunk::<8>().copied().map(u64::from_le_bytes) == Some(first)
                && bytes.last_chunk::<8>().copied().map(u64::from_le_bytes) == Some(last)
            } else {
              candidate.name == field_name
            };
          return Ok(same.then_some(candidate));
        },
      }
    }
    Ok(
      in_
        .by_name
        .get(field_name)
        .or_else(|| match in_.values.as_ref() {
          [info] if info.name == field_name => Some(info),
          [first, second] => {
            if first.name == field_name {
              Some(first)
            } else if second.name == field_name {
              Some(second)
            } else {
              None
            }
          },
          _ => None,
        }),
    )
  }

  #[inline(always)]
  fn field_info_by_number(in_: &FieldInfos, field_number: i32) -> Result<Option<&Arc<FieldInfo>>> {
    if field_number < 0 {
      return Err(LuceneError::illegal_argument(format!(
        "Illegal field number: {field_number}"
      )));
    }
    Ok(match &in_.by_number {
      Some(by_number) => by_number
        .get(field_number as usize)
        .and_then(|&index| in_.values.get(index as usize)),
      None if in_.search_by_number => in_
        .values
        .binary_search_by_key(&field_number, |info| info.number)
        .ok()
        .map(|index| &in_.values[index]),
      None => match in_.values.as_ref() {
        [info] => (info.number == field_number).then_some(info),
        [first, second] => {
          if first.number == field_number {
            Some(first)
          } else if second.number == field_number {
            Some(second)
          } else {
            None
          }
        },
        values => values.get(field_number as usize),
      },
    })
  }
}

impl FieldInfosHook {
  fn has_freq(&self, in_: &FieldInfos) -> bool {
    match self {
      Self::Default => FieldInfosDefaults::has_freq(in_),
      Self::Filter(hook) => hook.filtered_has_freq,
    }
  }

  fn has_postings(&self, in_: &FieldInfos) -> bool {
    match self {
      Self::Default => FieldInfosDefaults::has_postings(in_),
      Self::Filter(hook) => hook.filtered_has_postings,
    }
  }

  fn has_prox(&self, in_: &FieldInfos) -> bool {
    match self {
      Self::Default => FieldInfosDefaults::has_prox(in_),
      Self::Filter(hook) => hook.filtered_has_prox,
    }
  }

  fn has_payloads(&self, in_: &FieldInfos) -> bool {
    match self {
      Self::Default => FieldInfosDefaults::has_payloads(in_),
      Self::Filter(hook) => hook.filtered_has_payloads,
    }
  }

  fn has_offsets(&self, in_: &FieldInfos) -> bool {
    match self {
      Self::Default => FieldInfosDefaults::has_offsets(in_),
      Self::Filter(hook) => hook.filtered_has_offsets,
    }
  }

  fn has_term_vectors(&self, in_: &FieldInfos) -> bool {
    match self {
      Self::Default => FieldInfosDefaults::has_term_vectors(in_),
      Self::Filter(hook) => hook.filtered_has_vectors,
    }
  }

  fn has_norms(&self, in_: &FieldInfos) -> bool {
    match self {
      Self::Default => FieldInfosDefaults::has_norms(in_),
      Self::Filter(hook) => hook.filtered_has_norms,
    }
  }

  fn has_doc_values(&self, in_: &FieldInfos) -> bool {
    match self {
      Self::Default => FieldInfosDefaults::has_doc_values(in_),
      Self::Filter(hook) => hook.filtered_has_doc_values,
    }
  }

  fn has_point_values(&self, in_: &FieldInfos) -> bool {
    match self {
      Self::Default => FieldInfosDefaults::has_point_values(in_),
      Self::Filter(hook) => hook.filtered_has_point_values,
    }
  }

  fn size(&self, in_: &FieldInfos) -> usize {
    match self {
      Self::Default => FieldInfosDefaults::size(in_),
      Self::Filter(hook) => hook.filtered.len(),
    }
  }

  fn values<'a>(&'a self, in_: &'a FieldInfos) -> &'a [Arc<FieldInfo>] {
    match self {
      Self::Default => FieldInfosDefaults::values(in_),
      Self::Filter(hook) => &hook.filtered,
    }
  }

  #[cold]
  fn field_info_by_name<'a>(
    &'a self,
    in_: &'a FieldInfos,
    field_name: &str,
  ) -> Result<Option<&'a Arc<FieldInfo>>> {
    match self {
      Self::Default => FieldInfosDefaults::field_info_by_name(in_, field_name),
      Self::Filter(hook) => {
        if !hook.filtered_names.contains(field_name) {
          // Report an excluded name as an argument error, just as for a filtered-out number.
          let available_fields = AvailableFieldNames(&hook.filtered_names);
          return Err(LuceneError::illegal_argument(format!(
            "The field named '{field_name}' is not accessible in the current merge context, available ones are: [{available_fields}]"
          )));
        }
        FieldInfosDefaults::field_info_by_name(in_, field_name)
      },
    }
  }

  #[cold]
  fn field_info_by_number<'a>(
    &'a self,
    in_: &'a FieldInfos,
    field_number: i32,
  ) -> Result<Option<&'a Arc<FieldInfo>>> {
    match self {
      Self::Default => FieldInfosDefaults::field_info_by_number(in_, field_number),
      Self::Filter(hook) => {
        let field_info = FieldInfosDefaults::field_info_by_number(in_, field_number)?;
        if let Some(field_info) = &field_info
          && !hook.filtered_names.contains(&field_info.name)
        {
          let available_fields = AvailableFieldNames(&hook.filtered_names);
          return Err(LuceneError::illegal_argument(format!(
            "The field named '{}' numbered '{field_number}' is not accessible in the current merge context, available ones are: [{available_fields}]",
            field_info.name
          )));
        }
        Ok(field_info)
      },
    }
  }
}

impl FieldInfos {
  /// Takes ownership of the field metadata and may reuse the supplied vector
  /// as backing storage.
  pub fn new(infos: Vec<Arc<FieldInfo>>) -> Result<Self> {
    Self::from_infos(infos, None)
  }

  fn from_infos(
    mut infos: Vec<Arc<FieldInfo>>,
    names: Option<HashMap<Box<str>, Arc<FieldInfo>>>,
  ) -> Result<Self> {
    let mut has_term_vectors = false;
    let mut has_postings = false;
    let mut has_prox = false;
    let mut has_payloads = false;
    let mut has_offsets = false;
    let mut has_freq = false;
    let mut has_norms = false;
    let mut has_doc_values = false;
    let mut has_point_values = false;
    let mut has_vector_values = false;
    let mut soft_deletes_field: Option<Arc<FieldInfo>> = None;
    let mut parent_field: Option<Arc<FieldInfo>> = None;

    let build_pair_names = infos.len() == 2;
    let build_names = infos.len() > 2 && names.is_none();
    let mut by_name = if let Some(names) = names.filter(|_| infos.len() > 2) {
      names
    } else if build_names {
      HashMap::with_capacity(infos.len())
    } else {
      HashMap::new()
    };
    let mut max_field_number = -1;
    let mut field_number_strictly_ascending = true;

    for (index, info) in infos.iter().enumerate() {
      let field_number = info.number;
      if field_number < 0 {
        return Err(LuceneError::illegal_argument(format!(
          "illegal field number: {} for field {}",
          info.number, info.name
        )));
      }
      if field_number > max_field_number {
        max_field_number = field_number;
      } else {
        field_number_strictly_ascending = false;
      }
      if build_names && let Some(previous) = by_name.insert(info.name.as_str().into(), info.clone())
      {
        return Err(LuceneError::illegal_argument(format!(
          "duplicate field names: {} and {} have: {}",
          previous.number, info.number, info.name
        )));
      }

      if build_pair_names && index == 1 && infos[0].name == info.name {
        return Err(LuceneError::illegal_argument(format!(
          "duplicate field names: {} and {} have: {}",
          infos[0].number, info.number, info.name
        )));
      }

      has_term_vectors |= info.has_term_vectors();
      has_postings |= info.get_index_options() != &IndexOptions::None;
      has_prox |= info.get_index_options() >= &IndexOptions::DocsAndFreqsAndPositions;
      has_freq |= info.get_index_options() != &IndexOptions::Docs;
      has_offsets |= info.get_index_options() >= &IndexOptions::DocsAndFreqsAndPositionsAndOffsets;
      has_norms |= info.has_norms();
      has_doc_values |= info.get_doc_values_type() != &DocValuesType::None;
      has_payloads |= info.has_payloads();
      has_point_values |= info.get_point_dimension_count() != 0;
      has_vector_values |= info.get_vector_dimension() != 0;
      if info.is_soft_deletes_field() {
        if let Some(ref s) = soft_deletes_field {
          if s.name != info.name {
            return Err(LuceneError::illegal_argument(format!(
              "multiple soft-deletes fields [{} , {}]",
              info.name, s.name
            )));
          }
        } else {
          soft_deletes_field = Some(info.clone());
        }
      }
      if info.is_parent_field() {
        if let Some(ref p) = parent_field {
          if p.name != info.name {
            return Err(LuceneError::illegal_argument(format!(
              "multiple parent fields [{} , {}]",
              info.name, p.name
            )));
          }
        } else {
          parent_field = Some(info.clone());
        }
      }
    }

    let by_number_len = max_field_number.checked_add(1).ok_or_else(|| {
      LuceneError::illegal_argument(format!("field number is too large: {max_field_number}"))
    })? as usize;
    let by_number;
    let search_by_number = infos.len() > 2 && by_number_len > infos.len().saturating_mul(8);
    let values: Vec<Arc<FieldInfo>>;
    if infos.len() <= 2 || (field_number_strictly_ascending && by_number_len == infos.len()) {
      if let [first, second] = infos.as_slice() {
        if first.number == second.number {
          return Err(LuceneError::illegal_argument(format!(
            "duplicate field numbers: {} and {} have: {}",
            first.name, second.name, second.number
          )));
        }
        if first.number > second.number {
          infos.swap(0, 1);
        }
      }
      // Small collections and already sorted dense field numbers need no lookup table.
      by_number = None;
      infos.shrink_to_fit();
      values = infos;
    } else if search_by_number {
      // With more than eight slots per entry, binary search avoids allocating a mostly
      // empty table indexed by the largest field number.
      if !field_number_strictly_ascending {
        let mut seen = HashMap::with_capacity(infos.len());
        for field_info in &infos {
          if let Some(existing) = seen.insert(field_info.number, field_info) {
            return Err(LuceneError::illegal_argument(format!(
              "duplicate field numbers: {} and {} have: {}",
              existing.name, field_info.name, field_info.number
            )));
          }
        }
        infos.sort_unstable_by_key(|fi| fi.number);
      }
      infos.shrink_to_fit();
      values = infos;
      by_number = None;
    } else {
      let mut indexed_slots: smallvec::SmallVec<u32, 8> =
        smallvec::SmallVec::from_iter(std::iter::repeat_n(u32::MAX, by_number_len));
      for (index, field_info) in infos.iter().enumerate() {
        let slot = &mut indexed_slots[field_info.number as usize];
        if let Some(existing) = infos.get(*slot as usize) {
          return Err(LuceneError::illegal_argument(format!(
            "duplicate field numbers: {} and {} have: {}",
            existing.name, field_info.name, field_info.number
          )));
        }
        // Each preceding field occupied a distinct slot, and by_number_len fits in i32.
        *slot = index as u32;
      }
      if by_number_len == infos.len() {
        // Unique field numbers now cover 0..infos.len(), so retain these owners
        // while moving each field into its numbered slot.
        for index in 0..infos.len() {
          while infos[index].number as usize != index {
            let destination = infos[index].number as usize;
            infos.swap(index, destination);
          }
        }
        values = infos;
        by_number = None;
      } else {
        if !field_number_strictly_ascending {
          infos.sort_unstable_by_key(|fi| fi.number);
        }
        // Occupied slots appear in the same field-number order as the sorted values.
        let mut indices = 0..infos.len() as u32;
        let to_index = |slot| {
          if slot == u32::MAX {
            u32::MAX
          } else {
            indices.next().unwrap_or(u32::MAX)
          }
        };
        infos.shrink_to_fit();
        values = infos;
        by_number = Some(if indexed_slots.spilled() {
          indexed_slots.into_vec().into_iter().map(to_index).collect()
        } else {
          let mut slots = Vec::with_capacity(by_number_len);
          slots.extend(indexed_slots.into_iter().map(to_index));
          slots
        });
      }
    }

    let name_slots = if !by_name.is_empty() {
      let mut slots = vec![NAME_SLOT_EMPTY; by_name.len().next_power_of_two() * 4];
      let mask = slots.len() - 1;
      for (index, info) in values.iter().enumerate() {
        if let Some((slot, _, _)) = field_name_slot!(info.name, mask) {
          slots[slot] = if slots[slot] == NAME_SLOT_EMPTY {
            index as u32
          } else {
            NAME_SLOT_COLLISION
          };
        }
      }
      slots.into_boxed_slice()
    } else {
      Box::default()
    };

    Ok(FieldInfos {
      has_freq,
      has_postings,
      has_prox,
      has_payloads,
      has_offsets,
      has_term_vectors,
      has_norms,
      has_doc_values,
      has_point_values,
      has_vector_values,
      soft_deletes_field,
      parent_field,
      by_number: by_number.map(Vec::into_boxed_slice),
      search_by_number,
      by_name,
      name_slots,
      values: values.into_boxed_slice(),
      hook: FieldInfosHook::Default,
    })
  }

  /// Returns whether any field in this view has index options other than
  /// [`IndexOptions::Docs`]. This includes [`IndexOptions::None`], so the flag alone
  /// does not guarantee that a particular field has postings with frequencies.
  pub fn has_freq(&self) -> bool {
    self.hook.has_freq(self)
  }

  /// Returns true if any fields have postings.
  pub fn has_postings(&self) -> bool {
    self.hook.has_postings(self)
  }

  /// Returns true if any fields have positions.
  pub fn has_prox(&self) -> bool {
    self.hook.has_prox(self)
  }

  /// Returns true if any fields have payloads.
  pub fn has_payloads(&self) -> bool {
    self.hook.has_payloads(self)
  }

  /// Returns true if any fields have offsets.
  pub fn has_offsets(&self) -> bool {
    self.hook.has_offsets(self)
  }

  /// Returns true if any fields have term vectors.
  pub fn has_term_vectors(&self) -> bool {
    self.hook.has_term_vectors(self)
  }

  /// Returns true if any fields have norms.
  pub fn has_norms(&self) -> bool {
    self.hook.has_norms(self)
  }

  /// Returns true if any fields have DocValues.
  pub fn has_doc_values(&self) -> bool {
    self.hook.has_doc_values(self)
  }

  /// Returns true if any fields have PointValues.
  pub fn has_point_values(&self) -> bool {
    self.hook.has_point_values(self)
  }

  /// Returns whether the underlying collection has vector values. This flag also
  /// covers fields outside a filtered merge view.
  pub fn has_vector_values(&self) -> bool {
    self.has_vector_values
  }

  /// Borrows the soft-deletes field name, if configured.
  pub fn get_soft_deletes_field(&self) -> Option<&String> {
    self.soft_deletes_field.as_ref().map(|info| &info.name)
  }

  /// Borrows the parent document field name, if configured.
  pub fn get_parent_field(&self) -> Option<&String> {
    self.parent_field.as_ref().map(|info| &info.name)
  }

  /// Returns the number of fields.
  pub fn size(&self) -> usize {
    self.hook.size(self)
  }

  /// Iterates over the shared [`FieldInfo`] entries in ascending field number order.
  pub fn iter(&self) -> std::slice::Iter<'_, Arc<FieldInfo>> {
    self.hook.values(self).iter()
  }

  /// Borrows the field metadata by name. An absent name normally yields `Ok(None)`.
  /// A filtered merge view rejects names outside its selection.
  #[inline(always)]
  pub fn field_info_by_name(&self, field_name: &str) -> Result<Option<&Arc<FieldInfo>>> {
    match self.hook {
      FieldInfosHook::Default => FieldInfosDefaults::field_info_by_name(self, field_name),
      FieldInfosHook::Filter(_) => self.hook.field_info_by_name(self, field_name),
    }
  }

  /// Borrows the field metadata by number. An unassigned nonnegative number yields
  /// `Ok(None)`. Negative numbers and numbers of fields excluded by a merge filter
  /// produce an argument error.
  #[inline(always)]
  pub fn field_info_by_number(&self, field_number: i32) -> Result<Option<&Arc<FieldInfo>>> {
    match self.hook {
      FieldInfosHook::Default => FieldInfosDefaults::field_info_by_number(self, field_number),
      FieldInfosHook::Filter(_) => self.hook.field_info_by_number(self, field_number),
    }
  }
}
/// Shared empty set of field metadata.
pub(crate) static EMPTY: LazyLock<Arc<FieldInfos>> = LazyLock::new(|| {
  Arc::new(expect_invariant!(
    FieldInfos::new(vec![]),
    "an empty built-in field-info collection is valid"
  ))
});

/// Returns field metadata across the leaves of a composite reader.
/// Field numbers in the merged view may differ from those in each leaf.
/// Do not rely on codec-specific field attributes being available.
pub fn get_merged_field_infos<IR>(reader: IR) -> Result<Arc<FieldInfos>>
where
  IR: IndexReader,
{
  let crc = reader.get_context()?;
  let leaves = crc.leaves()?;

  if leaves.is_empty() {
    return Ok(EMPTY.clone());
  }

  if leaves.len() == 1 {
    return leaves[0].reader().get_field_infos();
  }

  let mut soft_deletes_field: Option<String> = None;
  for l in leaves.iter() {
    if let Some(v) = l.reader().get_field_infos()?.get_soft_deletes_field() {
      soft_deletes_field = Some(v.clone());
      break;
    }
  }

  let parent_field = get_and_validate_parent_field(leaves)?;

  let mut builder = Builder::new(Arc::new(Mutex::new(FieldNumbers::new(
    soft_deletes_field,
    parent_field,
  )?)));

  for leaf in leaves {
    for field_info in leaf.reader().get_field_infos()?.iter() {
      builder.add(field_info.as_ref())?;
    }
  }

  Ok(Arc::new(builder.finish_owned()?))
}

pub(crate) fn get_and_validate_parent_field<LR>(
  leaves: &[LeafReaderContext<LR>],
) -> Result<Option<String>>
where
  LR: LeafReader,
{
  let mut the_field: Option<String> = None;
  let mut set = false;

  for ctx in leaves {
    let field_infos = ctx.reader().get_field_infos()?;
    let field = field_infos.get_parent_field();

    if !set {
      the_field = field.cloned();
      set = true;
    } else if field != the_field.as_ref() {
      return Err(LuceneError::illegal_state(format!(
        "expected parent doc field to be \"{:?}\" across all segments \
                 but found a segment with different field \"{:?}\"",
        the_field, field
      )));
    }
  }

  Ok(the_field)
}
/// Returns the unordered set of field names with postings enabled in at least one leaf.
pub fn get_indexed_fields<IR>(reader: IR) -> Result<HashSet<String>>
where
  IR: IndexReader,
{
  let reader = reader.get_context()?;
  let leaves = reader.leaves()?;

  let mut fields = HashSet::new();

  for leaf in leaves {
    let field_infos = leaf.reader().get_field_infos()?;
    for fi in field_infos.iter() {
      if *fi.get_index_options() != IndexOptions::None && !fields.contains(fi.name.as_str()) {
        fields.insert(fi.name.clone());
      }
    }
  }

  Ok(fields)
}

impl<'a> IntoIterator for &'a FieldInfos {
  type Item = &'a Arc<FieldInfo>;
  type IntoIter = std::slice::Iter<'a, Arc<FieldInfo>>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FieldDimensions {
  pub dimension_count: u32,
  pub index_dimension_count: u32,
  pub dimension_num_bytes: u32,
}

const STORE_TERM_VECTORS: u8 = 1;
const OMIT_NORMS: u8 = 1 << 1;
const VECTOR_FLOAT: u8 = 1 << 2;
const DOC_VALUES_RANGE: u8 = 1 << 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FieldProperties {
  pub number: i32,
  pub index_options: IndexOptions,
  schema_flags: u8,
  pub doc_values_type: DocValuesType,
  point_dimensions: Option<[u8; 3]>,
  vector_dimensions: i32,
  vector_similarity: VectorSimilarityFunction,
}

pub(crate) type FieldNumbersLock = Arc<Mutex<FieldNumbers>>;
pub(crate) struct FieldNumbers {
  // Numbers up to assigned_prefix_end are present without individual entries.
  assigned_beyond_prefix: HashSet<i32>,
  field_properties: HashMap<Box<str>, FieldProperties>,
  // Preserve wide dimensions accepted by the low-level FieldInfo API.
  wide_point_dimensions: HashMap<i32, FieldDimensions>,
  assigned_prefix_end: i32,
  // Enforce a single soft-delete field using the name from the writer configuration.
  soft_deletes_field_name: Option<String>,
  // The configured parent field marks parent documents during indexing.
  parent_field_name: Option<String>,
}

impl FieldNumbers {
  pub(crate) fn new<S, P>(
    soft_deletes_field_name: Option<S>,
    parent_field_name: Option<P>,
  ) -> Result<Self>
  where
    S: Into<String>,
    P: Into<String>,
  {
    let soft_deletes_field_name = soft_deletes_field_name.map(Into::into);
    let parent_field_name = parent_field_name.map(Into::into);
    if let (Some(soft), Some(parent)) = (&soft_deletes_field_name, &parent_field_name)
      && soft == parent
    {
      return Err(LuceneError::illegal_argument(format!(
        "parent document and soft-deletes field can't be the same field \"{parent}\""
      )));
    }

    Ok(FieldNumbers {
      assigned_beyond_prefix: HashSet::new(),
      field_properties: HashMap::new(),
      wide_point_dimensions: HashMap::new(),
      assigned_prefix_end: -1,
      soft_deletes_field_name,
      parent_field_name,
    })
  }
  pub(crate) fn verify_field_info(&self, fi: &FieldInfo) -> Result<()> {
    let field_name = fi.get_name();
    self.verify_soft_deleted_field_name(field_name, fi.is_soft_deletes_field())?;
    self.verify_parent_field_name(field_name, fi.is_parent_field())?;
    if let Some(field_properties) = self.field_properties.get(field_name) {
      self.verify_same_schema(fi, field_properties)?;
    }
    Ok(())
  }

  /// Returns the registered number after verifying the field schema. For a new name,
  /// uses its preferred number when available or assigns the first free number.
  pub(crate) fn add_or_get(&mut self, fi: &FieldInfo) -> Result<i32> {
    let field_name = fi.get_name();
    self.verify_soft_deleted_field_name(field_name, fi.is_soft_deletes_field())?;
    self.verify_parent_field_name(field_name, fi.is_parent_field())?;
    let number = match self.field_properties.get(field_name) {
      Some(field_properties) => {
        // A field must keep the same schema, including its DocValues type, across segments.
        self.verify_same_schema(fi, field_properties)?;
        field_properties.number
      },
      None => {
        // First occurrence of this name anywhere in the index.
        let field_dimensions = FieldDimensions {
          dimension_count: fi.get_point_dimension_count().try_convert()?,
          index_dimension_count: fi.get_point_index_dimension_count().try_convert()?,
          dimension_num_bytes: fi.get_point_num_bytes().try_convert()?,
        };
        // Keep the segment's preferred number if globally free. Otherwise fill the first gap
        // after the assigned prefix.
        let preferred = fi.number;
        let next = self.assigned_prefix_end.checked_add(1);
        let field_number = if preferred != -1
          && !(0..=self.assigned_prefix_end).contains(&preferred)
          && !self.assigned_beyond_prefix.contains(&preferred)
        {
          preferred
        } else {
          next.ok_or_else(|| LuceneError::illegal_argument("too many registered field numbers"))?
        };
        debug_assert!(field_number >= 0);
        // Extend the dense prefix across any higher numbers that were already assigned.
        if Some(field_number) == next {
          self.assigned_prefix_end = field_number;
          while let Some(candidate) = self.assigned_prefix_end.checked_add(1)
            && self.assigned_beyond_prefix.remove(&candidate)
          {
            self.assigned_prefix_end = candidate;
          }
        } else {
          self.assigned_beyond_prefix.insert(field_number);
        }
        let schema_flags = if fi.get_index_options() != &IndexOptions::None {
          (u8::from(fi.has_term_vectors()) * STORE_TERM_VECTORS)
            | (u8::from(fi.omits_norms()) * OMIT_NORMS)
        } else {
          0
        };
        let vector_encoding = match fi.get_vector_encoding() {
          VectorEncoding::BYTE(_) => 0,
          VectorEncoding::FLOAT32(_) => VECTOR_FLOAT,
        };
        let skip_index = match fi.doc_values_skip_index_type() {
          DocValuesSkipIndexType::None => 0,
          DocValuesSkipIndexType::Range => DOC_VALUES_RANGE,
        };
        let field_properties = FieldProperties {
          number: field_number,
          index_options: *fi.get_index_options(),
          schema_flags: schema_flags | vector_encoding | skip_index,
          doc_values_type: *fi.get_doc_values_type(),
          point_dimensions: match [
            field_dimensions.dimension_count,
            field_dimensions.index_dimension_count,
            field_dimensions.dimension_num_bytes,
          ]
          .map(u8::try_from)
          {
            [Ok(dimensions), Ok(index_dimensions), Ok(bytes)] => {
              Some([dimensions, index_dimensions, bytes])
            },
            _ => None,
          },
          vector_dimensions: fi.get_vector_dimension(),
          vector_similarity: *fi.get_vector_similarity_function(),
        };
        let number = field_properties.number;
        if field_properties.point_dimensions.is_none() {
          self.wide_point_dimensions.insert(number, field_dimensions);
        }
        self
          .field_properties
          .insert(field_name.into(), field_properties);
        number
      },
    };
    Ok(number)
  }

  fn verify_soft_deleted_field_name(
    &self,
    field_name: &str,
    is_soft_deletes_field: bool,
  ) -> Result<()> {
    if is_soft_deletes_field {
      match self.soft_deletes_field_name.as_ref() {
        None => {
          return Err(LuceneError::illegal_argument(format!(
            "this index has [{field_name}] as soft-deletes already but soft-deletes field is not configured in IWC"
          )));
        },
        Some(existing) if existing != field_name => {
          return Err(LuceneError::illegal_argument(format!(
            "cannot configure [{}] as soft-deletes; this index uses [{}] as soft-deletes already",
            existing, field_name
          )));
        },
        _ => {},
      }
    } else if let Some(ref soft_name) = self.soft_deletes_field_name
      && soft_name == field_name
    {
      return Err(LuceneError::illegal_argument(format!(
        "cannot configure [{soft_name}] as soft-deletes; this index uses [{field_name}] as non-soft-deletes already"
      )));
    }
    Ok(())
  }

  fn verify_parent_field_name(&self, field_name: &str, is_parent_field: bool) -> Result<()> {
    if is_parent_field {
      match self.parent_field_name.as_ref() {
        None => {
          return Err(LuceneError::illegal_argument(format!(
            "can't add field [{field_name}] as parent document field; this IndexWriter has no parent document field configured"
          )));
        },
        Some(existing) if existing != field_name => {
          return Err(LuceneError::illegal_argument(format!(
            "can't add field [{}] as parent document field; this IndexWriter is configured with [{}] as parent document field",
            field_name, existing
          )));
        },
        _ => {},
      }
    } else if let Some(ref parent) = self.parent_field_name {
      // An imported index may use our parent field name for an ordinary field.
      if parent == field_name {
        return Err(LuceneError::illegal_argument(format!(
          "can't add [{field_name}] as non parent document field; this IndexWriter is configured with [{parent}] as parent document field"
        )));
      }
    }
    Ok(())
  }

  fn verify_same_schema(&self, fi: &FieldInfo, field_properties: &FieldProperties) -> Result<()> {
    let field_name = fi.get_name();
    FieldInfo::verify_same_index_options(
      field_name,
      &field_properties.index_options,
      fi.get_index_options(),
    )?;
    if field_properties.index_options != IndexOptions::None {
      let current_term_vector = field_properties.schema_flags & STORE_TERM_VECTORS != 0;
      FieldInfo::verify_same_store_term_vectors(
        field_name,
        current_term_vector,
        fi.has_term_vectors(),
      )?;
      let current_omit_norms = field_properties.schema_flags & OMIT_NORMS != 0;
      FieldInfo::verify_same_omit_norms(field_name, current_omit_norms, fi.omits_norms())?;
    }
    FieldInfo::verify_same_doc_values_type(
      field_name,
      &field_properties.doc_values_type,
      fi.get_doc_values_type(),
    )?;
    FieldInfo::verify_same_doc_values_skip_index(
      field_name,
      if field_properties.schema_flags & DOC_VALUES_RANGE == 0 {
        &DocValuesSkipIndexType::None
      } else {
        &DocValuesSkipIndexType::Range
      },
      fi.doc_values_skip_index_type(),
    )?;
    let [dimensions, index_dimensions, bytes] = match field_properties.point_dimensions {
      Some(dimensions) => dimensions.map(usize::from),
      None => {
        let wide = &self.wide_point_dimensions[&field_properties.number];
        [
          wide.dimension_count as usize,
          wide.index_dimension_count as usize,
          wide.dimension_num_bytes as usize,
        ]
      },
    };
    FieldInfo::verify_same_points_options(
      field_name,
      dimensions,
      index_dimensions,
      bytes,
      fi.get_point_dimension_count(),
      fi.get_point_index_dimension_count(),
      fi.get_point_num_bytes(),
    )?;
    FieldInfo::verify_same_vector_options(
      field_name,
      field_properties.vector_dimensions,
      if field_properties.schema_flags & VECTOR_FLOAT == 0 {
        &VectorEncoding::BYTE(1)
      } else {
        &VectorEncoding::FLOAT32(4)
      },
      &field_properties.vector_similarity,
      fi.get_vector_dimension(),
      fi.get_vector_encoding(),
      fi.get_vector_similarity_function(),
    )?;
    Ok(())
  }
  /// Verifies that `field_name` can receive doc values updates of type `dv_type`.
  /// If the field is missing and `field_must_exist` is false, registers a doc-values-only
  /// field with the requested type.
  ///
  /// # Errors
  ///
  /// Rejects a missing required field, a different type, or an existing field with a
  /// range skip index, points, postings or indexed vectors.
  pub fn verify_or_create_dv_only_field(
    &mut self,
    field_name: &str,
    dv_type: &DocValuesType,
    field_must_exist: bool,
  ) -> Result<()> {
    if !self.field_properties.contains_key(field_name) {
      if field_must_exist {
        return Err(LuceneError::illegal_argument(format!(
          "Can't update [{dv_type:?}] doc values; the field [{field_name}] doesn't exist."
        )));
      } else {
        // Register the new field without postings, points, vectors or a skip index.
        let fi = FieldInfo::new(
          field_name.to_string(),
          -1,
          false,
          false,
          false,
          IndexOptions::None,
          *dv_type,
          DocValuesSkipIndexType::None,
          -1,
          HashMap::new(),
          0,
          0,
          0,
          0,
          VectorEncoding::FLOAT32(4),
          VectorSimilarityFunction::Euclidean,
          self
            .soft_deletes_field_name
            .as_ref()
            .is_some_and(|s| s == field_name),
          self
            .parent_field_name
            .as_ref()
            .is_some_and(|s| s == field_name),
        )?;
        self.add_or_get(&fi)?;
      }
    } else {
      // Verify that the existing field has only DocValues and that its type matches the update.
      let field_props = self.field_properties.get(field_name).ok_or_else(|| {
        LuceneError::illegal_state(format!("field properties are missing for [{field_name}]"))
      })?;
      if *dv_type != field_props.doc_values_type {
        return Err(LuceneError::illegal_argument(format!(
          "Can't update [{:?}] doc values; the field [{}] has inconsistent doc values' type of [{:?}].",
          dv_type, field_name, field_props.doc_values_type
        )));
      }
      if field_props.schema_flags & DOC_VALUES_RANGE != 0 {
        return Err(LuceneError::illegal_argument(format!(
          "Can't update [{dv_type:?}] doc values; the field [{field_name}] must be doc values only field, but it has doc values skip index"
        )));
      }
      if field_props
        .point_dimensions
        .is_none_or(|dimensions| dimensions[0] != 0)
      {
        return Err(LuceneError::illegal_argument(format!(
          "Can't update [{dv_type:?}] doc values; the field [{field_name}] must be doc values only field, but is also indexed with points."
        )));
      }
      if field_props.index_options != IndexOptions::None {
        return Err(LuceneError::illegal_argument(format!(
          "Can't update [{dv_type:?}] doc values; the field [{field_name}] must be doc values only field, but is also indexed with postings."
        )));
      }
      if field_props.vector_dimensions != 0 {
        return Err(LuceneError::illegal_argument(format!(
          "Can't update [{dv_type:?}] doc values; the field [{field_name}] must be doc values only field, but is also indexed with vectors."
        )));
      }
    }
    Ok(())
  }

  /// Builds a doc-values-only [`FieldInfo`] using `new_field_number` and the configured
  /// parent and soft-delete names. Returns `Ok(None)` if the name is unknown or its
  /// doc values type differs from `dv_type`. The new definition starts with no updates,
  /// codec attributes or skip index.
  pub fn construct_field_info(
    &self,
    field_name: &str,
    dv_type: DocValuesType,
    new_field_number: i32,
  ) -> Result<Option<FieldInfo>> {
    let field_props = self.field_properties.get(field_name);
    if let Some(fp) = field_props {
      if dv_type != fp.doc_values_type {
        return Ok(None);
      }
      let is_soft_deletes_field = self
        .soft_deletes_field_name
        .as_ref()
        .is_some_and(|s| s == field_name);
      let is_parent_field = self
        .parent_field_name
        .as_ref()
        .is_some_and(|s| s == field_name);
      Ok(Some(FieldInfo::new(
        field_name.to_string(),
        new_field_number,
        false,
        false,
        false,
        IndexOptions::None,
        dv_type,
        DocValuesSkipIndexType::None,
        -1,
        HashMap::new(),
        0,
        0,
        0,
        0,
        VectorEncoding::FLOAT32(4),
        VectorSimilarityFunction::Euclidean,
        is_soft_deletes_field,
        is_parent_field,
      )?))
    } else {
      Ok(None)
    }
  }

  pub fn get_field_names(&self) -> impl ExactSizeIterator<Item = &str> {
    self.field_properties.keys().map(Box::as_ref)
  }

  pub fn clear(&mut self) {
    self.assigned_beyond_prefix.clear();
    self.field_properties.clear();
    self.wide_point_dimensions.clear();
    self.assigned_prefix_end = -1;
  }
}
/// Builds segment field metadata using the shared field-number registry.
pub struct Builder {
  by_name: HashMap<Box<str>, Arc<FieldInfo>>,
  global_field_numbers: FieldNumbersLock,
  finished: AtomicBool,
}
impl Builder {
  pub(crate) fn new(global_field_numbers: FieldNumbersLock) -> Self {
    Self {
      by_name: HashMap::new(),
      global_field_numbers,
      finished: AtomicBool::new(false),
    }
  }

  pub fn is_soft_deletes_field_name(&self, field_name: &str) -> bool {
    match self
      .global_field_numbers
      .lock()
      .soft_deletes_field_name
      .as_ref()
    {
      Some(name) => *field_name == *name,
      None => false,
    }
  }

  pub fn is_parent_field_name(&self, field_name: &str) -> bool {
    match self.global_field_numbers.lock().parent_field_name {
      Some(ref name) => *field_name == *name,
      _ => false,
    }
  }

  /// Adds a new field with update generation `-1` or merges metadata into an existing
  /// compatible definition without replacing its generation.
  pub fn add<F>(&mut self, fi: F) -> Result<Arc<FieldInfo>>
  where
    F: Borrow<FieldInfo>,
  {
    self.add_with_dv_gen(fi, -1)
  }

  pub fn add_with_dv_gen<F>(&mut self, fi: F, dv_gen: i64) -> Result<Arc<FieldInfo>>
  where
    F: Borrow<FieldInfo>,
  {
    let fi = fi.borrow();
    if let Some(cur_fi) = self.add_existing(fi)? {
      return Ok(cur_fi);
    }

    self.assert_not_finished()?;

    let field_number = self.global_field_numbers.lock().add_or_get(fi)?;
    let attributes = fi.attributes();
    let fi_new = Arc::new(FieldInfo::new(
      fi.name.clone(),
      field_number,
      fi.has_term_vectors(),
      fi.omits_norms(),
      fi.has_payloads(),
      // Copy the schema but use the assigned field number and requested update generation.
      *fi.get_index_options(),
      *fi.get_doc_values_type(),
      *fi.doc_values_skip_index_type(),
      dv_gen,
      attributes,
      fi.get_point_dimension_count(),
      fi.get_point_index_dimension_count(),
      fi.get_point_num_bytes(),
      fi.get_vector_dimension(),
      *fi.get_vector_encoding(),
      *fi.get_vector_similarity_function(),
      fi.is_soft_deletes_field(),
      fi.is_parent_field(),
    )?);
    self
      .by_name
      .insert(fi_new.name.as_str().into(), fi_new.clone());
    Ok(fi_new)
  }

  pub(crate) fn add_owned(&mut self, mut fi: FieldInfo) -> Result<Arc<FieldInfo>> {
    if let Some(cur_fi) = self.add_existing(&fi)? {
      return Ok(cur_fi);
    }
    self.assert_not_finished()?;
    // This segment has no entry yet. Get the global number before installing the local field.
    let field_number = self.global_field_numbers.lock().add_or_get(&fi)?;
    fi.number = field_number;
    fi.set_doc_values_gen(-1)?;
    let fi = Arc::new(fi);
    self.by_name.insert(fi.name.as_str().into(), fi.clone());
    Ok(fi)
  }

  fn add_existing(&self, fi: &FieldInfo) -> Result<Option<Arc<FieldInfo>>> {
    if let Some(cur_fi) = self.by_name.get(fi.name.as_str()) {
      cur_fi.verify_same_schema(fi)?;

      let attributes = fi.attributes();
      let unchanged = attributes.is_empty() || {
        let current = cur_fi.attributes();
        Arc::ptr_eq(&attributes, &current)
          || attributes.iter().all(|(k, v)| current.get(k) == Some(v))
      };
      if !unchanged {
        for (k, v) in attributes.iter() {
          cur_fi.put_borrowed_attribute(k, v);
        }
      }
      if fi.has_payloads() {
        cur_fi.set_store_payloads()?;
      }
      return Ok(Some(cur_fi.clone()));
    }
    Ok(None)
  }
  /// Looks up a field by name and shares its current definition, or returns `None`.
  pub fn field_info(&self, field_name: &str) -> Option<Arc<FieldInfo>> {
    self.by_name.get(field_name).cloned()
  }
  /// Reject adding a new field once the builder has been finished.
  fn assert_not_finished(&self) -> Result<()> {
    if self.finished.load(Relaxed) {
      return Err(LuceneError::illegal_state(
        "FieldInfos.Builder was already finished; cannot add new fields",
      ));
    }
    Ok(())
  }
  pub fn finish(&self) -> Result<FieldInfos> {
    self.finished.store(true, Relaxed);
    FieldInfos::new(self.by_name.values().cloned().collect())
  }

  pub(crate) fn finish_owned(mut self) -> Result<FieldInfos> {
    self.finish_and_take_names()
  }

  pub(crate) fn finish_and_take_names(&mut self) -> Result<FieldInfos> {
    self.finished.store(true, Relaxed);
    let names = std::mem::take(&mut self.by_name);
    let infos = names.values().cloned().collect();
    FieldInfos::from_infos(infos, Some(names))
  }
}
