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
use crate::core::codecs::CodecUtil;
use crate::core::codecs::block_term_state::TermStateEnum;
use crate::core::codecs::block_tree::compression_algorithm::CompressionAlgorithm;

use crate::core::codecs::block_tree::lucene90_block_tree_terms_reader::{
  TERMS_CODEC_NAME, TERMS_EXTENSION, TERMS_INDEX_CODEC_NAME, TERMS_INDEX_EXTENSION,
  TERMS_META_CODEC_NAME, TERMS_META_EXTENSION, VERSION_CURRENT, VERSION_MSB_VLONG_OUTPUT,
  VERSION_START,
};
use crate::core::codecs::fields_consumer::FieldsConsumer;
use crate::core::codecs::norms_producer::NormsProducer;
use crate::core::codecs::postings_writer_base::PostingsWriterBase;
use crate::core::index::field_info::FieldInfo;
use crate::core::index::field_infos::FieldInfos;
use crate::core::index::fields::Fields;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::segment_write_state::SegmentWriteState;
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::index::{BytesRef, BytesRefBuilder, BytesRefValue};
use crate::core::store::directory::Directory;
use crate::core::store::dummy::dummy_index_output::DummyIndexOutput;
use crate::core::store::{ByteArrayDataOutput, ByteBuffersDataOutput, DataOutput, IndexOutput};
use crate::core::util::IOUtils;
#[cfg(debug_assertions)]
use crate::core::util::ToInt;
use crate::core::util::access::{ByteSourceMut, SharedAccessVec};
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::close::Closeable;
use crate::core::util::compress::lowercase_ascii_compression::LowercaseAsciiCompression;
use crate::core::util::compress::lz4::{HashTableEnum, HighCompressionHashTable, LZ4};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::fst_impl::byte_sequence_outputs::ByteSequenceOutputs;
use crate::core::util::fst_impl::bytes_ref_fst_enum::BytesRefFSTEnum;
use crate::core::util::fst_impl::fst::{
  FST, InputType, VERSION_90, VERSION_CURRENT as FST_VERSION_CURRENT,
};
use crate::core::util::fst_impl::fst_compiler::{
  Builder, DataOutputEnum, FSTCompiler, get_on_heap_reader_writer,
};
use crate::core::util::fst_impl::growable_byte_array_data_output::GrowableByteArrayDataOutput;
use crate::core::util::fst_impl::util::Util;
use crate::core::util::ints_ref_builder::IntsRefBuilder;
use crate::core::util::packed::PackedInts;
use crate::core::util::{CoreHelper, StringHelper, TryIntoInt};
use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;
// TODO: Index extra terms and their offsets within blocks. A larger in-memory
// index could avoid more disk seeks for primary-key lookups and fuzzy queries.
//
// TODO: Consider a second pass to write blocks in traversal order. A child such
// as `foo*` finishes before its parent `f*`, so sequential iteration sometimes
// seeks backward. This can defeat OS read-ahead on a cold terms dictionary.
//
// TODO: Try packing suffix offsets in bulk. Direct access to the nth suffix
// would let the reader binary-search variable-length suffixes as well as fixed
// ones, avoiding a linear scan through individual variable-length integers.

