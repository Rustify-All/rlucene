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
use std::fmt::{Display, Formatter};

use std::sync::{Arc, LazyLock, OnceLock};

use crate::core::codecs::doc_values_format::DocValuesFormat;
use crate::core::codecs::lucene90_doc_values_consumer::Lucene90DocValuesConsumer;
use crate::core::codecs::lucene90_doc_values_producer::Lucene90DocValuesProducer;
use crate::core::index::index_reader::Identity;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::segment_read_state::SegmentReadState;
use crate::core::index::segment_write_state::SegmentWriteState;
use crate::core::store::directory::Directory;
use crate::core::store::{IndexInput, IndexOutput};
use crate::core::util::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Lucene 9.0 doc values format. The `.dvd` file holds data and the `.dvm`
/// file describes each field's encoding and the locations of its streams.
/// Each file has its own header and checksum footer.
///
/// # Documents with values
///
/// Values are stored consecutively for the documents that have them.
/// For document IDs `{1, 5, 6, 11}`, document 6 has zero-based index 2.
/// The document-set offset in the metadata is `-2` for an empty field
/// and `-1` when every document has a value. In the latter case the
/// index is simply the document ID. Neither case needs a stored set.
///
/// Other fields use [`IndexedDISI`](super::indexed_disi::IndexedDISI).
/// The upper 16 bits of a document ID identify a range of 65,536 IDs.
/// Empty ranges have no block. Each nonempty block uses one of three forms.
///
/// * **Sparse** stores up to 4,095 low 16-bit IDs in ascending order.
/// * **Dense** stores 4,096 through 65,535 IDs in a bitmap. With the
///   default rank power, 128 two-byte counts precede the bitmap. Each
///   counts the bits set before an interval of 512 IDs. When advancing by
///   at least eight 64-bit words, the reader can resume at the target
///   interval's rank. Shorter advances count bits as they read the words.
///   Trailing zeros locate the next set bit.
/// * **All** needs just the header. Every ID in the range has a value.
///   Grouping documents with values through index sorting can make
///   complete ranges more common.
///
/// An optional jump table follows the sentinel block. Each entry stores a
/// 32-bit count of preceding documents and a 32-bit relative byte offset.
/// For jumps of at least two logical blocks the reader can use this table
/// instead of following consecutive block headers.
///
/// # Numeric values
///
/// The writer estimates the cost of the following layouts. The set of
/// documents with values is recorded separately, even for constant values.
///
/// * A constant needs zero packed bits. The metadata holds the value itself.
/// * For at most 256 distinct numbers, a sorted lookup table is used when
///   packing table indices requires fewer bits than packing the scaled range.
/// * Otherwise a [`DirectWriter`](crate::core::util::packed::direct_writer::DirectWriter)
///   packs differences from a base. A common divisor of the differences
///   allows the writer to pack smaller quotients. The reader multiplies by
///   that divisor and adds the base. A positive base can be dropped if the
///   divisor is one and doing so costs no additional bits.
/// * If the estimated bit count using local ranges is at most 90% of the
///   field-wide estimate, the writer can use blocks of 16,384 values.
///   Each block records its width and minimum. Nonconstant blocks also
///   record the length of their packed data. An appended table of 64-bit
///   file offsets lets the reader jump to a block directly.
///
/// Monotonically increasing addresses use a separate encoding that packs
/// deviations from a predicted progression. These addresses delimit
/// variable-length binary values, multivalued lists and dictionary blocks.
///
/// # Binary values
///
/// The writer concatenates the bytes in document order. For a fixed length,
/// multiply the document's index among documents with values by the length.
/// For variable lengths, the address stream starts at zero and includes
/// each end address. Adjacent entries delimit one value.
///
/// # Sorted and sorted-set values
///
/// Sorted values pair one ordinal per document with a dictionary of
/// distinct terms. A sorted set with at most one value per document uses
/// the same layout. Otherwise the writer concatenates each document's
/// sorted ordinals and records the cumulative counts as addresses.
/// Ordinals can be packed directly without a numeric lookup table.
///
/// The dictionary groups up to 64 terms per block. The first term is
/// written in full and serves as the LZ4 dictionary for the remaining
/// entries. Each later term shares a prefix with its predecessor. A byte
/// encodes the prefix length and suffix length minus one in two nibbles,
/// with VInt extensions for larger lengths, followed by the suffix bytes.
/// A reverse index samples every 1,024th term using just enough bytes to
/// distinguish it from the preceding term. The first key is empty.
///
/// # Sorted numeric values
///
/// The numeric stream concatenates the values in document order. When
/// every document with values has exactly one, the reader can wrap the
/// single-valued numeric cursor. Otherwise a monotonic address stream
/// stores the initial zero and the cumulative value count after each
/// document with values.
///
/// # Optional skip index
///
/// Each base interval summarizes documents with values. The target size
/// defaults to 4,096 documents. A contiguous run of one repeated value can
/// extend past that size. Eight complete intervals form a higher level,
/// up to four levels in all. A single level-count byte introduces the
/// summaries at an interval boundary, highest level first. Each summary
/// stores maximum and minimum document IDs, maximum and minimum values,
/// and the document count. The reader can skip an entire range as soon
/// as its maximum document ID is below the target.
pub struct Lucene90DocValuesFormat {
  skip_index_interval_size: i32,
  name: &'static str,
  identity: Identity,
}
impl Lucene90DocValuesFormat {
  pub const DATA_CODEC: &'static str = "Lucene90DocValuesData";
  pub const DATA_EXTENSION: &'static str = "dvd";
  pub const META_CODEC: &'static str = "Lucene90DocValuesMetadata";
  pub const META_EXTENSION: &'static str = "dvm";

