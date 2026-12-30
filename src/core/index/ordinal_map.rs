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
use crate::core::index::index_reader::CacheKey;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::sorted_set_doc_values::SortedSetDocValues;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::index::terms_enum_index::{TermState, TermsEnumIndex};
use crate::core::util::accountable::Accountable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::in_place_merge_sorter::InPlaceMergeSorter;
use crate::core::util::long_values::{Identity, LongValues, LongValuesEnum2, Zeroes};
use crate::core::util::packed::mutable_packed64_enum::MutablePacked64Enum;
use crate::core::util::packed::packed_long_values::{
  Builder, PackedLongValues, PackedLongValuesIterator,
};
use crate::core::util::packed::{Mutable, PackedInts, Reader};
use crate::core::util::priority_queue::{Compare, PriorityQueue};
use crate::core::util::ram_usage_estimator::{size_of_slice, size_of_vec};
use crate::core::util::{Sorter, ToInt};
use std::mem;
use std::sync::Arc;

type NonIdentitySegmentToGlobalOrds = LongValuesEnum2<LongValuesImpl, LongValuesImpl1>;

// None is the stateless identity mapping. The data-bearing mappings retain
// their independent shared owner, while each directory entry remains one handle.
#[derive(Clone)]
pub(crate) struct SegmentToGlobalOrds(Option<Arc<NonIdentitySegmentToGlobalOrds>>);

const _: [(); mem::size_of::<Arc<NonIdentitySegmentToGlobalOrds>>()] =
  [(); mem::size_of::<SegmentToGlobalOrds>()];

impl LongValues for SegmentToGlobalOrds {
  fn get(&self, index: usize) -> Result<i64> {
    match self.0.as_ref() {
      None => Ok(index as i64),
      Some(values) => values.get(index),
    }
  }
}

impl SegmentToGlobalOrds {
  pub(crate) fn append_ords<S: SortedSetDocValues>(
    &self,
    values: &mut S,
    ords: &mut Vec<i64>,
    count: usize,
  ) -> Result<()> {
    match self.0.as_deref() {
      None => Self::append_mapped_ords(values, &Identity, ords, count),
      Some(LongValuesEnum2::A(map)) => Self::append_mapped_ords(values, map, ords, count),
      Some(LongValuesEnum2::B(map)) => Self::append_mapped_ords(values, map, ords, count),
    }
  }

  fn append_mapped_ords<S: SortedSetDocValues, V: LongValues>(
    values: &mut S,
    map: &V,
    ords: &mut Vec<i64>,
    count: usize,
  ) -> Result<()> {
    for _ in 0..count {
      let sub_ord = values.next_ord()?;
      ords.push(map.get(sub_ord as usize)?);
    }
    Ok(())
  }
}

impl OrdinalMap {
  /// Create an ordinal map that uses the number of unique values of each
  /// [`SortedDocValues`] instance as a weight.
  ///
  /// See [`OrdinalMap::build`].
  pub fn build_from_sorted<DV>(
    owner: Option<CacheKey>,
    values: &mut [DV],
    acceptable_overhead_ratio: f32,
  ) -> Result<Self>
  where
    DV: SortedDocValues,
  {
    let len = values.len();
    let mut subs = Vec::with_capacity(len);
    let mut weights = smallvec::SmallVec::<i64, 4>::with_capacity(len);

    for dv in values.iter_mut() {
      let count = dv.get_value_count()? as i64;
      subs.push(dv.terms_enum()?);
      weights.push(count);
    }

    OrdinalMap::build(owner, subs, &weights, acceptable_overhead_ratio)
  }
  /// Create an ordinal map that uses the number of unique values of each
  /// [`SortedSetDocValues`] instance as a weight.
  ///
  /// See [`OrdinalMap::build`].
  pub fn build_from_sorted_set<DV>(
    owner: Option<CacheKey>,
    values: &mut [DV],
    acceptable_overhead_ratio: f32,
  ) -> Result<Self>
  where
    DV: SortedSetDocValues,
  {
    let len = values.len();
    let mut subs = Vec::with_capacity(len);
    let mut weights = smallvec::SmallVec::<i64, 4>::with_capacity(len);

    for dv in values.iter_mut() {
      let count = dv.get_value_count()?;
      subs.push(dv.terms_enum()?);
      weights.push(count);
    }

    OrdinalMap::build(owner, subs, &weights, acceptable_overhead_ratio)
  }