/// Writes a block-based term dictionary and an index of term prefixes.
///
/// Terms arrive in sorted order. Each block stores the suffixes, statistics
/// and postings metadata in separate streams so a reader can scan terms
/// without decoding the postings information. The writer creates three files.
///
/// - `.tim` holds the term dictionary.
/// - `.tmd` holds field statistics, root codes and index metadata.
/// - `.tip` holds the term index.
///
/// All three files start with an index header written by
/// [`CodecUtil::write_index_header`] and end with a checksum footer written by
/// [`CodecUtil::write_footer`]. The header identifies the BlockTree format
/// version, segment and suffix.
///
/// ## Term dictionary (`.tim`)
///
/// Between the header and footer, the dictionary stores a sequence of blocks
/// for each field. A block normally holds 25 to 48 entries by default. Each
/// entry is a term or a reference to a child block. A leaf contains only terms.
/// The sections of a block appear in the following order.
///
/// 1. A variable-length integer stores the entry count shifted left by one.
///    Its low bit marks the last block for the prefix.
/// 2. A variable-length long gives the uncompressed suffix byte count shifted
///    left by three. The next bit below the count marks a leaf. The two low
///    bits select the compression algorithm. The suffix bytes follow.
/// 3. The suffix-length stream starts with its byte count shifted left by one.
///    A set low bit means a single repeated byte encodes the entire stream.
///    Leaf entries use an untagged variable-length suffix length. In an inner
///    block, the low bit of each length code marks a child reference, followed
///    by a variable-length backward offset to that child.
/// 4. A variable-length byte count precedes the term statistics. `DocFreq`
///    counts documents containing the term. `TotalTermFreq` counts occurrences
///    and is stored as a variable-length long giving the excess over `DocFreq`
///    when frequencies are indexed. A statistics token is a variable-length
///    integer containing either `DocFreq << 1` or a run of singleton terms
///    encoded as `((run_length - 1) << 1) | 1`. Only terms with one
///    document and, when frequencies are indexed, one occurrence join
///    the run. They have no separate frequency delta.
/// 5. A variable-length byte count precedes the postings metadata. The selected
///    postings writer and reader define its encoding, typically including
///    pointers to the term's postings in the inverted index.
///
/// Child references have neither term statistics nor postings metadata.
///
/// ## Term metadata (`.tmd`)
///
/// After the index header, the postings writer supplies its format-specific
/// header, such as parameters and version information. A variable-length field
/// count precedes one record per nonempty field. Each record contains the
/// following values in order.
///
/// - `FieldNumber` from [`FieldInfos`] in `.fnm`, followed by `NumTerms`, the
///   number of distinct terms in the field.
/// - `RootCode`, a length-prefixed byte sequence identifying the root block.
/// - `SumTotalTermFreq`, the total number of occurrences, when frequencies
///   are indexed. For a documents-only field this equals `SumDocFreq` and
///   the writer stores only one value.
/// - `SumDocFreq`, the number of term-document pairs, then `DocCount`, the
///   number of documents with at least one posting for the field.
/// - `MinTerm` and `MaxTerm`, the lexicographically first and last terms,
///   each written as a length followed by its bytes.
/// - `IndexStartFP`, the file pointer to the field's finite-state transducer
///   (FST) in `.tip`, followed by its [header](CodecUtil::write_header) and metadata.
///
/// The writer uses `write_vint` for the field count, field numbers, byte lengths
/// and document counts. It uses `write_vlong` for term counts, frequency sums
/// and index start pointers. After the field records, two fixed-width `write_long`
/// values give the lengths of `.tip` and `.tim`, including their footers.
///
/// ## Term index (`.tip`)
///
/// Between the header and footer, a separate FST for each field maps term
/// prefixes to byte sequences (`BytesRef`) identifying blocks in `.tim`. This
/// enables random access and can rule out a missing term without a disk seek.
///
/// When too many entries share a prefix, the writer divides them into floor
/// blocks. The FST output identifies the first block and records whether it
/// contains terms and whether other floor blocks follow. For a floor group,
/// a count of the remaining blocks follows. For each of these blocks the
/// output stores its first suffix byte, the file pointer relative to the
/// first block and a flag indicating whether it contains terms.
/// A seek can use the next byte of the target to choose a block directly.
///
/// For the current format the leading block pointer and its two flags
/// use most-significant-group-first encoding to share output prefixes.
/// The low bit marks a floor group and the next bit indicates terms in
/// the first block. Later blocks use ordinary VLong deltas with the
/// has-terms flag in the low bit.
///
/// This API is experimental.
///
/// See also [`Lucene90BlockTreeTermsReader`](crate::core::codecs::lucene90::block_tree::lucene90_block_tree_terms_reader::Lucene90BlockTreeTermsReader).
pub struct Lucene90BlockTreeTermsWriter<O, PW>
where
  O: IndexOutput,
  PW: PostingsWriterBase,
{
  meta_out: O,
  terms_out: O,
  index_out: O,
  max_doc: i32,
  min_items_in_block: i32,
  max_items_in_block: i32,
  version: i32,
  postings_writer: PW,
  field_infos: Arc<FieldInfos>,
  field_count: usize,
  field_metadata: ByteBuffersDataOutput,
  closed: bool,
}
impl<O, PW> Lucene90BlockTreeTermsWriter<O, PW>
where
  O: IndexOutput,
  PW: PostingsWriterBase,
{
  /// Creates a writer targeting `min_items_in_block` to `max_items_in_block`
  /// entries per block, counting both terms and child blocks. Some blocks may
  /// contain fewer than `min_items_in_block` entries.
  pub fn new<D1, D2>(
    state: &SegmentWriteState<D1>,
    postings_writer: &mut Option<PW>,
    min_items_in_block: i32,
    max_items_in_block: i32,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self>
  where
    D1: Directory<IndexOutput = O>,
  {
    Self::with_version(
      state,
      postings_writer,
      min_items_in_block,
      max_items_in_block,
      VERSION_CURRENT,
      segment_info,
    )
  }
  /// Creates a writer with an explicit version for backward-compatibility tests.
  pub fn with_version<D1, D2>(
    state: &SegmentWriteState<D1>,
    postings_writer: &mut Option<PW>,
    min_items_in_block: i32,
    max_items_in_block: i32,
    version: i32,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self>
  where
    D1: Directory<IndexOutput = O>,
  {
    Self::validate_settings(min_items_in_block, max_items_in_block)?;
    if !(VERSION_START..=VERSION_CURRENT).contains(&version) {
      return Err(LuceneError::illegal_argument(format!(
        "Expected version in range [{}, {}], but got {}",
        VERSION_START, VERSION_CURRENT, version
      )));
    }

    let max_doc = segment_info.max_doc()?;
    let mut terms_out = state.create_segment_output(&segment_info.name, TERMS_EXTENSION)?;
    let mut meta_out = None;
    let mut index_out = None;
    let mut success = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      CodecUtil::write_index_header(
        &mut terms_out,
        TERMS_CODEC_NAME,
        version,
        segment_info.get_id(),
        &state.segment_suffix,
      )?;
      index_out = Some(state.create_segment_output(&segment_info.name, TERMS_INDEX_EXTENSION)?);
      CodecUtil::write_index_header(
        index_out
          .as_mut()
          .ok_or_else(|| LuceneError::illegal_state("terms index output is missing"))?,
        TERMS_INDEX_CODEC_NAME,
        version,
        segment_info.get_id(),
        &state.segment_suffix,
      )?;
      meta_out = Some(state.create_segment_output(&segment_info.name, TERMS_META_EXTENSION)?);
      CodecUtil::write_index_header(
        meta_out
          .as_mut()
          .ok_or_else(|| LuceneError::illegal_state("terms metadata output is missing"))?,
        TERMS_META_CODEC_NAME,
        version,
        segment_info.get_id(),
        &state.segment_suffix,
      )?;

      // Let the postings writer emit its own format header.
      postings_writer
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("postings writer is missing"))?
        .init(
          meta_out
            .as_mut()
            .ok_or_else(|| LuceneError::illegal_state("terms metadata output is missing"))?,
          state,
          segment_info,
        )?;
      success = true;
      Ok(())
    }));

    if !success {
      IOUtils::close_while_handling_exception((
        meta_out.as_mut(),
        &mut terms_out,
        index_out.as_mut(),
      ));
    }
    unwrap_caught_result!(result)?;
    let meta_out = meta_out.ok_or_else(|| {
      LuceneError::illegal_state("terms metadata output is missing after successful construction")
    })?;
    let index_out = index_out.ok_or_else(|| {
      LuceneError::illegal_state("terms index output is missing after successful construction")
    })?;
    let postings_writer = postings_writer.take().ok_or_else(|| {
      LuceneError::illegal_state("postings writer is missing after successful construction")
    })?;

    Ok(Self {
      meta_out,
      terms_out,
      index_out,
      max_doc,
      min_items_in_block,
      max_items_in_block,
      version,
      postings_writer,
      field_infos: Arc::clone(&state.field_infos),
      field_count: 0,
      field_metadata: ByteBuffersDataOutput::new(),
      closed: false,
    })
  }
  /// Checks the target block sizes.
  ///
  /// # Errors
  ///
  /// Returns an invalid argument error if the minimum is below two or if the
  /// maximum is below either the minimum or `2 * (min_items_in_block - 1)`.
  pub fn validate_settings(min_items_in_block: i32, max_items_in_block: i32) -> Result<()> {
    if min_items_in_block <= 1 {
      return Err(LuceneError::illegal_argument(format!(
        "min_items_in_block must be >= 2; got {min_items_in_block}"
      )));
    }

    if min_items_in_block > max_items_in_block {
      return Err(LuceneError::illegal_argument(format!(
        "max_items_in_block must be >= min_items_in_block; got max_items_in_block={max_items_in_block}, min_items_in_block={min_items_in_block}"
      )));
    }

    if 2 * (min_items_in_block - 1) > max_items_in_block {
      return Err(LuceneError::illegal_argument(format!(
        "max_items_in_block must be at least 2*(min_items_in_block-1); got max_items_in_block={max_items_in_block}, min_items_in_block={min_items_in_block}"
      )));
    }

    Ok(())
  }
}
impl<O, PW> FieldsConsumer for Lucene90BlockTreeTermsWriter<O, PW>
where
  O: IndexOutput,
  PW: PostingsWriterBase,
{
  fn write<D1, D2, F, N>(
    &mut self,
    _state: &SegmentWriteState<D1>,
    _segment_info: &SegmentInfo<D2>,
    fields: &mut F,
    norms: Option<&N>,
  ) -> Result<()>
  where
    D1: Directory,
    F: Fields,
    PW: PostingsWriterBase,
    N: NormsProducer,
  {
    #[cfg(debug_assertions)]
    let mut last_field: Option<&String> = None;
    let mut field_names = fields.iterator()?;
    while field_names.has_next()? {
      match field_names.next()? {
        Some(field) => {
          #[cfg(debug_assertions)]
          {
            debug_assert!({
              let v = last_field
                .as_ref()
                .is_none_or(|last| (*last).cmp(field).to_int() < 0);
              last_field = Some(field);
              v
            });
          }

          let Some(terms) = fields.terms(field)? else {
            continue;
          };
          let mut terms_enum = terms.iterator()?;
          let field_info = self
            .field_infos
            .field_info_by_name(field)?
            .ok_or_else(|| LuceneError::illegal_state(format!("Missing fields:{field}")))?;
          let mut terms_writer = TermsWriter::new(
            field_info,
            self.max_doc,
            &mut self.postings_writer,
            self.min_items_in_block,
            self.max_items_in_block,
            self.version,
            &mut self.terms_out,
          )?;
          let mut reuse = None;
          loop {
            let term = match terms_enum.next()? {
              Some(byte_ref) => byte_ref.into_owned(),
              None => break,
            };
            reuse = terms_writer.write(term, &mut terms_enum, norms, reuse)?;
          }
          if terms_writer.finish_field(&mut self.field_metadata, &mut self.index_out)? {
            self.field_count += 1;
          }
        },
        None => break,
      }
    }
    Ok(())
  }
}

