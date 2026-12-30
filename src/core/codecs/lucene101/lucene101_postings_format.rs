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
use std::sync::{Arc, OnceLock};

use crate::core::codecs::block_term_state::{BlockTermState, TermStateEnum};
use crate::core::codecs::block_tree::lucene90_block_tree_terms_reader::Lucene90BlockTreeTermsReader;
use crate::core::codecs::block_tree::lucene90_block_tree_terms_writer::{
  DEFAULT_MAX_BLOCK_SIZE, DEFAULT_MIN_BLOCK_SIZE, Lucene90BlockTreeTermsWriter,
};
use crate::core::codecs::lucene101::for_util::ForUtil;
use crate::core::codecs::lucene101::lucene101_postings_reader::Lucene101PostingsReader;
use crate::core::codecs::lucene101::lucene101_postings_writer::Lucene101PostingsWriter;
use crate::core::codecs::postings_format::PostingsFormat;
use crate::core::codecs::push_postings_writer_base::PushPostingsWriterBase;
use crate::core::index::index_reader::Identity;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::segment_read_state::SegmentReadState;
use crate::core::index::segment_write_state::SegmentWriteState;
use crate::core::index::term_state::TermState;
use crate::core::store::directory::Directory;
use crate::core::store::{IndexInput, IndexOutput};
use crate::core::util::HasIdentity;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
/// Lucene 10.1 postings format. The term dictionary locates each term's
/// documents, frequencies and optional positions, offsets and payloads.
///
/// | File | Contents |
/// | --- | --- |
/// | `.tim` | Term blocks with statistics and postings metadata |
/// | `.tip` | Index into the term dictionary |
/// | `.tmd` | Dictionary metadata, including the postings header and block size |
/// | `.psm` | Limits for impact buffers and lengths of the postings files |
/// | `.doc` | Document gaps, optional frequencies and two levels of skip data |
/// | `.pos` | Position deltas and the interleaved tail of each term's occurrences |
/// | `.pay` | Payloads and offsets for full blocks of positions |
///
/// Each postings file has an index header and a checksum footer. The writer
/// creates `.pos` only for segments with positions and `.pay` only when there
/// are payloads or offsets. After writing the data footers it records in
/// `.psm` the maximum impact count and byte length for levels 0 and 1
/// (four 32-bit integers), then the lengths of `.doc`, `.pos` and `.pay`
/// as 64-bit integers, omitting absent files.
///
/// # Blocks
///
/// Full blocks contain 128 integers. Smaller blocks can reduce the variation
/// in bit widths, while larger blocks favor bulk I/O. This format uses 128
/// both for packing and as the first skip interval. Document gaps use a
/// width byte and fixed-width packed values, with width zero denoting all
/// ones. Frequencies, position deltas, payload lengths and both offset
/// arrays use patched blocks. These can encode a repeated value once and
/// store up to seven exceptions as index and patch byte pairs.
///
/// For 259 documents the first 256 form two full blocks and the last three
/// form a short tail. Positions are blocked independently by occurrence
/// count. In a full block the different kinds of data are packed separately.
/// In a short position tail they share one stream, which avoids a separate
/// payload seek for short lists.
///
/// # Term dictionary and index
///
/// [`Lucene90BlockTreeTermsWriter`] builds the dictionary and its index.
/// The postings writer supplies an index header followed by the block size
/// as a VInt in `.tmd`. For each term, the dictionary stores statistics
/// including document frequency and lets the postings writer encode the
/// following metadata in `.tim`, in order.
///
/// 1. A VLong with a low-bit tag. Normally the low bit is clear and the
///    remaining bits give the change in the `.doc` pointer. If the term
///    occurs in only one document, its ID follows as a VInt. A singleton
///    has no list in `.doc` and its frequency, when indexed, is the total
///    term frequency. For consecutive singletons with the same pointer,
///    the low bit is set and the remaining bits hold the zigzag-encoded
///    difference between their document IDs. No separate ID follows.
/// 2. With positions, the change in the `.pos` pointer as a VLong.
/// 3. With positions and either payloads or offsets, the change in the
///    `.pay` pointer as a VLong.
/// 4. For more than 128 positions, a VLong giving the byte offset from
///    this term's `.pos` start to the end of its packed position blocks.
///
/// File pointer changes are relative to the previous state, with zero
/// as the base for an absolute entry. The resulting [`IntBlockTermState`]
/// lets the reader open postings without seeking the dictionary again.
///
/// # Frequencies and skip data
///
/// Document IDs increase within a term. Subtract the previous ID, initially
/// `-1`, to get each gap. Full blocks store the packed gaps followed by
/// a patched frequency block unless the field indexes documents alone.
/// For [`IndexOptions::Docs`](crate::core::index::index_options::IndexOptions::Docs)
/// no frequencies or impacts are written.
///
/// A short tail has no skip header. Its document codes are written in groups
/// of four using group varints, then any remaining codes as individual
/// VInts. Without frequencies a code is just the gap. With frequencies it is
/// `gap << 1` with the low bit set for frequency one. All other frequencies
/// follow the complete sequence of codes as VInts, in document order.
/// For example, documents 7 and 11 have gaps 8 and 4. With frequencies
/// 1 and 3 the tail is `17, 8, 3`. Without frequencies it is `8, 4`.
///
/// Skip data precedes the blocks it describes. A reader can skip a block by
/// document ID, or use its competitive frequency and norm pairs to bound
/// the score. Sequential reads can skip the metadata by length.
///
/// * **Level 0** precedes each full 128-document block. A VLong gives the
///   skip byte count following it. Next come the increase in the last
///   document ID and the number of bytes following that pair through
///   the end of the block. Each starts with a 16-bit word whose low
///   15 bits hold the low bits of the value. A set high bit signals a
///   VLong containing the remaining bits. With frequencies, a VLong
///   impact byte count, the impacts and any position and payload pointers
///   precede the packed data.
/// * **Level 1** precedes each complete group of 32 full blocks (4,096
///   documents). A VInt gives the increase in the last document ID and a
///   VLong gives the remaining length through the end of the group. With
///   frequencies, two 16-bit lengths precede the impacts and optional
///   pointers. The first counts the remaining skip bytes, including the
///   second length, and the second counts only impact bytes. A partial
///   group retains its level 0 entries without a level 1 header.
///
/// Each level tracks its own previous last document ID, initially `-1`.
/// Impacts start from frequency and norm zero. For each competitive pair,
/// subtract the previous value and one from each component. The frequency
/// delta is shifted left one bit and written as a VInt. A set low bit
/// indicates a nonzero norm delta follows as a zigzag-encoded VLong.
/// A norm increment of one therefore needs no extra bytes.
///
/// When positions are indexed, a skip entry also contains the `.pos` pointer
/// delta as a VLong and the next position's index within its block as a byte.
/// With payloads or offsets this is followed by the `.pay` pointer delta as
/// a VLong and the number of payload bytes preceding that position in the
/// block as a VInt. Pointer deltas at each level start at the term's file
/// pointers and thereafter refer to the previous entry at that level.
///
/// # Positions
///
/// For each document the previous position and previous start offset begin
/// at zero. Positions 4 in one document and 5 and 9 in the next give deltas
/// `4, 5, 4`. For a term with `n` occurrences, `n / 128` full blocks of
/// position deltas go to `.pos` and the remaining `n % 128` occurrences
/// are written there one at a time. Full blocks keep their payloads and
/// offsets in `.pay` so a positions-only query can avoid reading them.
///
/// For fewer than 128 positions the tail starts at the term's first byte.
/// Exactly 128 positions form one packed block. For larger counts the
/// stored offset marks the boundary after the packed blocks, even if the
/// tail is empty. This boundary remains usable after a skip, which gives
/// the position within a block but not the total occurrences skipped.
///
/// Each tail occurrence stores the following, omitting disabled features.
///
/// 1. A position delta as a VInt. With payloads it is shifted left one bit.
///    A set low bit means a new payload length follows as a VInt. Otherwise
///    reuse the previous length. The payload bytes follow, with zero length
///    for a missing payload.
/// 2. For fields with offsets, the difference between consecutive start
///    offsets shifted left one bit as a VInt. A set low bit means a new
///    length (end minus start) follows as a VInt. Otherwise reuse the last
///    length. The first enabled length of each kind is always explicit.
///
/// # Payloads and offsets
///
/// For every full position block, `.pay` stores the enabled parts in the
/// same occurrence order. Payloads consist of a patched block of lengths,
/// the sum of those lengths as a VInt, and that many concatenated bytes.
/// Offsets follow as two patched blocks, first start deltas, then lengths.
/// The same in-block position selects the corresponding value in each
/// array, including entries for missing payloads.
pub struct Lucene101PostingsFormat {
  min_term_block_size: i32,
  max_term_block_size: i32,
  identity: Identity,
}

