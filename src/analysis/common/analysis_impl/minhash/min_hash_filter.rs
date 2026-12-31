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
use smallvec::SmallVec;
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::sync::LazyLock;

const HASH_CACHE_SIZE: usize = 512;
static CACHED_INT_HASHES: LazyLock<[LongPair; HASH_CACHE_SIZE]> =
  LazyLock::new(|| std::array::from_fn(|i| murmurhash3_x64_128(&get_bytes(i as i32), 0)));

/// Number of variants of the base hash.
pub const DEFAULT_HASH_COUNT: i32 = 1;
/// Number of minimum hashes kept in each bucket.
pub const DEFAULT_HASH_SET_SIZE: i32 = 1;
/// Number of ranges in the hash space.
pub const DEFAULT_BUCKET_COUNT: i32 = 512;
/// Type of the generated tokens.
pub const MIN_HASH_TYPE: &str = "MIN_HASH";

/// Generates minimum-hash tokens, typically from five-word shingles. A vocabulary of 100,000
/// words allows 10²⁵ combinations of five words, far more than a 64-bit value can distinguish.
/// The filter uses 128-bit hashes.
///
/// For one bucket, one variant can retain the 100 lowest values, or 100 variants can each retain
/// one minimum. Buckets subdivide the hash space for each variant. A single variant uses all 128
/// bits. Multiple variants reserve 32 bits for the variant index and keep the upper 96 hash bits.
/// Use [`Self::hash_units`] for the exact bits because the text attribute replaces unpaired
/// surrogates.
pub struct MinHashFilter<T> {
  base: TokenFilterBase<T>,
  min_hash_sets: Vec<FixedSizeTreeSet>,
  config: MinHashConfig,
  requires_initialisation: bool,
  end_state: Option<State>,
  hash_position: usize,
  bucket_position: usize,
  bucket_size: u64,
  end_offset: i32,
  exhausted: bool,
  hash_units: [u16; 8],
}

pub(crate) fn get_bytes(i: i32) -> [u8; 4] {
  i.to_be_bytes()
}

#[derive(Debug, Clone, Copy)]
pub(super) struct MinHashConfig {
  hash_count: usize,
  bucket_count: usize,
  hash_set_size: usize,
  with_rotation: bool,
}
impl MinHashConfig {
  pub(super) fn new(
    hash_count: i32,
    bucket_count: i32,
    hash_set_size: i32,
    with_rotation: bool,
  ) -> Result<Self> {
    if hash_count <= 0 {
      return Err(LuceneError::illegal_argument(
        "hashCount must be greater than zero",
      ));
    }
    if bucket_count <= 0 {
      return Err(LuceneError::illegal_argument(
        "bucketCount must be greater than zero",
      ));
    }
    if hash_set_size <= 0 {
      return Err(LuceneError::illegal_argument(
        "hashSetSize must be greater than zero",
      ));
    }
    Ok(Self {
      hash_count: hash_count as usize,
      bucket_count: bucket_count as usize,
      hash_set_size: hash_set_size as usize,
      with_rotation,
    })
  }
}

impl<T: TokenStream> MinHashFilter<T> {
  /// Creates `hash_count` variants with `bucket_count` buckets each, retaining up to
  /// `hash_set_size` distinct minima per bucket. All three counts must be positive. With
  /// `with_rotation` enabled, an empty single-value bucket takes the next occupied bucket’s
  /// minimum, wrapping at the end.
  pub fn new(
    input: T,
    hash_count: i32,
    bucket_count: i32,
    hash_set_size: i32,
    with_rotation: bool,
  ) -> Result<Self> {
    Ok(Self::with_config(
      input,
      MinHashConfig::new(hash_count, bucket_count, hash_set_size, with_rotation)?,
    ))
  }
  pub(super) fn with_config(mut input: T, config: MinHashConfig) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::CharTerm,
        AttributeKey::Offset,
        AttributeKey::Type,
        AttributeKey::PositionIncrement,
        AttributeKey::PositionLength,
      ]);
    // Partition the unsigned high 32 bits. Rounding up keeps the largest value in range.
    let bucket_size = (1u64 << 32).div_ceil(config.bucket_count as u64);
    let min_hash_sets = (0..config.hash_count * config.bucket_count)
      .map(|_| FixedSizeTreeSet::new(config.hash_set_size))
      .collect();
    Self {
      base: TokenFilterBase::new(input),
      min_hash_sets,
      config,
      requires_initialisation: true,
      end_state: None,
      hash_position: 0,
      bucket_position: 0,
      bucket_size,
      end_offset: 0,
      exhausted: false,
      hash_units: [0; 8],
    }
  }

  /// Returns the exact eight UTF-16 units of the current hash after a successful increment.
  /// The text attribute uses U+FFFD for isolated surrogates, as Lucene does for indexed bytes.
  pub fn hash_units(&self) -> &[u16; 8] {
    &self.hash_units
  }

  fn do_rest(&mut self) {
    for bucket in &mut self.min_hash_sets {
      bucket.clear();
    }
    self.end_state = None;
    self.hash_position = 0;
    self.bucket_position = 0;
    self.requires_initialisation = true;
    self.exhausted = false;
  }
}