impl<O, PW> Closeable for Lucene90BlockTreeTermsWriter<O, PW>
where
  O: IndexOutput,
  PW: PostingsWriterBase,
{
  fn close(&mut self) -> Result<()> {
    if self.closed {
      return Ok(());
    }
    self.closed = true;

    let mut success = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      // Write the collected field statistics and metadata before the file lengths.
      self.meta_out.write_vint(self.field_count as i32)?;
      self.field_metadata.copy_to(&mut self.meta_out)?;
      CodecUtil::write_footer(&mut self.index_out)?;
      self
        .meta_out
        .write_long(self.index_out.get_file_pointer()? as i64)?;
      CodecUtil::write_footer(&mut self.terms_out)?;
      self
        .meta_out
        .write_long(self.terms_out.get_file_pointer()? as i64)?;
      CodecUtil::write_footer(&mut self.meta_out)?;
      success = true;
      Ok(())
    }));
    if success {
      IOUtils::close_with(0..4, |operation| match operation {
        0 => self.meta_out.close(),
        1 => self.terms_out.close(),
        2 => self.index_out.close(),
        _ => self.postings_writer.close(),
      })?;
    } else {
      IOUtils::close_while_handling_exception((
        &mut self.meta_out,
        &mut self.terms_out,
        &mut self.index_out,
        &mut self.postings_writer,
      ));
    }
    unwrap_caught_result!(result)
  }
}
impl<O, PW> Drop for Lucene90BlockTreeTermsWriter<O, PW>
where
  O: IndexOutput,
  PW: PostingsWriterBase,
{
  fn drop(&mut self) {
    match self.close() {
      Ok(_) => {},
      Err(e) => {
        eprintln!("Error closing Lucene90BlockTreeTermsWriter: {}", e);
      },
    }
  }
}
pub struct PendingTerm<S = TermStateEnum> {
  pub term_bytes: Arc<Vec<u8>>,
  // Retain both term statistics and the postings metadata until this block is written.
  pub state: S,
}
impl Default for PendingTerm<TermStateEnum> {
  fn default() -> Self {
    Self {
      term_bytes: Arc::new(vec![]),
      state: TermStateEnum::Int(Default::default()),
    }
  }
}