impl Lucene101PostingsFormat {
  /// Extension for the impact limits and postings file lengths.
  pub const META_EXTENSION: &'static str = "psm";
  /// Extension for document gaps, frequencies and skip data.
  pub const DOC_EXTENSION: &'static str = "doc";

  /// Extension for positions and any interleaved occurrence tails.
  pub const POS_EXTENSION: &'static str = "pos";

  /// Extension for payloads and offsets of full position blocks.
  pub const PAY_EXTENSION: &'static str = "pay";

  /// Number of integers in a full postings block.
  pub const BLOCK_SIZE: usize = ForUtil::BLOCK_SIZE;

  #[allow(dead_code)]
  pub const BLOCK_MASK: usize = Self::BLOCK_SIZE - 1;

  /// Number of full level 0 blocks covered by one level 1 skip entry.
  pub const LEVEL1_FACTOR: i32 = 32;

  /// Total number of docs covered by level 1 skip data: 32 * 128 = 4,096
  pub const LEVEL1_NUM_DOCS: i32 = Self::LEVEL1_FACTOR * Self::BLOCK_SIZE as i32;

  pub const LEVEL1_MASK: i32 = Self::LEVEL1_NUM_DOCS - 1;

  pub(crate) const TERMS_CODEC: &'static str = "Lucene90PostingsWriterTerms";
  pub(crate) const META_CODEC: &'static str = "Lucene101PostingsWriterMeta";
  pub(crate) const DOC_CODEC: &'static str = "Lucene101PostingsWriterDoc";
  pub(crate) const POS_CODEC: &'static str = "Lucene101PostingsWriterPos";
  pub(crate) const PAY_CODEC: &'static str = "Lucene101PostingsWriterPay";