  pub const VERSION_START: i32 = 0;
  pub const VERSION_CURRENT: i32 = Self::VERSION_START;

  /// Field type tag for numeric doc values in the metadata stream.
  pub const NUMERIC: u8 = 0;
  pub const BINARY: u8 = 1;
  pub const SORTED: u8 = 2;
  pub const SORTED_SET: u8 = 3;
  pub const SORTED_NUMERIC: u8 = 4;

  pub const DIRECT_MONOTONIC_BLOCK_SHIFT: i32 = 16;

  pub const NUMERIC_BLOCK_SHIFT: i32 = 14;
  pub const NUMERIC_BLOCK_SIZE: i32 = 1 << Self::NUMERIC_BLOCK_SHIFT;

  pub const TERMS_DICT_BLOCK_LZ4_SHIFT: i32 = 6;
  pub const TERMS_DICT_BLOCK_LZ4_SIZE: i32 = 1 << Self::TERMS_DICT_BLOCK_LZ4_SHIFT;
  pub const TERMS_DICT_BLOCK_LZ4_MASK: i32 = Self::TERMS_DICT_BLOCK_LZ4_SIZE - 1;

  pub const TERMS_DICT_REVERSE_INDEX_SHIFT: i32 = 10;
  pub const TERMS_DICT_REVERSE_INDEX_SIZE: i32 = 1 << Self::TERMS_DICT_REVERSE_INDEX_SHIFT;
  pub const TERMS_DICT_REVERSE_INDEX_MASK: i32 = Self::TERMS_DICT_REVERSE_INDEX_SIZE - 1;

  /// Default target number of documents with values in a base interval.
  pub const DEFAULT_SKIP_INDEX_INTERVAL_SIZE: i32 = 4096;

  /// Size of a base interval with one level. A level-count byte precedes
  /// two 32-bit document IDs, two 64-bit values and a 32-bit document count.
  /// Additional levels at the same boundary share the level-count byte.
  pub const SKIP_INDEX_INTERVAL_BYTES: i64 = 29;

  /// Each higher level groups `1 << 3` complete intervals of the preceding level.
  pub const SKIP_INDEX_LEVEL_SHIFT: usize = 3;

  /// Maximum number of levels. Four levels let one top-level summary cover
  /// 512 base intervals. The writer buffers up to that many base summaries
  /// before flushing, so adding levels increases memory use.
  pub const SKIP_INDEX_MAX_LEVEL: usize = 4;