impl<S> PendingTerm<S> {
  pub fn new(mut term: BytesRef<Vec<u8>>, state: S) -> Self {
    debug_assert!(term.offset == 0);
    debug_assert!(term.length == term.bytes.len());
    Self {
      term_bytes: Arc::new(std::mem::take(&mut term.bytes)),
      state,
    }
  }
}
impl<S> fmt::Display for PendingTerm<S> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("TERM: ")?;
    if self.term_bytes.is_empty() {
      f.write_str("null")
    } else {
      match std::str::from_utf8(self.term_bytes.as_slice()) {
        Ok(term) => f.write_str(term),
        Err(_) => write!(
          f,
          "{}",
          BytesRef::from_slice(
            Cow::Borrowed(self.term_bytes.as_ref()),
            0,
            self.term_bytes.len(),
          )
        ),
      }
    }
  }
}
pub struct PendingBlock {
  pub prefix: BytesRef<Vec<u8>>,
  pub fp: i64,
  pub index: Option<FST<ByteSequenceOutputs, DataOutputEnum<DummyIndexOutput>>>,
  pub sub_indices: Vec<FST<ByteSequenceOutputs, DataOutputEnum<DummyIndexOutput>>>,
  pub has_terms: bool,
  pub is_floor: bool,
  pub floor_lead_byte: i32,
}
impl PendingBlock {
  pub fn new(
    prefix: BytesRef<Vec<u8>>,
    fp: i64,
    has_terms: bool,
    is_floor: bool,
    floor_lead_byte: i32,
    sub_indices: Vec<FST<ByteSequenceOutputs, DataOutputEnum<DummyIndexOutput>>>,
  ) -> Self {
    Self {
      prefix,
      fp,
      has_terms,
      is_floor,
      floor_lead_byte,
      index: None,
      sub_indices,
    }
  }
  fn compile_index(
    mut blocks: Vec<PendingBlock>,
    scratch_bytes: &mut GrowableByteArrayDataOutput,
    scratch_ints_ref: &mut IntsRefBuilder<Vec<i32>>,
    version: i32,
  ) -> Result<(PendingBlock, Vec<PendingBlock>)> {
    debug_assert!(
      (blocks.len() > 1 && blocks[0].is_floor) || (!blocks[0].is_floor && blocks.len() == 1),
      "is_floor={}, blocks.len()={}",
      blocks[0].is_floor,
      blocks.len()
    );
    debug_assert_eq!(scratch_bytes.get_position(), 0);

    let (is_floor, fp, prefix_len) = {
      let first_block = &mut blocks[0];
      let output = encode_output(first_block.fp, first_block.has_terms, first_block.is_floor);
      if version >= VERSION_MSB_VLONG_OUTPUT {
        // Write the leading variable-length integer most significant byte
        // first so the FST can share output prefixes.
        write_msb_vlong(scratch_bytes, output)?;
      } else {
        scratch_bytes.write_vlong(output)?;
      }
      (
        first_block.is_floor,
        first_block.fp,
        first_block.prefix.length,
      )
    };

    if is_floor {
      // Use one FST output for the entire floor group. Every subsequent block
      // stores a leading label and a pointer relative to the first block.
      debug_assert!((blocks.len() - 1) <= i32::MAX as usize);
      scratch_bytes.write_vint((blocks.len() - 1) as i32)?;
      for block in &blocks[1..] {
        debug_assert!(block.floor_lead_byte != -1);
        scratch_bytes.write_byte(block.floor_lead_byte as u8)?;
        debug_assert!(block.fp > fp);
        let delta_fp = ((block.fp - fp) << 1) | if block.has_terms { 1 } else { 0 };
        scratch_bytes.write_vlong(delta_fp)?;
      }
    }

    let mut estimate_size = prefix_len as i64;
    for block in blocks.iter() {
      for sub_index in &block.sub_indices {
        estimate_size += sub_index.num_bytes();
      }
    }

    let estimate_bits_required = PackedInts::bits_required(estimate_size)?;
    let page_bits = estimate_bits_required.clamp(6, 15);

    let outputs = ByteSequenceOutputs::get_singleton();
    let fst_version = if version >= VERSION_CURRENT {
      FST_VERSION_CURRENT
    } else {
      VERSION_90
    };

    let mut builder = Builder::new(InputType::Byte1, outputs.clone());
    // Most suffixes stay in the term blocks, leaving little to gain by
    // sharing suffixes in the FST for the block index.
    builder.suffix_ram_limit_mb(0.0)?;
    builder.data_output(DataOutputEnum::ReadWriter(get_on_heap_reader_writer(
      page_bits,
    )?));
    builder.with_version(fst_version)?;
    let mut fst_compiler = builder.build()?;

    let len = scratch_bytes.get_position();
    debug_assert_ne!(len, 0);
    let bytes = Arc::new(scratch_bytes.get_bytes()[..len].to_vec());

    Util::to_ints_ref(&blocks[0].prefix, scratch_ints_ref)?;
    fst_compiler.add(
      scratch_ints_ref.get(),
      Some(BytesRef::from_slice(bytes, 0, len)),
    )?;
    scratch_bytes.set_position(0)?;

    // Merge the index entries of every sub-block into this block’s FST.
    for block in blocks.iter_mut() {
      for sub_index in std::mem::take(&mut block.sub_indices) {
        block.append(&mut fst_compiler, sub_index, scratch_ints_ref)?;
      }
    }
    let first_block = &mut blocks[0];
    let meta = fst_compiler
      .compile()?
      .ok_or_else(|| LuceneError::number_format("fst_metadata is None"))?;
    first_block.index = Some(
      FST::from_fst_reader(meta, fst_compiler.get_fst_reader()?)
        .ok_or_else(|| LuceneError::illegal_state("FST metadata produced no reader"))?,
    );

    debug_assert!(first_block.sub_indices.is_empty());
    // Draining discards the remaining blocks without shifting them and keeps
    // the vector allocation available for the next group.
    let first_block = blocks
      .drain(..)
      .next()
      .ok_or_else(|| LuceneError::illegal_state("compiled block list is empty"))?;
    Ok((first_block, blocks))
  }
  fn append(
    &self,
    fst_compiler: &mut FSTCompiler<ByteSequenceOutputs, DummyIndexOutput>,
    sub_index: FST<ByteSequenceOutputs, DataOutputEnum<DummyIndexOutput>>,
    scratch_ints_ref: &mut IntsRefBuilder<Vec<i32>>,
  ) -> Result<()> {
    // TODO: A bulk union operation on the compiler could add the whole child
    // FST without enumerating every entry.
    let mut sub_index_enum = BytesRefFSTEnum::new(sub_index)?;

    while let Some(index_ent) = sub_index_enum.next_value()? {
      Util::to_ints_ref(&index_ent.input, scratch_ints_ref)?;
      fst_compiler.add(scratch_ints_ref.get(), sub_index_enum.result.output.take())?;
    }

    Ok(())
  }
}

struct StatsWriter<'a, DO> {
  has_freqs: bool,
  singleton_count: i32,
  out: &'a mut DO,
}

impl<'a, DO> StatsWriter<'a, DO> {
  fn new(out: &'a mut DO, has_freqs: bool) -> Self {
    Self {
      has_freqs,
      singleton_count: 0,
      out,
    }
  }
}