  pub(crate) const VERSION_START: i32 = 0;
  pub(crate) const VERSION_CURRENT: i32 = Self::VERSION_START;

  pub fn new() -> Result<Self> {
    Self::with_iterm_num(DEFAULT_MIN_BLOCK_SIZE, DEFAULT_MAX_BLOCK_SIZE)
  }
  /// Sets the minimum and maximum number of entries in a term dictionary
  /// block. The minimum must be at least two and the maximum at least
  /// both the minimum and `2 * (min_items_in_block - 1)`. These settings
  /// leave the postings block size at [`Self::BLOCK_SIZE`].
  pub fn with_iterm_num(min_items_in_block: i32, max_items_in_block: i32) -> Result<Self> {
    Self::validate_settings(min_items_in_block, max_items_in_block)?;
    Ok(Self {
      min_term_block_size: min_items_in_block,
      max_term_block_size: max_items_in_block,
      identity: Identity::new(),
    })
  }

  pub fn validate_settings(min_items_in_block: i32, max_items_in_block: i32) -> Result<()> {
    if min_items_in_block <= 1 {
      return Err(LuceneError::illegal_argument(format!(
        "min_items_in_block must be >= 2; got {min_items_in_block}"
      )));
    }
    if max_items_in_block < min_items_in_block {
      return Err(LuceneError::illegal_argument(format!(
        "max_items_in_block must be >= min_items_in_block; got max_items_in_block={max_items_in_block} min_items_in_block={min_items_in_block}"
      )));
    }
    if max_items_in_block < 2 * (min_items_in_block - 1) {
      return Err(LuceneError::illegal_argument(format!(
        "max_items_in_block must be at least 2*(min_items_in_block-1); got max_items_in_block={max_items_in_block} min_items_in_block={min_items_in_block}"
      )));
    }
    Ok(())
  }
}

impl HasIdentity for Lucene101PostingsFormat {
  fn identity(&self) -> &Identity {
    &self.identity
  }
}

impl PostingsFormat for Lucene101PostingsFormat {
  fn get_name(&self) -> &str {
    "Lucene101"
  }

  type FieldsConsumer<O: IndexOutput> =
    Lucene90BlockTreeTermsWriter<O, PushPostingsWriterBase<Lucene101PostingsWriter<O>>>;