  pub fn new() -> Result<Self> {
    Self::with_skip_index_interval_size(Self::DEFAULT_SKIP_INDEX_INTERVAL_SIZE)
  }
  pub fn with_skip_index_interval_size(skip_index_interval_size: i32) -> Result<Self> {
    if skip_index_interval_size < 2 {
      return Err(LuceneError::illegal_argument(format!(
        "skip_index_interval_size must be > 1, got [{skip_index_interval_size}]"
      )));
    }
    Ok(Self {
      skip_index_interval_size,
      name: "Lucene90",
      identity: Identity::new(),
    })
  }
}
impl Display for Lucene90DocValuesFormat {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "DocValuesFormat(name={})", self.name)
  }
}

impl HasIdentity for Lucene90DocValuesFormat {
  fn identity(&self) -> &Identity {
    &self.identity
  }
}

impl DocValuesFormat for Lucene90DocValuesFormat {
  fn get_name(&self) -> &str {
    self.name
  }

  type DocValuesConsumer<T: IndexOutput> = Lucene90DocValuesConsumer<T>;

  fn fields_consumer<D1, D2>(
    &self,
    state: &SegmentWriteState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::DocValuesConsumer<D1::IndexOutput>>
  where
    D1: Directory,
  {
    Lucene90DocValuesConsumer::new(
      state,
      self.skip_index_interval_size,
      Self::DATA_CODEC,
      Self::DATA_EXTENSION,
      Self::META_CODEC,
      Self::META_EXTENSION,
      segment_info,
    )
  }

  type DocValuesProducer<T: IndexInput> = Lucene90DocValuesProducer<T>;

  fn fields_producer<D1, D2>(
    &self,
    state: &SegmentReadState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::DocValuesProducer<D1::IndexInput>>
  where
    D1: Directory,
  {
    Lucene90DocValuesProducer::new(
      state,
      Self::DATA_CODEC,
      Self::DATA_EXTENSION,
      Self::META_CODEC,
      Self::META_EXTENSION,
      segment_info,
    )
  }

  fn for_name(name: &str) -> Result<Arc<Self>> {
    static FORMAT: OnceLock<Arc<Lucene90DocValuesFormat>> = OnceLock::new();

    match name {
      "Lucene90" => {
        if let Some(format) = FORMAT.get() {
          return Ok(Arc::clone(format));
        }
        let format = Arc::new(Self::new()?);
        let unpublished = FORMAT.set(format).err();
        let selected = FORMAT.get().map(Arc::clone).ok_or_else(|| {
          LuceneError::illegal_state("failed to initialize doc values format named \"Lucene90\"")
        });
        drop(unpublished);
        selected
      },
      _ => Err(LuceneError::illegal_argument(format!(
        "Could not load doc values format named \"{name}\""
      ))),
    }
  }
}
/// Bytes to skip after reading the level count and the selected level's
/// maximum document ID. Includes the remainder of that summary and all
/// lower-level data covered by the skipped range.
pub static SKIP_INDEX_JUMP_LENGTH_PER_LEVEL: LazyLock<
  [i64; Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL],
> = LazyLock::new(|| {
  let mut arr = [0i64; Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL];
  // Size of the interval minus read bytes (1 byte for level and 4 bytes for
  // maxDocID)
  arr[0] = Lucene90DocValuesFormat::SKIP_INDEX_INTERVAL_BYTES - 5;
  for level in 1..Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL {
    // Jump from previous level
    arr[level] = arr[level - 1];
    // Nodes added by new level
    arr[level] += (1i32 << (level * Lucene90DocValuesFormat::SKIP_INDEX_LEVEL_SHIFT)) as i64
      * Lucene90DocValuesFormat::SKIP_INDEX_INTERVAL_BYTES;
    // Summaries at the same boundary share a single level-count byte.
    arr[level] -= (1i32 << ((level - 1) * Lucene90DocValuesFormat::SKIP_INDEX_LEVEL_SHIFT)) as i64;
  }
  arr
});