impl<DO> StatsWriter<'_, DO>
where
  DO: DataOutput,
{
  fn add(&mut self, df: i32, ttf: i64) -> Result<()> {
    // Run-length encode singleton terms. With frequencies enabled, a
    // singleton also needs a total term frequency of one.
    if df == 1 && (!self.has_freqs || ttf == 1) {
      self.singleton_count += 1;
    } else {
      self.finish()?;
      self.out.write_vint(df << 1)?;
      if self.has_freqs {
        self.out.write_vlong(ttf - df as i64)?;
      }
    }
    Ok(())
  }

  fn finish(&mut self) -> Result<()> {
    if self.singleton_count > 0 {
      // The low bit distinguishes a run from an ordinary document frequency.
      // The reader consumes the first singleton when it reads this token.
      self.out.write_vint(((self.singleton_count - 1) << 1) | 1)?;
      self.singleton_count = 0;
    }
    Ok(())
  }
}
pub struct TermsWriter<'a, O, PW>
where
  O: IndexOutput,
  PW: PostingsWriterBase,
{
  field_info: &'a FieldInfo,
  num_terms: i64,
  max_doc: usize,
  docs_seen: Option<FixedBitSet>,
  sum_total_term_freq: i64,
  sum_doc_freq: i64,
  // The previous term supplies the prefix bytes when closing a block.
  last_term: BytesRefBuilder<Vec<u8>>,
  // For each prefix length, record the first matching entry in `pending`.
  // If the current term begins with `t`, `prefix_starts[0]` points to the
  // first pending term or child block beginning with `t`.
  prefix_starts: smallvec::SmallVec<i32, 8>,
  // Append terms in sorted order. When a prefix ends, replace a sufficiently
  // large group of matching entries at the top of the stack with its new block.
  pending: Vec<PendingEntryEnum<PW::TermState>>,
  // Reuse the allocation across calls to `write_blocks`.
  new_blocks: Vec<PendingBlock>,
  suffix_lengths_writer: ByteBuffersDataOutput,
  suffix_writer: BytesRefBuilder<Vec<u8>>,
  stats_writer: ByteBuffersDataOutput,
  meta_writer: ByteBuffersDataOutput,
  spare_writer: ByteBuffersDataOutput,
  spare_bytes: Vec<u8>,
  compression_hash_table: Option<HashTableEnum>,
  min_items_in_block: i32,
  max_items_in_block: i32,
  scratch_bytes: GrowableByteArrayDataOutput,
  scratch_ints_ref: IntsRefBuilder<Vec<i32>>,
  version: i32,
  first_pending_term_bytes: Option<Vec<u8>>,
  terms_out: &'a mut O,
  postings_writer: &'a mut PW,
}
impl<'a, O, PW> TermsWriter<'a, O, PW>
where
  O: IndexOutput,
  PW: PostingsWriterBase,
{
  fn new(
    field_info: &'a Arc<FieldInfo>,
    max_doc: i32,
    postings_writer: &'a mut PW,
    min_items_in_block: i32,
    max_items_in_block: i32,
    version: i32,
    terms_out: &'a mut O,
  ) -> Result<Self> {
    debug_assert_ne!(*field_info.get_index_options(), IndexOptions::None);

    postings_writer.set_field(field_info);

    let v = Self {
      field_info: field_info.as_ref(),
      num_terms: 0,
      max_doc: max_doc.try_convert()?,
      docs_seen: None,
      sum_total_term_freq: 0,
      sum_doc_freq: 0,
      last_term: BytesRefBuilder::new(),
      prefix_starts: smallvec::SmallVec::from([0; 8]),
      pending: Vec::new(),
      new_blocks: Vec::new(),
      suffix_lengths_writer: ByteBuffersDataOutput::new_resettable_instance(),
      suffix_writer: BytesRefBuilder::new(),
      stats_writer: ByteBuffersDataOutput::new_resettable_instance(),
      meta_writer: ByteBuffersDataOutput::new_resettable_instance(),
      spare_writer: ByteBuffersDataOutput::new_resettable_instance(),
      spare_bytes: Vec::new(),
      compression_hash_table: None,
      min_items_in_block,
      max_items_in_block,
      scratch_bytes: GrowableByteArrayDataOutput::new(),
      scratch_ints_ref: IntsRefBuilder::new(),
      version,
      first_pending_term_bytes: None,
      terms_out,
      postings_writer,
    };
    Ok(v)
  }
  /// Writes the last `count` pending entries as one or more blocks. The first
  /// `prefix_length` bytes of the previous term supply their common prefix.
  pub fn write_blocks(&mut self, prefix_length: usize, count: usize) -> Result<()> {
    debug_assert!(count > 0);
    // The root must consume every remaining pending entry.
    debug_assert!(prefix_length > 0 || count == self.pending.len());

    let mut last_suffix_lead_label = -1;
    // Record whether the block contains a term. An exact seek can skip a
    // block consisting entirely of child pointers if no indexed child matched.
    let mut has_terms = false;
    let mut has_sub_blocks = false;

    let start = self.pending.len() - count;
    let end = self.pending.len();
    let mut next_block_start = start;
    let mut next_floor_lead_label = -1;

    for i in start..end {
      let (suffix_lead_label, is_term) = {
        match &self.pending[i] {
          PendingEntryEnum::Term(term) => {
            let v = if term.term_bytes.len() == prefix_length {
              // When both the prefix and the term are `foo`, the suffix is
              // empty. Its label sorts before all possible first bytes.
              debug_assert_eq!(
                last_suffix_lead_label, -1,
                "i={i} last_suffix_lead_label={last_suffix_lead_label}"
              );
              -1
            } else {
              term.term_bytes[prefix_length] as i32
            };
            (v, true)
          },
          PendingEntryEnum::Block(block) => {
            debug_assert!(block.prefix.length > prefix_length);
            (
              block.prefix.bytes[block.prefix.offset + prefix_length] as i32,
              false,
            )
          },
        }
      };

      if suffix_lead_label != last_suffix_lead_label {
        let items_in_block = i - next_block_start;
        if items_in_block >= self.min_items_in_block as usize
          && end - next_block_start > self.max_items_in_block as usize
        {
          // The remaining entries exceed the maximum. Split greedily at the
          // first label change after reaching the minimum. Entries with the
          // same leading suffix byte must stay together so a seek can choose
          // a floor block by that byte. The final block may be undersized.
          let is_floor = items_in_block < count;
          let block = self.write_block(
            prefix_length,
            is_floor,
            next_floor_lead_label,
            next_block_start,
            i,
            has_terms,
            has_sub_blocks,
          )?;
          self.new_blocks.push(block);

          has_terms = false;
          has_sub_blocks = false;
          next_floor_lead_label = suffix_lead_label;
          next_block_start = i;
        }
        last_suffix_lead_label = suffix_lead_label;
      }
      if is_term {
        has_terms = true;
      } else {
        has_sub_blocks = true;
      }
    }

    // The remainder is either the last floor block or a single ordinary block.
    if next_block_start < end {
      let items_in_block = end - next_block_start;
      let is_floor = items_in_block < count;
      let block = self.write_block(
        prefix_length,
        is_floor,
        next_floor_lead_label,
        next_block_start,
        end,
        has_terms,
        has_sub_blocks,
      )?;
      self.new_blocks.push(block);
    }

    debug_assert!(!self.new_blocks.is_empty());

    debug_assert!(self.new_blocks[0].is_floor || self.new_blocks.len() == 1);

    let (first_block, blocks) = PendingBlock::compile_index(
      std::mem::take(&mut self.new_blocks),
      &mut self.scratch_bytes,
      &mut self.scratch_ints_ref,
      self.version,
    )?;
    self.new_blocks = blocks;

    // Replace all entries written in this group with the block that indexes them.
    let remove_start = self.pending.len() - count;
    self.pending.drain(remove_start..);
    self.pending.push(PendingEntryEnum::Block(first_block));

    Ok(())
  }

  fn all_equal(b: &[u8], start_offset: usize, end_offset: usize, value: u8) -> Result<bool> {
    CoreHelper::check_from_to_index(start_offset, end_offset, b.len())?;
    Ok(b[start_offset..end_offset].iter().all(|&x| x == value))
  }
  /// Writes `pending[start..end]` as a block. If too many entries share a
  /// prefix, `is_floor` indicates that this block is one of several. The first
  /// block uses the shared prefix. Each later block also records the first
  /// byte of its first suffix.
  #[allow(clippy::too_many_arguments)]
  pub fn write_block(
    &mut self,
    prefix_length: usize,
    is_floor: bool,
    floor_lead_label: i32,
    start: usize,
    end: usize,
    has_terms: bool,
    has_sub_blocks: bool,
  ) -> Result<PendingBlock> {
    debug_assert!(end > start);

    let start_fp = self.terms_out.get_file_pointer()? as i64;
    let has_floor_lead = is_floor && floor_lead_label != -1;

    let mut prefix_bytes = Vec::with_capacity(prefix_length + if has_floor_lead { 1 } else { 0 });
    prefix_bytes.extend_from_slice(&self.last_term.bytes_ref.bytes[0..prefix_length]);
    let mut prefix = BytesRef::from_bytes(prefix_bytes);

    let num_entries = end - start;
    // The block header stores the entry count and a low bit marking the
    // last block for this prefix.
    let mut code = (num_entries << 1) as i32;
    if end == self.pending.len() {
      code |= 1;
    }
    self.terms_out.write_vint(code)?;

    // First collect suffix bytes. A leaf contains only terms, so it can
    // use a compact encoding with no tags for child blocks.
    let is_leaf_block = !has_sub_blocks;
    let mut sub_indices = Vec::with_capacity(if has_sub_blocks {
      self.pending[start..end]
        .iter()
        .filter(|entry| matches!(entry, PendingEntryEnum::Block(_)))
        .count()
    } else {
      0
    });
    let mut absolute = true;

    if is_leaf_block {
      let mut stats_writer = StatsWriter::new(
        &mut self.stats_writer,
        *self.field_info.get_index_options() != IndexOptions::Docs,
      );
      for entry in &self.pending[start..end] {
        let term = match entry {
          PendingEntryEnum::Term(term) => term,
          _ => return Err(LuceneError::illegal_state("Expected PendingTerm")),
        };
        debug_assert!(StringHelper::starts_with_byte_array(
          &term.term_bytes,
          &prefix
        ));
        let state = &term.state;
        let suffix = term.term_bytes.len() - prefix_length;

        // A leaf stores the suffix length directly.
        self.suffix_lengths_writer.write_vint(suffix as i32)?;
        self
          .suffix_writer
          .append_with_range(&term.term_bytes, prefix_length, suffix)?;
        debug_assert!(
          floor_lead_label == -1 || (term.term_bytes[prefix_length] as i32) >= floor_lead_label
        );

        let base = state.as_ref();
        // Write term statistics to a separate stream.
        stats_writer.add(base.doc_freq, base.total_term_freq)?;

        // The first term carries absolute postings metadata, followed by deltas.
        self.postings_writer.encode_term(
          &mut self.meta_writer,
          self.field_info,
          Cow::Borrowed(state),
          absolute,
        )?;
        absolute = false;
      }
      stats_writer.finish()?;
    } else {
      // In a mixed block, only terms contribute statistics and postings metadata.
      let mut stats_writer = StatsWriter::new(
        &mut self.stats_writer,
        *self.field_info.get_index_options() != IndexOptions::Docs,
      );
      for entry in &mut self.pending[start..end] {
        match entry {
          PendingEntryEnum::Term(term) => {
            debug_assert!(StringHelper::starts_with_byte_array(
              &term.term_bytes,
              &prefix
            ));
            let state = &term.state;
            // In a non-leaf block, zero in the low bit of a suffix length marks
            // a term. The term length limit leaves ample space for this tag.
            let suffix_len = term.term_bytes.len() - prefix_length;

            self
              .suffix_lengths_writer
              .write_vint((suffix_len << 1) as i32)?;
            self
              .suffix_writer
              .append_with_range(&term.term_bytes, prefix_length, suffix_len)?;
            let base = state.as_ref();
            stats_writer.add(base.doc_freq, base.total_term_freq)?;
            // Encode postings metadata separately from term statistics.
            // TODO: Try bulk encoding each column of numeric metadata across the
            // block, or interleave each term's statistics with its metadata.
            self.postings_writer.encode_term(
              &mut self.meta_writer,
              self.field_info,
              Cow::Borrowed(state),
              absolute,
            )?;
            absolute = false;
          },
          PendingEntryEnum::Block(block) => {
            debug_assert!(StringHelper::starts_with_byte_ref(&block.prefix, &prefix));
            let suffix = block.prefix.length - prefix_length;
            debug_assert!(suffix > 0);

            // Set the low bit to mark a child block and record its backward pointer.
            self
              .suffix_lengths_writer
              .write_vint(((suffix << 1) | 1) as i32)?;
            self
              .suffix_writer
              .append_with_range(&block.prefix.bytes, prefix_length, suffix)?;

            debug_assert!(
              floor_lead_label == -1
                || (block.prefix.bytes[prefix_length] as i32) >= floor_lead_label
            );
            debug_assert!(block.fp < start_fp);

            self
              .suffix_lengths_writer
              .write_vlong(start_fp - block.fp)?;
            sub_indices.push(
              block
                .index
                .take()
                .ok_or_else(|| LuceneError::illegal_state("floor block index is missing"))?,
            );
          },
        }
      }
      stats_writer.finish()?;
      debug_assert!(!sub_indices.is_empty());
    }
    // Store suffixes verbatim or compress them with LZ4 or the lowercase ASCII codec.
    let mut compression_alg = CompressionAlgorithm::NoCompression;
    let suffix_len = self.suffix_writer.length();
    // Suffixes averaging at most two bytes contribute little to dictionary
    // size. They are common for dense, sequential IDs, where decompression
    // would slow down lookups. Also leave prefixes of at most two bytes
    // uncompressed because fuzzy searches allowing two edits visit them all.
    if suffix_len > 2 * num_entries && prefix_length > 2 {
      // LZ4 needs repeats of four or more bytes. Only try it when the
      // average suffix is longer than six bytes.
      if suffix_len > 6 * num_entries {
        if self.compression_hash_table.is_none() {
          self.compression_hash_table =
            Some(HashTableEnum::High(HighCompressionHashTable::default()));
        }
        LZ4::compress(
          self.suffix_writer.bytes_ref.bytes.as_ref(),
          0,
          suffix_len.try_convert()?,
          &mut self.spare_writer,
          self
            .compression_hash_table
            .as_mut()
            .ok_or_else(|| LuceneError::illegal_state("compression hash table is missing"))?,
        )?;

        // Use LZ4 only when it saves more than a quarter of the bytes.
        if self.spare_writer.size() < (suffix_len - (suffix_len >> 2)) {
          compression_alg = CompressionAlgorithm::Lz4;
        }
      }

      if compression_alg == CompressionAlgorithm::NoCompression {
        self.spare_writer.reset();

        if self.spare_bytes.len() < suffix_len {
          ArrayUtil::grow_no_copy(&mut self.spare_bytes, suffix_len, || 0)?;
        }

        if LowercaseAsciiCompression::compress(
          &self.suffix_writer.bytes_ref.bytes,
          suffix_len,
          &mut self.spare_bytes,
          &mut self.spare_writer,
        )? {
          compression_alg = CompressionAlgorithm::LowercaseAscii;
        }
      }
    }

    // Pack the leaf flag and compression code below the uncompressed byte count.
    let mut token = (suffix_len as u64) << 3;
    if is_leaf_block {
      token |= 0x04;
    }
    token |= compression_alg.code() as u64;
    self.terms_out.write_vlong(token.try_convert()?)?;

    if compression_alg == CompressionAlgorithm::NoCompression {
      self
        .terms_out
        .write_bytes_with_len(&self.suffix_writer.bytes_ref.bytes, suffix_len)?;
    } else {
      self.spare_writer.copy_to(self.terms_out)?;
    }
    self.suffix_writer.set_length(0);
    self.spare_writer.reset();

    // Write the suffix lengths and any child pointers after the suffix bytes.
    let num_suffix_bytes = self.suffix_lengths_writer.size();
    ArrayUtil::grow_no_copy(&mut self.spare_bytes, num_suffix_bytes, || 0)?;
    {
      let mut data_output = ByteArrayDataOutput::with_bytes(self.spare_bytes.as_slice_mut());
      self.suffix_lengths_writer.copy_to(&mut data_output)?;
    }
    self.suffix_lengths_writer.reset();

    // Structured values such as IDs often have identical suffix lengths.
    if Self::all_equal(&self.spare_bytes, 1, num_suffix_bytes, self.spare_bytes[0])? {
      debug_assert!(num_suffix_bytes <= i32::MAX as usize);
      self
        .terms_out
        .write_vint(((num_suffix_bytes << 1) | 1) as i32)?;
      self.terms_out.write_byte(self.spare_bytes[0])?;
    } else {
      debug_assert!(num_suffix_bytes <= i32::MAX as usize);
      self.terms_out.write_vint((num_suffix_bytes << 1) as i32)?;
      self
        .terms_out
        .write_bytes_with_len(&self.spare_bytes, num_suffix_bytes)?;
    }

    // Prefix the encoded term statistics with their byte count.
    let num_stats_bytes = self.stats_writer.size() as i32;
    self.terms_out.write_vint(num_stats_bytes)?;
    self.stats_writer.copy_to(self.terms_out)?;
    self.stats_writer.reset();

    // Write the encoded postings metadata for this block.
    self.terms_out.write_vint(self.meta_writer.size() as i32)?;
    self.meta_writer.copy_to(self.terms_out)?;
    self.meta_writer.reset();

    // The prefix buffer already reserved one byte for the floor label.
    if has_floor_lead {
      prefix.bytes.push(floor_lead_label as u8);
      prefix.length += 1;
    }

    Ok(PendingBlock::new(
      prefix,
      start_fp,
      has_terms,
      is_floor,
      floor_lead_label,
      sub_indices,
    ))
  }
  /// Writes postings for one term and keeps its state for the pending block.
  pub fn write<N, PE, T>(
    &mut self,
    text: BytesRef<Vec<u8>>,
    terms_enum: &mut T,
    norms: Option<&N>,
    postings_enum: Option<PE>,
  ) -> Result<Option<PE>>
  where
    N: NormsProducer,
    PE: PostingsEnum,
    T: TermsEnum<PostingsEnum = PE>,
  {
    let docs_seen = self
      .docs_seen
      .get_or_insert_with(|| FixedBitSet::new(self.max_doc));
    let (reuse, state_opt) =
      self
        .postings_writer
        .write_term(&text, terms_enum, docs_seen, norms, postings_enum)?;

    if let Some(state) = state_opt {
      let base = state.as_ref();
      debug_assert!(base.doc_freq != 0);
      let (total_term_freq, doc_freq) = (base.total_term_freq, base.doc_freq);
      debug_assert!(
        *self.field_info.get_index_options() == IndexOptions::Docs
          || total_term_freq >= doc_freq as i64
      );

      self.push_term(&text)?;

      debug_assert!(text.offset == 0);
      debug_assert!(text.length == text.bytes.len());
      let term = OwnedPendingTerm {
        term_bytes: text.bytes,
        state,
      };

      self.sum_doc_freq += doc_freq as i64;
      self.sum_total_term_freq += total_term_freq;
      self.num_terms += 1;

      if self.first_pending_term_bytes.is_none() {
        self
          .pending
          .reserve_exact(self.max_items_in_block.min(DEFAULT_MAX_BLOCK_SIZE) as usize);
        self.first_pending_term_bytes = Some(term.term_bytes.clone());
      }
      self.pending.push(PendingEntryEnum::Term(term));
    }

    Ok(reuse)
  }
  /// Updates the prefix stack for the next term, writing any completed
  /// prefixes that have accumulated enough entries to form blocks.
  fn push_term(&mut self, text: &BytesRef<Vec<u8>>) -> Result<()> {
    // Find the prefix shared by the preceding term and the incoming term.
    let last_bytes = self.last_term.get_bytes_ref();
    let mut prefix_length = CoreHelper::miss_match_u8(
      &last_bytes.bytes[..self.last_term.length()],
      &text.bytes[text.offset..text.offset + text.length],
    );
    // Equal terms can occur here for an empty initial term or when
    // flushing the final prefixes with an empty key.
    if prefix_length == -1 {
      debug_assert!(self.last_term.length() == 0);
      prefix_length = 0;
    }

    let prefix_length = prefix_length as usize;
    // Close abandoned prefixes from longest to shortest.
    for i in (prefix_length..last_bytes.length).rev() {
      // Count the pending entries sharing the prefix being closed.
      let prefix_top_size = self.pending.len() as i32 - self.prefix_starts[i];
      if prefix_top_size >= self.min_items_in_block {
        self.write_blocks(i + 1, prefix_top_size as usize)?;
        self.prefix_starts[i] -= prefix_top_size - 1;
      }
    }

    // Initialize the suffix of the new term beyond the shared prefix.
    let old_length = self.prefix_starts.len();
    let pending_count = self.pending.len() as i32;
    if old_length < text.length {
      ArrayUtil::oversize(text.length, std::mem::size_of::<i32>())?;
      if text.length > self.prefix_starts.capacity() {
        let capacity = text
          .length
          .max(self.prefix_starts.capacity().saturating_mul(2));
        self
          .prefix_starts
          .reserve_exact(capacity - self.prefix_starts.len());
      }
      self.prefix_starts.resize(text.length, pending_count);
    }

    // Reset the reused part of the new suffix. Newly allocated entries already start at the
    // pending term count.
    for i in prefix_length..text.length.min(old_length) {
      self.prefix_starts[i] = pending_count;
    }

    if self.last_term.bytes().bytes.capacity() >= text.length {
      if self.last_term.bytes().bytes.len() < text.length {
        self.last_term.set_length(text.length);
        self.last_term.grow_no_copy(text.length)?;
      }
      self.last_term.set_length(prefix_length);
      self.last_term.append_with_range(
        &text.bytes,
        text.offset + prefix_length,
        text.length - prefix_length,
      )?;
    } else {
      self.last_term.copy_bytes_from_ref(text)?;
    }
    Ok(())
  }
  pub fn finish(&mut self, fields: &mut Vec<ByteBuffersDataOutput>, index_out: &mut O) -> Result<()>
  where
    O: IndexOutput,
    PW: PostingsWriterBase,
  {
    let mut field_meta = ByteBuffersDataOutput::new();
    if self.finish_field(&mut field_meta, index_out)? {
      fields.push(field_meta);
    }
    Ok(())
  }

  /// Finishes the pending blocks for one field and writes its metadata and terms index.
  fn finish_field<DO: DataOutput>(&mut self, meta_out: &mut DO, index_out: &mut O) -> Result<bool>
  where
    O: IndexOutput,
    PW: PostingsWriterBase,
  {
    if self.num_terms > 0 {
      let last_pending_term_bytes = match self.pending.last() {
        Some(PendingEntryEnum::Term(term)) => Some(term.term_bytes.clone()),
        _ => None,
      };
      // An empty key forces the remaining nonempty prefixes to close.
      self.push_term(&BytesRef::new())?;
      self.push_term(&BytesRef::new())?;

      let pending_len = self.pending.len();
      // Readers expect an empty root prefix. Even a single remaining block
      // needs a parent when its prefix is nonempty.
      // TODO: Relax that assumption to avoid writing a root with just one child.
      self.write_blocks(0, pending_len)?;

      // Finishing the field must leave exactly one root block on the pending stack.
      debug_assert!(
        self.pending.len() == 1
          && match self.pending[0] {
            PendingEntryEnum::Block(_) => true,
            PendingEntryEnum::Term(_) => false,
          }
      );
      let mut root = match self
        .pending
        .pop()
        .ok_or_else(|| LuceneError::illegal_state("final terms block is missing"))?
      {
        PendingEntryEnum::Block(b) => b,
        _ => return Err(LuceneError::illegal_state("expected final root block")),
      };
      debug_assert_eq!(root.prefix.length, 0);

      let root_code = root
        .index
        .as_ref()
        .ok_or_else(|| LuceneError::illegal_state("root terms index is missing"))?
        .get_empty_output()
        .and_then(Option::as_ref)
        .ok_or_else(|| LuceneError::illegal_state("root terms index has no empty output"))?;

      meta_out.write_vint(self.field_info.get_field_number())?;
      meta_out.write_vlong(self.num_terms)?;

      debug_assert!(root_code.length <= i32::MAX as usize);
      meta_out.write_vint(root_code.length as i32)?;
      debug_assert!(root_code.offset <= i32::MAX as usize);
      debug_assert!(root_code.length <= i32::MAX as usize);
      meta_out.write_bytes_range(&root_code.bytes, root_code.offset, root_code.length)?;
      debug_assert!(*self.field_info.get_index_options() != IndexOptions::None);

      if *self.field_info.get_index_options() != IndexOptions::Docs {
        meta_out.write_vlong(self.sum_total_term_freq)?;
      }
      meta_out.write_vlong(self.sum_doc_freq)?;
      let doc_count = self.docs_seen.as_ref().map_or(0, FixedBitSet::cardinality);
      meta_out.write_vint(doc_count.try_convert()?)?;
      let first_term_bytes = self
        .first_pending_term_bytes
        .take()
        .ok_or_else(|| LuceneError::illegal_state("first pending term is missing"))?;
      self.write_bytes_ref(meta_out, &BytesRef::from_bytes(first_term_bytes))?;
      let last_term_bytes = last_pending_term_bytes
        .ok_or_else(|| LuceneError::illegal_state("last pending term is missing"))?;
      self.write_bytes_ref(meta_out, &BytesRef::from_bytes(last_term_bytes))?;
      // Record the FST start in `.tip`, then write its metadata to `.tmd`
      // and its bytes to `.tip`.
      meta_out.write_vlong(index_out.get_file_pointer()? as i64)?;
      root
        .index
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("root terms index is missing"))?
        .save(meta_out, index_out)?;

      return Ok(true);
    } else {
      debug_assert!(
        self.sum_total_term_freq == 0
          || (*self.field_info.get_index_options() == IndexOptions::Docs
            && self.sum_total_term_freq == -1)
      );
      debug_assert_eq!(self.sum_doc_freq, 0);
      debug_assert_eq!(
        self.docs_seen.as_ref().map_or(0, FixedBitSet::cardinality),
        0
      );
    }

    Ok(false)
  }
  fn write_bytes_ref<AV, DO>(&self, out: &mut DO, bytes: &BytesRef<AV>) -> Result<()>
  where
    AV: SharedAccessVec<u8>,
    DO: DataOutput,
  {
    debug_assert!(bytes.length <= i32::MAX as usize);
    out.write_vint(bytes.length as i32)?;
    debug_assert!(bytes.offset <= i32::MAX as usize);
    bytes.bytes.access(|v| {
      out.write_bytes_range(v, bytes.offset, bytes.length)?;
      // Help the compiler infer types.
      Ok::<(), LuceneError>(())
    })?;
    Ok(())
  }
}