  fn fields_consumer<D1, D2>(
    &self,
    state: &SegmentWriteState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::FieldsConsumer<D1::IndexOutput>>
  where
    D1: Directory,
  {
    let mut postings_writer = Some(PushPostingsWriterBase::new(Lucene101PostingsWriter::new(
      state,
      segment_info,
    )?));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      Lucene90BlockTreeTermsWriter::new(
        state,
        &mut postings_writer,
        self.min_term_block_size,
        self.max_term_block_size,
        segment_info,
      )
    }));
    if !matches!(&result, Ok(Ok(_))) {
      IOUtils::close_while_handling_exception(postings_writer.as_mut());
    }
    unwrap_caught_result!(result)
  }

  type FieldsProducer<I: IndexInput> = Lucene90BlockTreeTermsReader<I, Lucene101PostingsReader<I>>;

  fn fields_producer<D1, D2>(
    &self,
    state: &SegmentReadState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::FieldsProducer<D1::IndexInput>>
  where
    D1: Directory,
  {
    let postings_reader = Lucene101PostingsReader::new(state, segment_info)?;
    let ret = Lucene90BlockTreeTermsReader::new(postings_reader, state, segment_info)?;
    Ok(ret)
  }

  fn for_name(name: &str) -> Result<Arc<Self>> {
    static FORMAT: OnceLock<Result<Arc<Lucene101PostingsFormat>>> = OnceLock::new();

    match name {
      "Lucene101" => FORMAT
        .get_or_init(|| Lucene101PostingsFormat::new().map(Arc::new))
        .clone(),
      _ => Err(LuceneError::illegal_argument(format!(
        "Could not load postings format named \"{name}\""
      ))),
    }
  }
}

/// Holds all state required for
/// [`Lucene101PostingsReader`](crate::core::codecs::lucene101::lucene101_postings_reader)
/// to produce a [`PostingsEnum`](crate::core::index::postings_enum::PostingsEnum)
/// without re-seeking the terms dict.
#[derive(Default, Clone)]
pub struct IntBlockTermState {
  /// Start of this term's document data in `.doc`.
  pub doc_start_fp: i64,

  /// Start of this term's positions in `.pos`.
  pub pos_start_fp: i64,

  /// Start of this term's packed payload and offset data in `.pay`.
  pub pay_start_fp: i64,

  /// Byte offset from `pos_start_fp` to the end of the full position
  /// blocks for terms with more than [`Lucene101PostingsFormat::BLOCK_SIZE`]
  /// positions. Otherwise the writer stores `-1` in the state and omits
  /// the offset on disk. A skip gives the new block and position within
  /// it, so a reader needs this boundary to recognize a VInt tail without
  /// counting all preceding occurrences.
  pub last_pos_block_offset: i64,

  /// Document ID for a single posting, or `-1` for a list. When frequencies
  /// are indexed, a singleton's frequency equals the total term frequency.
  pub singleton_doc_id: i32,

  /// Base block term state
  pub base: BlockTermState,
}
impl IntBlockTermState {
  #[allow(clippy::field_reassign_with_default)]
  pub fn new() -> Self {
    let mut state = IntBlockTermState::default();
    state.last_pos_block_offset = -1;
    state.singleton_doc_id = -1;
    state
  }
}
impl Display for IntBlockTermState {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "{} docStartFP={} posStartFP={} payStartFP={} lastPosBlockOffset={} singletonDocID={}",
      self.base,
      self.doc_start_fp,
      self.pos_start_fp,
      self.pay_start_fp,
      self.last_pos_block_offset,
      self.singleton_doc_id
    )
  }
}

impl AsRef<BlockTermState> for IntBlockTermState {
  fn as_ref(&self) -> &BlockTermState {
    &self.base
  }
}

impl AsMut<BlockTermState> for IntBlockTermState {
  fn as_mut(&mut self) -> &mut BlockTermState {
    &mut self.base
  }
}

impl<'a> TryFrom<&'a TermStateEnum> for &'a IntBlockTermState {
  type Error = &'static str;
  fn try_from(state: &'a TermStateEnum) -> std::result::Result<Self, Self::Error> {
    match state {
      TermStateEnum::Int(state) => Ok(state),
      _ => Err("term_state should be IntBlockTermState"),
    }
  }
}

impl<'a> TryFrom<&'a mut TermStateEnum> for &'a mut IntBlockTermState {
  type Error = &'static str;
  fn try_from(state: &'a mut TermStateEnum) -> std::result::Result<Self, Self::Error> {
    match state {
      TermStateEnum::Int(state) => Ok(state),
      _ => Err("term_state should be IntBlockTermState"),
    }
  }
}

impl TermState for IntBlockTermState {
  fn copy_from(&mut self, other: &Self) -> Result<()> {
    self.doc_start_fp = other.doc_start_fp;
    self.pos_start_fp = other.pos_start_fp;
    self.pay_start_fp = other.pay_start_fp;
    self.last_pos_block_offset = other.last_pos_block_offset;
    self.singleton_doc_id = other.singleton_doc_id;
    self.base.copy_from(&other.base)
  }
}