impl<T: TokenStream> TokenStream for MinHashFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    let mut position_increment = 0;
    let config = self.config;
    // The first call drains the input and collects the minima. Later calls resume at the current
    // variant and bucket until every retained value has been emitted.
    if self.requires_initialisation {
      self.requires_initialisation = false;
      let mut found = false;
      // Hash each input token once. All variants use the same UTF-16LE bytes.
      let mut bytes = SmallVec::<u8, 128>::new();
      let cached = &*CACHED_INT_HASHES;
      while self.base.input.increment_token()? {
        found = true;
        let att = self.base.get_attribute_source();
        bytes.clear();
        for &c in &att.buffer()?[..att.length()?] {
          for unit in c.encode_utf16(&mut [0; 2]) {
            bytes.extend(unit.to_le_bytes());
          }
        }
        let hash = murmurhash3_x64_128(&bytes, 0);
        for (i, buckets) in self
          .min_hash_sets
          .chunks_exact_mut(config.bucket_count)
          .enumerate()
        {
          // Derive each variant from the same token hash, then keep its minimum values within the
          // selected high-bit range.
          let rehashed = combine_ordered(hash, get_int_hash(cached, i));
          buckets[((rehashed.val2 >> 32) / self.bucket_size) as usize].add(rehashed);
        }
        self.end_offset = att.end_offset()?;
      }
      self.exhausted = true;
      self.base.input.end()?;
      // Preserve the end state of the underlying shingle filter.
      self.end_state = self.base.get_attribute_source().capture_state()?;
      if !found {
        return Ok(false);
      }
      position_increment = 1;
      if config.with_rotation && config.hash_set_size == 1 {
        for buckets in self.min_hash_sets.chunks_exact_mut(config.bucket_count) {
          // Consecutive empty buckets share the same next nonempty bucket, wrapping at the end.
          let mut next = 0;
          for index in 0..buckets.len() {
            if buckets[index].first.is_none() {
              next = next.max(index + 1);
              while buckets[next % buckets.len()].first.is_none() {
                next += 1;
              }
              buckets[index].first = buckets[next % buckets.len()].first;
            }
          }
        }
      }
    }
    let att = self.base.get_attribute_source_mut();
    att.clear_attributes()?;
    // Emit in variant and bucket order, smallest first within a bucket. Only the first output
    // advances the position. Every hash spans the stream through the last input token.
    while self.hash_position < config.hash_count {
      while self.bucket_position < config.bucket_count {
        let index = self.hash_position * config.bucket_count + self.bucket_position;
        if let Some(hash) = self.min_hash_sets[index].poll_first() {
          // With multiple hashes the position occupies the first 32 bits.
          let high = hash.val2;
          let low = hash.val1;
          let units = &mut self.hash_units;
          let mut start = 0;
          if config.hash_count > 1 {
            units[0] = (self.hash_position >> 16) as u16;
            units[1] = self.hash_position as u16;
            start = 2;
          }
          units[start] = (high >> 48) as u16;
          units[start + 1] = (high >> 32) as u16;
          units[start + 2] = (high >> 16) as u16;
          units[start + 3] = high as u16;
          units[start + 4] = (low >> 48) as u16;
          units[start + 5] = (low >> 32) as u16;
          if config.hash_count == 1 {
            units[6] = (low >> 16) as u16;
            units[7] = low as u16;
          }
          let buffer = att.resize_buffer(8)?;
          let mut length = 0;
          for value in char::decode_utf16(units.iter().copied()) {
            buffer[length] = value.unwrap_or(char::REPLACEMENT_CHARACTER);
            length += 1;
          }
          att.set_length(length)?;
          att.set_position_increment(position_increment)?;
          att.set_offset(0, self.end_offset)?;
          att.set_type(MIN_HASH_TYPE)?;
          att.set_position_length(1)?;
          return Ok(true);
        }
        self.bucket_position += 1;
      }
      self.bucket_position = 0;
      self.hash_position += 1;
    }
    Ok(false)
  }
  fn end(&mut self) -> Result<()> {
    if !self.exhausted {
      self.base.input.end()?;
    }
    self
      .base
      .get_attribute_source_mut()
      .restore_state(self.end_state.as_ref())
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.do_rest();
    Ok(())
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
}
impl<T: TokenStream> TokenFilter for MinHashFilter<T> {}
impl<T: TokenStream> Closeable for MinHashFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

fn get_int_hash(cached: &[LongPair; HASH_CACHE_SIZE], i: usize) -> LongPair {
  if i < HASH_CACHE_SIZE {
    cached[i]
  } else {
    murmurhash3_x64_128(&get_bytes(i as i32), 0)
  }
}

pub(crate) fn is_less_than_unsigned(n1: u64, n2: u64) -> bool {
  n1 < n2
}