// Pending keys have one owner; only the first and last keys are copied for metadata.
struct OwnedPendingTerm<S> {
  term_bytes: Vec<u8>,
  state: S,
}

#[allow(clippy::large_enum_variant)] // Keep pending terms and blocks inline without per-block allocation.
enum PendingEntryEnum<S> {
  Term(OwnedPendingTerm<S>),
  Block(PendingBlock),
}

use crate::core::codecs::block_tree::lucene90_block_tree_terms_reader::{
  OUTPUT_FLAG_HAS_TERMS, OUTPUT_FLAG_IS_FLOOR,
};
use crate::core::util::iterator::IteratorExt;

/// Recommended minimum number of entries per block for the block tree terms writer.
pub(crate) const DEFAULT_MIN_BLOCK_SIZE: i32 = 25;
/// Recommended maximum number of entries per block for the block tree terms writer.
pub(crate) const DEFAULT_MAX_BLOCK_SIZE: i32 = 48;

pub fn encode_output(fp: i64, has_terms: bool, is_floor: bool) -> i64 {
  debug_assert!(fp < (1i64 << 62));
  (fp << 2)
    | if has_terms {
      OUTPUT_FLAG_HAS_TERMS as i64
    } else {
      0
    }
    | if is_floor {
      OUTPUT_FLAG_IS_FLOOR as i64
    } else {
      0
    }
}
/// Writes a nonnegative `i64` in variable-length form, most significant
/// seven-bit group first. `field_reader::read_msb_vlong` reverses the encoding.
/// Crate visibility allows the encoding to be tested directly.
pub(crate) fn write_msb_vlong<DO>(out: &mut DO, mut l: i64) -> Result<()>
where
  DO: DataOutput,
{
  debug_assert!(l >= 0);
  // Keep padding zeros in the leading group to increase output-prefix sharing.
  // For example, 0x7FFF becomes [0x81, 0xFF, 0x7F] instead of [0xFF, 0xFF, 0x40].
  let bits = 64 - l.leading_zeros();
  let bytes_needed = ((bits.saturating_sub(1)) / 7 + 1) as usize;
  l <<= 64 - bytes_needed * 7;
  for _ in 1..bytes_needed {
    let byte = ((l >> 57) & 0x7F) as u8 | 0x80;
    out.write_byte(byte)?;
    l <<= 7;
  }
  let last_byte = ((l >> 57) & 0x7F) as u8;
  out.write_byte(last_byte)?;
  Ok(())
}