  /// Merges the sorted `subs` into one ordinal space with lookups in both directions.
  /// Each iterator must support [`TermsEnum::ord`], but filtered iterators can leave gaps.
  /// Supply one weight per iterator, ideally proportional to the number of distinct
  /// terms it contributes. `owner` is an optional reader cache key. The overhead ratio
  /// controls the trade-off between compact and faster per-segment mappings.
  ///
  /// # Errors
  /// Returns an error for mismatched input and weight counts or if term iteration
  /// or packed storage construction fails.
  pub fn build<TE>(
    owner: Option<CacheKey>,
    subs: Vec<TE>,
    weights: &[i64],
    acceptable_overhead_ratio: f32,
  ) -> Result<Self>
  where
    TE: TermsEnum,
  {
    if subs.len() != weights.len() {
      return Err(LuceneError::illegal_argument(
        "subs and weights must have the same length",
      ));
    }
    // Order segments by weight to reduce the space needed for ordinal deltas.
    let segment_map = SegmentMap::new(weights)?;
    OrdinalMap::new(owner, subs, segment_map, acceptable_overhead_ratio)
  }
}

// TODO: Consider a builder that takes per-segment terms and uses their sizes as weights.
// Investigate more compact encodings for the ordinal tables.
/// Maps per-segment ordinals to/from global ordinal space, using a
/// compact packed-ints representation.
///
/// **NOTE**: this is a costly operation, as it must merge sort all
/// terms, and may require non-trivial RAM once done. It's better to
/// operate in segment-private ordinal space instead when possible.
///
/// This API is intended for internal use.
pub struct OrdinalMap {
  /// Cache key of the reader that owns this map, if supplied.
  pub owner: Option<CacheKey>,
  /// Number of distinct terms across all segments.
  value_count: i64,
  /// For each global ordinal, its difference from the local ordinal in
  /// the first segment containing the term, in descending weight order.
  pub(crate) global_ord_deltas: LongValuesEnum2<PackedLongValues, Zeroes>,
  /// Index of that first segment for each global ordinal.
  pub(crate) first_segments: LongValuesEnum2<PackedLongValues, Zeroes>,
  /// Maps local ordinals to global ordinals for each segment.
  segment_to_global_ords: Box<[SegmentToGlobalOrds]>,
  /// Translates between the original segment order and descending weight order.
  segment_map: SegmentMap,
  /// Estimated memory usage in bytes.
  ram_bytes_used: i64,
}
impl OrdinalMap {
  /// Builds both directions of the ordinal map from one sorted term iterator
  /// per segment. For example, if one segment contains `bar, foo` and the
  /// next contains `cat, dog`, the global order is `bar, cat, dog, foo`.
  /// The local ordinals in each segment are 0 and 1. Adding the deltas
  /// `[0, 2]` and `[1, 1]` respectively gives the corresponding global ordinals.
  ///
  /// 1. Visit `subs` in descending weight order using `segment_map`. Advance
  ///    each iterator once and queue the indices of nonempty iterators.
  ///    The priority queue orders these indices by the current term.
  /// 2. Save the least term. For every iterator on that term, record
  ///    `global_ord - segment_ord` at the local ordinal, filling any gaps
  ///    left by a filtered iterator. Advance the iterator and restore the
  ///    heap order, removing exhausted iterators. Increment the global
  ///    ordinal only after consuming the term in every segment.
  /// 3. For the reverse lookup, retain the lowest segment index in weight
  ///    order that supplied each term and its delta. Subtracting this delta
  ///    recovers the local ordinal. A large first segment often lets both
  ///    tables use very few bits.
  /// 4. Omit the delta table for an identity mapping. Otherwise compare
  ///    plain packed storage with monotonic compression, accounting for
  ///    `acceptable_overhead_ratio` and the packed array size limit.
  ///
  /// `owner` identifies the reader for caching. Errors from the term
  /// iterators and the packed storage builders propagate to the caller.
  fn new<TE>(
    owner: Option<CacheKey>,
    subs: Vec<TE>,
    segment_map: SegmentMap,
    acceptable_overhead_ratio: f32,
  ) -> Result<Self>
  where
    TE: TermsEnum,
  {
    // Merge the sorted term streams to assign global ordinals. Keep the reverse lookup
    // tables compact regardless of the overhead budget for the per-segment mappings.
    let mut global_ord_deltas =
      PackedLongValues::monotonic_long_values_builder_default(PackedInts::COMPACT)?;

    let mut first_segments =
      PackedLongValues::packed_long_values_builder_default(PackedInts::COMPACT)?;

    let mut first_segment_bits: i64 = 0;

    let sub_len = subs.len();
    let mut ord_deltas: Vec<Builder> = Vec::with_capacity(sub_len);
    for _ in 0..sub_len {
      ord_deltas.push(PackedLongValues::monotonic_long_values_builder_default(
        acceptable_overhead_ratio,
      )?);
    }

    let mut counters: smallvec::SmallVec<i64, 8> =
      smallvec::SmallVec::from_iter(std::iter::repeat_n(0, sub_len * 2));
    let (ord_delta_bits, segment_ords) = counters.split_at_mut(sub_len);

    // Queue only nonempty iterators, referring to their entries by index.
    let mut terms_enum_indices = Vec::with_capacity(sub_len);
    let mut subs_with_holes: Vec<_> = subs.into_iter().map(Some).collect();
    for i in 0..sub_len {
      let mapped = segment_map.new_to_old(i);
      let mut sub = TermsEnumIndex::new(subs_with_holes[mapped].take(), i);
      if sub.next()?.is_some() {
        terms_enum_indices.push(sub);
      }
    }
    let len = terms_enum_indices.len();
    // Merge the per-segment term streams in lexicographic order.
    let cmp = TermsEnumPriorityQueueCmp::new(terms_enum_indices);
    let queue_size = if sub_len < i32::MAX as usize {
      len
    } else {
      sub_len
    };
    let mut queue = PriorityQueue::new(queue_size, cmp)?;
    for i in 0..len {
      queue.add(i)?;
    }

    let mut top_state = TermState::new();
    let mut global_ord: i64 = 0;
    let mut ord_delta_bits_has_value = false;
    let mut top_idx;
    while queue.size() != 0 {
      top_idx = *queue
        .top()
        .ok_or_else(|| LuceneError::illegal_state("ordinal merge queue is empty"))?;
      // This cursor advances before the queue compares its term again. Give
      // it the previous snapshot buffer to use for its next term.
      top_state.swap_with(&mut queue.compare.terms_enum_indices[top_idx])?;

      let mut first_segment_index = i32::MAX;
      let mut global_ord_delta = i64::MAX;
      // Assign this global ordinal to every segment currently on the same term.
      loop {
        let top = &mut queue.compare.terms_enum_indices[top_idx];
        let segment_ord = top
          .terms_enum
          .as_ref()
          .ok_or_else(|| LuceneError::illegal_state("segment terms enum is missing"))?
          .ord()?;
        let delta = global_ord - segment_ord;
        let segment_index = top.sub_index;
        // Keep the lowest index in weight order. When a large segment supplies most
        // terms, many reverse lookups can use segment zero and a small delta.
        if (segment_index as i32) < first_segment_index {
          first_segment_index = segment_index as i32;
          global_ord_delta = delta;
        }
        ord_delta_bits[segment_index] |= delta;
        ord_delta_bits_has_value = true;
        // Index the delta table by local ordinal. Filtered iterators may skip ordinals,
        // so repeat the current delta through the gap, including this ordinal itself.
        debug_assert!(segment_ords[segment_index] <= segment_ord);

        loop {
          ord_deltas[segment_index].add(delta)?;
          segment_ords[segment_index] += 1;
          if segment_ords[segment_index] > segment_ord {
            break;
          }
        }

        if top.next()?.is_none() {
          queue.pop()?;
          if queue.size() == 0 {
            break;
          }
          top_idx = *queue
            .top()
            .ok_or_else(|| LuceneError::illegal_state("ordinal merge queue is empty"))?;
        } else {
          top_idx = *queue.update_top()?;
        }
        if !queue.compare.terms_enum_indices[top_idx].term_equals(&top_state)? {
          break;
        }
      }

      first_segments.add(first_segment_index as i64)?;
      first_segment_bits |= first_segment_index as i64;
      global_ord_deltas.add(global_ord_delta)?;
      global_ord += 1;
    }
    let mut ram_bytes_used = segment_map.ram_bytes_used()?;
    let value_count = global_ord;

    // Use implicit zeroes only for a nonempty union where the heaviest segment
    // supplies every term and its local ordinals already equal the global ordinals.
    let (first_segments_lv, global_ord_deltas_lv) =
      if ord_delta_bits_has_value && ord_delta_bits[0] == 0 && first_segment_bits == 0 {
        (LongValuesEnum2::B(Zeroes {}), LongValuesEnum2::B(Zeroes {}))
      } else {
        let packed_first_segments = first_segments.build()?;
        let packed_global_ord_deltas = global_ord_deltas.build()?;
        ram_bytes_used +=
          packed_first_segments.ram_bytes_used()? + packed_global_ord_deltas.ram_bytes_used()?;
        (
          LongValuesEnum2::A(packed_first_segments),
          LongValuesEnum2::A(packed_global_ord_deltas),
        )
      };

    // Choose a representation for each local-to-global lookup independently.
    let mut segment_to_global_ords = Vec::with_capacity(sub_len);
    ram_bytes_used += size_of_vec(&segment_to_global_ords);
    for (i, mut builder) in ord_deltas.into_iter().enumerate() {
      if ord_delta_bits[i] == 0 {
        // Every observed delta is zero. The local ordinal is already global.
        segment_to_global_ords.push(SegmentToGlobalOrds(None));
      } else {
        let deltas = builder.build()?;
        let bits_required = if ord_delta_bits[i] < 0 {
          64
        } else {
          PackedInts::bits_required(ord_delta_bits[i])?
        };

        let monotonic_bits = deltas.ram_bytes_used()? * 8;
        let packed_bits = bits_required as i64 * deltas.size();

        if deltas.size() <= i32::MAX as i64
          && (packed_bits as f32) <= (monotonic_bits as f32) * (1.0 + acceptable_overhead_ratio)
        {
          // A fixed-width table fits the entry limit and the allowed overhead relative
          // to monotonic storage. Prefer it for direct lookup.
          let size = deltas.size() as usize;
          let mut new_deltas =
            PackedInts::get_mutable(size, bits_required, acceptable_overhead_ratio)?;

          let mut it = PackedLongValuesIterator::new(deltas)?;
          for ord in 0..size {
            let v = it.next_value()?;
            new_deltas.set(ord, v)?;
          }
          debug_assert!(!it.has_next());
          let new_deltas_ram_bytes_used = new_deltas.ram_bytes_used()?;
          let global_ords = Arc::new(LongValuesEnum2::A(LongValuesImpl::new(new_deltas)));
          ram_bytes_used += new_deltas_ram_bytes_used;
          ram_bytes_used += mem::size_of_val(global_ords.as_ref()) as i64;
          segment_to_global_ords.push(SegmentToGlobalOrds(Some(global_ords)));
        } else {
          let deltas_ram_bytes_used = deltas.ram_bytes_used()?;
          let global_ords = Arc::new(LongValuesEnum2::B(LongValuesImpl1::new(deltas)));
          ram_bytes_used += deltas_ram_bytes_used;
          ram_bytes_used += mem::size_of_val(global_ords.as_ref()) as i64;
          segment_to_global_ords.push(SegmentToGlobalOrds(Some(global_ords)));
        }
      }
    }
    Ok(OrdinalMap {
      owner,
      value_count,
      global_ord_deltas: global_ord_deltas_lv,
      first_segments: first_segments_lv,
      segment_map,
      ram_bytes_used,
      segment_to_global_ords: segment_to_global_ords.into_boxed_slice(),
    })
  }
  /// Borrows the local-to-global mapping for a segment in the original input order.
  pub(crate) fn get_global_ords(&self, segment_index: usize) -> &SegmentToGlobalOrds {
    let mapped = self.segment_map.old_to_new(segment_index) as usize;
    &self.segment_to_global_ords[mapped]
  }