pub(crate) struct FixedSizeTreeSet {
  capacity: usize,
  // The default single-value buckets need no tree nodes, even after rotation.
  first: Option<LongPair>,
  remaining: BTreeSet<LongPair>,
}
impl FixedSizeTreeSet {
  pub(crate) fn new(capacity: usize) -> Self {
    Self {
      capacity,
      first: None,
      remaining: BTreeSet::new(),
    }
  }
  pub(crate) fn len(&self) -> usize {
    usize::from(self.first.is_some()) + self.remaining.len()
  }
  fn clear(&mut self) {
    self.first = None;
    self.remaining.clear();
  }
  fn poll_first(&mut self) -> Option<LongPair> {
    let first = self.first.take()?;
    self.first = self.remaining.pop_first();
    Some(first)
  }
  pub(crate) fn last(&self) -> Option<&LongPair> {
    self.remaining.last().or(self.first.as_ref())
  }
  pub(crate) fn poll_last(&mut self) -> Option<LongPair> {
    self.remaining.pop_last().or_else(|| self.first.take())
  }
  pub(crate) fn add(&mut self, mut value: LongPair) -> bool {
    if self.capacity <= self.len() {
      if self.last().is_some_and(|last| value >= *last) {
        return false;
      }
      // Eviction precedes insertion even if the smaller value is already present.
      self.poll_last();
    }
    let Some(first) = &mut self.first else {
      self.first = Some(value);
      return true;
    };
    if value == *first {
      return false;
    }
    if value < *first {
      std::mem::swap(first, &mut value);
    }
    self.remaining.insert(value)
  }
}

fn combine_ordered(hash: LongPair, variant: LongPair) -> LongPair {
  LongPair {
    val1: hash.val1.wrapping_mul(37).wrapping_add(variant.val1),
    val2: hash.val2.wrapping_mul(37).wrapping_add(variant.val2),
  }
}

/// Unsigned high word first, then unsigned low word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LongPair {
  pub(crate) val1: u64,
  pub(crate) val2: u64,
}
impl Ord for LongPair {
  fn cmp(&self, other: &Self) -> Ordering {
    if is_less_than_unsigned(self.val2, other.val2) {
      Ordering::Less
    } else if self.val2 == other.val2 {
      self.val1.cmp(&other.val1)
    } else {
      Ordering::Greater
    }
  }
}
impl PartialOrd for LongPair {
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}

/// MurmurHash3 x64 128-bit with an unsigned 32-bit seed.
/// Hashes the input bytes with MurmurHash3 x64 and returns the two halves of the 128-bit result.
pub(crate) fn murmurhash3_x64_128(key: &[u8], seed: u32) -> LongPair {
  // Zero-extend the unsigned seed into both 64-bit accumulators.
  let mut h1 = u64::from(seed);
  let mut h2 = h1;
  const C1: u64 = 0x87c37b91114253d5;
  const C2: u64 = 0x4cf5ad432745937f;
  let mix1 = |k: u64| k.wrapping_mul(C1).rotate_left(31).wrapping_mul(C2);
  let mix2 = |k: u64| k.wrapping_mul(C2).rotate_left(33).wrapping_mul(C1);
  // Process complete 16-byte blocks as two little-endian words and retain the short suffix.
  let (blocks, tail) = key.as_chunks::<16>();
  for block in blocks {
    let (words, _) = block.as_chunks::<8>();
    h1 ^= mix1(u64::from_le_bytes(words[0]));
    h1 = h1
      .rotate_left(27)
      .wrapping_add(h2)
      .wrapping_mul(5)
      .wrapping_add(0x52dce729);
    h2 ^= mix2(u64::from_le_bytes(words[1]));
    h2 = h2
      .rotate_left(31)
      .wrapping_add(h1)
      .wrapping_mul(5)
      .wrapping_add(0x38495ab5);
  }
  // Zero padding assembles the remaining little-endian words without a separate case for each
  // tail length. Mix the second word only if the suffix extends beyond eight bytes.
  let mut padded = [0u8; 16];
  padded[..tail.len()].copy_from_slice(tail);
  let (words, _) = padded.as_chunks::<8>();
  if tail.len() > 8 {
    h2 ^= mix2(u64::from_le_bytes(words[1]));
  }
  if !tail.is_empty() {
    h1 ^= mix1(u64::from_le_bytes(words[0]));
  }
  // Fold in the original byte length, mix the two accumulators and combine them again.
  h1 ^= key.len() as u64;
  h2 ^= key.len() as u64;
  h1 = h1.wrapping_add(h2);
  h2 = h2.wrapping_add(h1);
  h1 = fmix64(h1);
  h2 = fmix64(h2);
  h1 = h1.wrapping_add(h2);
  h2 = h2.wrapping_add(h1);
  LongPair { val1: h1, val2: h2 }
}
fn fmix64(mut k: u64) -> u64 {
  k ^= k >> 33;
  k = k.wrapping_mul(0xff51afd7ed558ccd);
  k ^= k >> 33;
  k = k.wrapping_mul(0xc4ceb9fe1a85ec53);
  k ^ (k >> 33)
}