  /// Recovers the local ordinal by subtracting the stored delta. Use
  /// [`Self::get_first_segment_number`] to identify the corresponding input segment.
  pub fn get_first_segment_ord(&self, global_ord: usize) -> Result<i64> {
    Ok(global_ord as i64 - self.global_ord_deltas.get(global_ord)?)
  }

  /// Returns the original input index of the first segment in descending weight
  /// order that contains this global term.
  pub fn get_first_segment_number(&self, global_ord: usize) -> Result<usize> {
    let idx = self.first_segments.get(global_ord)? as usize;
    Ok(self.segment_map.new_to_old(idx))
  }

  /// Returns the total number of unique terms in global ord space.
  pub fn get_value_count(&self) -> i64 {
    self.value_count
  }
}
impl Accountable for OrdinalMap {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(self.ram_bytes_used)
  }

  fn get_child_resources(&self) -> Vec<&dyn Accountable> {
    // TODO: Include the ordinal tables in the resource breakdown when their storage can be
    // reported separately.
    vec![&self.segment_map]
  }
}

pub(crate) struct LongValuesImpl {
  new_deltas: MutablePacked64Enum,
}
impl LongValuesImpl {
  fn new(new_deltas: MutablePacked64Enum) -> Self {
    Self { new_deltas }
  }
}
impl LongValues for LongValuesImpl {
  fn get(&self, index: usize) -> Result<i64> {
    Ok(index as i64 + self.new_deltas.get(index))
  }
}

pub(crate) struct LongValuesImpl1 {
  deltas: PackedLongValues,
}
impl LongValuesImpl1 {
  fn new(deltas: PackedLongValues) -> Self {
    Self { deltas }
  }
}
impl LongValues for LongValuesImpl1 {
  fn get(&self, index: usize) -> Result<i64> {
    Ok(index as i64 + self.deltas.get(index)?)
  }
}

struct TermsEnumPriorityQueueCmp<TE> {
  terms_enum_indices: Vec<TermsEnumIndex<TE>>,
}
impl<TE> TermsEnumPriorityQueueCmp<TE>
where
  TE: TermsEnum,
{
  fn new(terms_enum_indices: Vec<TermsEnumIndex<TE>>) -> Self {
    Self { terms_enum_indices }
  }
}
impl<TE> Compare<usize> for TermsEnumPriorityQueueCmp<TE>
where
  TE: TermsEnum,
{
  fn less_than(&self, a: &usize, b: &usize) -> Result<bool> {
    Ok(self.terms_enum_indices[*a].compare_term_to(&self.terms_enum_indices[*b])? < 0)
  }
}

pub struct SegmentMap {
  // Contiguous forward and inverse segment permutations.
  ordinals: Box<[i32]>,
}

impl SegmentMap {
  pub fn new(weights: &[i64]) -> Result<Self> {
    let mut ordinals = map(weights)?;
    let (new_to_old, old_to_new) = ordinals.split_at_mut(weights.len());
    inverse(new_to_old, old_to_new);
    debug_assert!(
      new_to_old
        .iter()
        .enumerate()
        .all(|(new_ord, &old_ord)| { old_to_new[old_ord as usize] == new_ord as i32 })
    );

    Ok(Self {
      ordinals: ordinals.into_boxed_slice(),
    })
  }

  fn new_to_old(&self, segment: usize) -> usize {
    self.ordinals[segment] as usize
  }

  fn old_to_new(&self, segment: usize) -> i32 {
    self.ordinals[self.ordinals.len() / 2 + segment]
  }
}
impl Accountable for SegmentMap {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(size_of_slice(&self.ordinals))
  }
}

/// Fill the first half with original indices in descending weight order.
/// Reserve the second half for the inverse permutation.
fn map(weights: &[i64]) -> Result<Vec<i32>> {
  let ordinals = 0..weights.len() as i32;
  let len = ordinals.len();
  let mut new_to_old = Vec::with_capacity(len * 2);
  new_to_old.extend(ordinals);
  new_to_old.resize(len * 2, 0);
  let sub = InPlaceMergeSorterSorter::new(weights, &mut new_to_old[..len]);
  let mut sorter = InPlaceMergeSorter::new(sub);
  sorter.sort(0, weights.len())?;
  Ok(new_to_old)
}
/// Map each original segment index back to its position in weight order.
fn inverse(map: &[i32], inverse: &mut [i32]) {
  for (new_ord, &old_ord) in map.iter().enumerate() {
    inverse[old_ord as usize] = new_ord as i32;
  }
}
struct InPlaceMergeSorterSorter<'a> {
  weights: &'a [i64],
  new_to_old: &'a mut [i32],
}
impl<'a> InPlaceMergeSorterSorter<'a> {
  pub fn new(weights: &'a [i64], new_to_old: &'a mut [i32]) -> Self {
    InPlaceMergeSorterSorter {
      weights,
      new_to_old,
    }
  }
}
impl<'a> Sorter for InPlaceMergeSorterSorter<'a> {
  fn compare(&mut self, i: usize, j: usize) -> Result<i32> {
    // Compare in reverse order to assign the heaviest segments the lowest indices.
    let wi = self.weights[self.new_to_old[i] as usize];
    let wj = self.weights[self.new_to_old[j] as usize];
    Ok(wj.cmp(&wi).to_int())
  }

  fn swap(&mut self, i: usize, j: usize) -> Result<()> {
    self.new_to_old.swap(i, j);

    Ok(())
  }
}
