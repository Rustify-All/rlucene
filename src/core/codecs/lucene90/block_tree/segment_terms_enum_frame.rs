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
use crate::core::codecs::block_term_state::{BlockTermState, TermStateEnum};
use crate::core::codecs::block_tree::field_reader::FieldReader;
use crate::core::codecs::block_tree::floor_data::FloorData;
use crate::core::codecs::block_tree::segment_terms_enum::SegmentTermsEnum;
use crate::core::codecs::lucene90::block_tree::compression_algorithm::CompressionAlgorithm;
use crate::core::codecs::lucene90::block_tree::segment_terms_enum::OutputAccumulator;
use crate::core::codecs::postings_reader_base::PostingsReaderBase;
use crate::core::index::BytesRef;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::terms_enum::SeekStatus;
use crate::core::store::{ByteArrayDataInput, DataInput, IndexInput};
use crate::core::util::access::ByteSource;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::{ToInt, TryIntoInt};

pub struct SegmentTermsEnumFrame<S = TermStateEnum> {
  /// Stack ordinal, or -1 for the static frame.
  pub(crate) ord: i32,

  pub(crate) has_terms: bool,
  pub(crate) has_terms_orig: bool,
  pub(crate) is_floor: bool,

  pub(crate) arc: Option<usize>,

  /// File pointer to the selected block in the terms dictionary.
  pub(crate) fp: usize,
  // Rewinding returns to the first block for this prefix.
  pub(crate) fp_orig: usize,
  // The next block in a floor group starts at the end of the current one.
  pub(crate) fp_end: usize,
  pub(crate) total_suffix_bytes: i64, // for stats
  pub(crate) suffixes_reader: ByteArrayDataInput<Vec<u8>>,

  pub(crate) suffix_lengths_reader: ByteArrayDataInput<Vec<u8>>,
  pub(crate) stats_singleton_run_length: i32,
  pub(crate) stats_reader: ByteArrayDataInput<Vec<u8>>,

  pub(crate) rewind_pos: usize,
  pub(crate) floor_data_reader: ByteArrayDataInput<FloorData>,

  // Length of prefix shared by all terms in this block
  pub(crate) prefix_length: usize,

  // Number of entries (term or sub-block) in this block
  pub(crate) ent_count: i32,

  // Index of the next entry, or -1 if the block has not been loaded.
  pub(crate) next_ent: i32,

  // True for an ordinary block or the last block in a floor group.
  pub(crate) is_last_in_floor: bool,

  // True if all entries are terms
  pub(crate) is_leaf_block: bool,

  // All encoded suffix-length bytes are identical. In a leaf this permits
  // direct access to any term by multiplying its ordinal by the suffix length.
  pub(crate) all_equal: bool,

  pub(crate) last_sub_fp: Option<usize>,

  pub(crate) next_floor_label: i32,
  pub(crate) num_follow_floor_blocks: i32,

  // Number of terms whose metadata has been decoded in this block.
  // Scanning suffixes can advance the term ordinal without changing
  // this count. A statistics or postings request closes the gap.
  pub(crate) meta_data_upto: i32,

  pub(crate) state: S,

  // Postings metadata, consumed in term order independently of the suffixes.
  pub(crate) bytes_reader: ByteArrayDataInput<Vec<u8>>,

  start_byte_pos: usize,
  suffix_length: usize,
  sub_code: i64,
  pub(crate) compression_alg: CompressionAlgorithm,
}
impl<S> SegmentTermsEnumFrame<S> {
  pub fn new<I, P>(ord: i32, fr: &FieldReader<I, P>) -> Result<Self>
  where
    I: IndexInput,
    P: PostingsReaderBase,
    P::TermState: Into<S>,
  {
    let mut state: P::TermState = fr
      .parent
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("block-tree terms reader is missing"))?
      .postings_reader
      .new_term_state()?;
    state.as_mut().total_term_freq = -1;
    let state = <P::TermState as Into<S>>::into(state);
    let suffix_bytes = Vec::new();
    let suffixes_reader = ByteArrayDataInput::with_bytes(suffix_bytes);
    let suffix_length_bytes = Vec::new();
    let suffix_lengths_reader = ByteArrayDataInput::with_bytes(suffix_length_bytes);
    let stat_bytes = Vec::new();
    let stats_reader = ByteArrayDataInput::with_bytes(stat_bytes);
    let bytes = Vec::new();
    let bytes_reader = ByteArrayDataInput::with_bytes(bytes);
    Ok(Self {
      ord,
      state,

      arc: None,
      has_terms: false,
      has_terms_orig: false,
      is_floor: false,

      fp: 0,
      fp_orig: 0,
      fp_end: 0,
      total_suffix_bytes: 0,

      suffixes_reader,

      suffix_lengths_reader,

      stats_singleton_run_length: 0,
      stats_reader,

      rewind_pos: 0,
      floor_data_reader: ByteArrayDataInput::with_bytes(FloorData::Empty),

      prefix_length: 0,
      ent_count: 0,
      next_ent: 0,

      is_last_in_floor: false,
      is_leaf_block: false,
      all_equal: false,

      last_sub_fp: Some(0),
      next_floor_label: 0,
      num_follow_floor_blocks: 0,

      meta_data_upto: 0,

      bytes_reader,
      start_byte_pos: 0,
      suffix_length: 0,
      sub_code: 0,
      compression_alg: CompressionAlgorithm::NoCompression,
    })
  }
  pub(crate) fn get_term_block_ord<F>(&self, get_state: F) -> Result<i32>
  where
    F: for<'a> FnOnce(&'a S) -> Result<&'a BlockTermState>,
  {
    // Every leaf entry is a term. Mixed blocks must exclude child pointers
    // when counting terms for metadata decoding.
    if self.is_leaf_block {
      Ok(self.next_ent)
    } else {
      Ok(get_state(&self.state)?.term_block_ord)
    }
  }
}

impl<S> SegmentTermsEnumFrame<S>
where
  S: AsRef<BlockTermState> + AsMut<BlockTermState>,
{
  pub(crate) fn set_floor_data(&mut self, output_accumulator: &OutputAccumulator) -> Result<()> {
    output_accumulator.set_floor_data(&mut self.floor_data_reader);
    debug_assert!(self.floor_data_reader.get_position() <= i32::MAX as usize);
    self.rewind_pos = self.floor_data_reader.get_position();
    self.num_follow_floor_blocks = self.floor_data_reader.read_vint()?;
    self.next_floor_label = self.floor_data_reader.read_byte()? as i32;
    Ok(())
  }

  pub(crate) fn load_next_floor_block<I, P>(
    frame_idx: usize,
    ste: &mut SegmentTermsEnum<I, P>,
  ) -> Result<bool>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
  {
    let frame = &mut ste.stack[frame_idx];
    debug_assert!(
      frame.arc.is_none() || frame.is_floor,
      "arc= {:?} isFloor={}",
      frame.arc,
      frame.is_floor
    );

    // Floor blocks sharing a prefix are contiguous on disk.
    frame.fp = frame.fp_end;
    frame.next_ent = -1;

    Self::load_block(frame_idx, ste)
  }
  pub(crate) fn prefetch_block<I, P>(
    frame_idx: usize,
    ste: &mut SegmentTermsEnum<I, P>,
  ) -> Result<()>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
  {
    let (next_ent, fp) = {
      let frame = &ste.stack[frame_idx];
      (frame.next_ent, frame.fp)
    };
    if next_ent != -1 {
      // Already loaded
      return Ok(());
    }

    // Defer cloning the dictionary input. A saved term state already suffices
    // for statistics and postings.
    ste.init_index_input()?;

    // TODO: Can we determine the block size in advance? For now, prefetch the
    // first byte to request the page containing the start of the block.
    ste
      .input
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("segment terms input is not initialized"))?
      .prefetch(fp, 1)?;
    Ok(())
  }
  /// Loads a block and its suffixes, leaving statistics and postings metadata
  /// encoded in separate buffers. Multi-term queries and spelling corrections
  /// can scan term bytes without decoding document frequencies, total term
  /// frequencies or file offsets for postings and positions.
  ///
  /// Returns whether the block contains only terms.
  pub(crate) fn load_block<I, P>(
    frame_index: usize,
    ste: &mut SegmentTermsEnum<I, P>,
  ) -> Result<bool>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
  {
    // As with prefetch, clone only when a dictionary block is needed.
    ste.init_index_input()?;
    // Load suffix data now and leave postings metadata encoded until it is requested. A seek
    // satisfied from a saved term state may never need a dictionary input.
    let frame = &mut ste.stack[frame_index];

    if frame.next_ent != -1 {
      return Ok(frame.is_leaf_block); // already loaded
    }

    let input = ste
      .input
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("segment terms input is not initialized"))?;

    input.seek(frame.fp)?;
    let code = input.read_vint()?;
    frame.ent_count = ((code as u32) >> 1) as i32;
    debug_assert!(frame.ent_count > 0);
    frame.is_last_in_floor = (code & 1) != 0;

    debug_assert!(
      frame.arc.is_none() || frame.is_last_in_floor || frame.is_floor,
      "fp={} arc={:?} is_floor={} is_last_in_floor={}",
      frame.fp,
      frame.arc,
      frame.is_floor,
      frame.is_last_in_floor
    );
    let start_suffix_fp = input.get_file_pointer()?;
    // The suffix header packs the uncompressed byte count, leaf flag and
    // compression algorithm into one variable-length integer.
    let code_l = input.read_vlong()?;
    frame.is_leaf_block = (code_l & 0x04) != 0;
    let num_suffix_bytes = ((code_l as u64) >> 3) as i32;
    let suffix_length = num_suffix_bytes as usize;

    if frame.suffixes_reader.bytes.len() < suffix_length {
      ArrayUtil::grow_no_copy(&mut frame.suffixes_reader.bytes, suffix_length, || 0)?;
    }

    let alg_code = (code_l & 0x03) as u8;
    frame.compression_alg = match CompressionAlgorithm::by_code(alg_code) {
      Ok(alg) => alg,
      Err(e) => {
        let mut error = LuceneError::corrupt_index(format!("{e} (resource={input})"));
        error.add_suppressed(e);
        return Err(error);
      },
    };

    frame
      .compression_alg
      .read(input, &mut frame.suffixes_reader.bytes, num_suffix_bytes)?;
    frame.suffixes_reader.reset_meta(0, suffix_length);

    // TODO: A table of suffix offsets could allow binary search even for
    // variable-length suffixes, which currently require a linear scan.
    let num_suffix_length_bytes = input.read_vint()?;
    debug_assert!(num_suffix_length_bytes >= 0);
    let mut num_suffix_length_bytes = num_suffix_length_bytes as usize;
    frame.all_equal = (num_suffix_length_bytes & 0x01) != 0;
    num_suffix_length_bytes >>= 1;
    if frame.suffix_lengths_reader.bytes.len() < num_suffix_length_bytes {
      ArrayUtil::grow_no_copy(
        &mut frame.suffix_lengths_reader.bytes,
        num_suffix_length_bytes,
        || 0,
      )?;
    }

    if frame.all_equal {
      // Expand the repeated byte for the sequential length decoder.
      let fill_byte = input.read_byte()?;
      frame.suffix_lengths_reader.bytes[..num_suffix_length_bytes].fill(fill_byte);
    } else {
      input.read_bytes(
        &mut frame.suffix_lengths_reader.bytes,
        0,
        num_suffix_length_bytes,
      )?;
    }

    frame
      .suffix_lengths_reader
      .reset_meta(0, num_suffix_length_bytes);
    frame.total_suffix_bytes = (input.get_file_pointer()? - start_suffix_fp) as i64;

    // Keep statistics encoded until a term's metadata is requested.
    let mut num_bytes = input.read_vint()?.try_convert()?;
    if frame.stats_reader.bytes.len() < num_bytes {
      ArrayUtil::grow_no_copy(&mut frame.stats_reader.bytes, num_bytes, || 0)?;
    }
    input.read_bytes(&mut frame.stats_reader.bytes, 0, num_bytes)?;
    frame.stats_reader.reset_meta(0, num_bytes);
    frame.stats_singleton_run_length = 0;
    frame.meta_data_upto = 0;

    frame.state.as_mut().term_block_ord = 0;
    frame.next_ent = 0;
    frame.last_sub_fp = None;
    // TODO: Blocks containing only child pointers have no postings metadata.
    // They are rare, so skipping this read may save little.
    num_bytes = input.read_vint()?.try_convert()?;
    if frame.bytes_reader.bytes.len() < num_bytes {
      ArrayUtil::grow_no_copy(&mut frame.bytes_reader.bytes, num_bytes, || 0)?;
    }
    input.read_bytes(&mut frame.bytes_reader.bytes, 0, num_bytes)?;
    frame.bytes_reader.reset_meta(0, num_bytes);

    // Sequential iteration can step directly to the next block of this floor group.
    frame.fp_end = input.get_file_pointer()?;

    Ok(frame.is_leaf_block)
  }
  pub(crate) fn rewind(&mut self) -> Result<()> {
    // Force a reload, restore the original flags and resume at the first floor label.
    self.fp = self.fp_orig;
    self.next_ent = -1;
    self.has_terms = self.has_terms_orig;

    if self.is_floor {
      self.floor_data_reader.set_position(self.rewind_pos);
      self.num_follow_floor_blocks = self.floor_data_reader.read_vint()?;
      debug_assert!(self.num_follow_floor_blocks > 0);
      self.next_floor_label = self.floor_data_reader.read_byte()? as i32;
    }

    Ok(())
  }
  /// Decodes the next entry and returns `true` for a child block.
  pub fn next<I, P>(frame_idx: usize, ste: &mut SegmentTermsEnum<I, P>) -> Result<bool>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
  {
    let frame = &mut ste.stack[frame_idx];
    if frame.is_leaf_block {
      Self::next_leaf(frame_idx, ste)?;
      Ok(false)
    } else {
      Self::next_non_leaf(frame_idx, ste)
    }
  }
  pub fn next_leaf<I, P>(frame_idx: usize, ste: &mut SegmentTermsEnum<I, P>) -> Result<()>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
  {
    let frame = &mut ste.stack[frame_idx];
    debug_assert!(
      frame.next_ent != -1 && frame.next_ent < frame.ent_count,
      "next_ent={} ent_count={} fp={}",
      frame.next_ent,
      frame.ent_count,
      frame.fp
    );

    frame.next_ent += 1;
    frame.suffix_length = frame.suffix_lengths_reader.read_vint()?.try_convert()?;
    debug_assert!(frame.suffixes_reader.get_position() <= i32::MAX as usize);
    frame.start_byte_pos = frame.suffixes_reader.get_position();

    let term_len = frame.prefix_length + frame.suffix_length;
    ste.term.set_length(term_len);
    let len = ste.term.length();
    ste.term.grow(len)?;

    frame.suffixes_reader.read_bytes(
      ste.term.get_bytes_mut_ref().bytes.as_mut(),
      frame.prefix_length,
      frame.suffix_length,
    )?;

    ste.term_exists = true;
    Ok(())
  }
  pub(crate) fn next_non_leaf<I, P>(
    frame_idx: usize,
    ste: &mut SegmentTermsEnum<I, P>,
  ) -> Result<bool>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
  {
    loop {
      let v = {
        let frame = &mut ste.stack[frame_idx];
        frame.next_ent == frame.ent_count
      };

      if v {
        debug_assert!({
          let frame = &mut ste.stack[frame_idx];
          frame.arc.is_none() || (frame.is_floor && !frame.is_last_in_floor)
        });

        // The next floor block can be a leaf even when the current one is mixed.
        let is_leaf_block = Self::load_next_floor_block(frame_idx, ste)?;

        if is_leaf_block {
          Self::next_leaf(frame_idx, ste)?;
          return Ok(false);
        } else {
          continue;
        }
      }
      let frame = &mut ste.stack[frame_idx];
      debug_assert!(
        frame.next_ent != -1 && frame.next_ent < frame.ent_count,
        "next_ent={} ent_count={} fp={}",
        frame.next_ent,
        frame.ent_count,
        frame.fp
      );

      frame.next_ent += 1;

      let code = frame.suffix_lengths_reader.read_vint()?;
      frame.suffix_length = ((code as u32) >> 1) as usize;
      debug_assert!(frame.suffixes_reader.get_position() <= i32::MAX as usize);
      frame.start_byte_pos = frame.suffixes_reader.get_position();

      let term_len = frame.prefix_length + frame.suffix_length;
      ste.term.set_length(term_len);
      let len = ste.term.length();
      ste.term.grow(len)?;

      frame.suffixes_reader.read_bytes(
        ste.term.get_bytes_mut_ref().bytes.as_mut(),
        frame.prefix_length,
        frame.suffix_length,
      )?;

      return if (code & 1) == 0 {
        // Only ordinary terms advance the ordinal used for metadata decoding.
        ste.term_exists = true;
        frame.sub_code = 0;
        frame.state.as_mut().term_block_ord += 1;
        Ok(false)
      } else {
        // Convert the backward delta to an absolute child block pointer.
        ste.term_exists = false;
        frame.sub_code = frame.suffix_lengths_reader.read_vlong()?;
        frame.last_sub_fp = Some((frame.fp as i64 - frame.sub_code) as usize);
        Ok(true)
      };
    }
  }
  /// Finds the parent's floor block for the current term when returning from a child.
  pub fn scan_to_floor_frame<I, P>(frame_idx: usize, ste: &mut SegmentTermsEnum<I, P>) -> Result<()>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
  {
    Self::scan_to_floor_frame_with_target(frame_idx, &BytesRef::<Vec<u8>>::new(), ste, false)
  }
  /// Chooses a floor block by the first byte after the shared prefix. Use the
  /// explicit target for a seek and the current term for sequential iteration.
  pub fn scan_to_floor_frame_with_target<I, P, BS>(
    frame_idx: usize,
    target: &BytesRef<BS>,
    ste: &mut SegmentTermsEnum<I, P>,
    use_target: bool,
  ) -> Result<()>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
    BS: ByteSource,
  {
    let frame = &mut ste.stack[frame_idx];
    let target = if use_target {
      target.as_byte_slice()
    } else {
      ste.term.get_bytes_ref().as_byte_slice()
    };
    if !frame.is_floor || target.len() <= frame.prefix_length {
      return Ok(());
    }

    // The next label is the lower bound of the following block. An empty
    // suffix belongs to the first block and was handled by the return above.
    let target_label = target[frame.prefix_length] as i32;

    if target_label < frame.next_floor_label {
      return Ok(());
    }

    debug_assert!(frame.num_follow_floor_blocks != 0);

    let mut new_fp;

    // TODO: Measure typical floor group sizes before storing an array of
    // labels and pointers for binary search in place of this forward scan.
    loop {
      let code = frame.floor_data_reader.read_vlong()?;
      // Each offset is relative to the first floor block. The low bit says
      // whether this block has terms of its own.
      new_fp = (frame.fp_orig as i64 + ((code as u64) >> 1) as i64) as usize;
      frame.has_terms = (code & 1) != 0;

      frame.is_last_in_floor = frame.num_follow_floor_blocks == 1;
      frame.num_follow_floor_blocks -= 1;

      if frame.is_last_in_floor {
        // A sentinel above every possible byte keeps later seeks in this block.
        frame.next_floor_label = 256;
        break;
      } else {
        frame.next_floor_label = frame.floor_data_reader.read_byte()? as i32;
        if target_label < frame.next_floor_label {
          break;
        }
      }
    }

    if new_fp != frame.fp {
      // Changing the file pointer invalidates the loaded entries.
      frame.next_ent = -1;
      frame.fp = new_fp;
    }

    Ok(())
  }

  /// Decodes statistics and postings metadata through the current term on demand.
  /// The first term in a block uses absolute metadata. Subsequent entries use
  /// deltas, so a seek must decode intervening terms in order.
  pub fn decode_meta_data<'a, const STATIC: bool, I, P>(
    frame_idx: usize,
    ste: &'a mut SegmentTermsEnum<I, P>,
  ) -> Result<&'a BlockTermState>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
    S: 'a,
  {
    if STATIC {
      // A saved term state normally already holds the requested metadata.
      let frame = &mut ste.static_frame;
      let limit = frame.get_term_block_ord(TermStateEnum::get_block_term_state)?;
      let mut absolute = frame.meta_data_upto == 0;
      debug_assert!(limit > 0);

      while frame.meta_data_upto < limit {
        let state = frame.state.get_block_term_state_mut()?;

        if frame.stats_singleton_run_length > 0 {
          state.doc_freq = 1;
          state.total_term_freq = 1;
          frame.stats_singleton_run_length -= 1;
        } else {
          let token = frame.stats_reader.read_vint()?;
          if (token & 1) == 1 {
            state.doc_freq = 1;
            state.total_term_freq = 1;
            frame.stats_singleton_run_length = (token as u32 >> 1) as i32;
          } else {
            state.doc_freq = (token as u32 >> 1) as i32;
            if *ste.fr.field_info.get_index_options() == IndexOptions::Docs {
              state.total_term_freq = state.doc_freq as i64;
            } else {
              state.total_term_freq = state.doc_freq as i64 + frame.stats_reader.read_vlong()?;
            }
          }
        }

        ste
          .fr
          .parent
          .as_ref()
          .ok_or_else(|| LuceneError::illegal_state("block-tree terms reader is missing"))?
          .postings_reader
          .decode_term(
            &mut frame.bytes_reader,
            &ste.fr.field_info,
            &mut frame.state,
            absolute,
          )?;

        frame.meta_data_upto += 1;
        absolute = false;
      }

      let state = frame.state.get_block_term_state_mut()?;
      state.term_block_ord = frame.meta_data_upto;

      Ok(state)
    } else {
      let frame = &mut ste.stack[frame_idx];
      let limit = frame.get_term_block_ord(|state| Ok(state.as_ref()))?;
      let mut absolute = frame.meta_data_upto == 0;
      debug_assert!(limit > 0);

      // TODO: Allow a direct jump to a term ordinal. Bulk decoding document
      // frequencies could let us skip a run of statistics in one step.
      // TODO: Decode statistics independently so frequency-only requests can
      // avoid decoding the postings metadata.
      while frame.meta_data_upto < limit {
        let state = frame.state.as_mut();

        if frame.stats_singleton_run_length > 0 {
          // The initial run token already supplied the length of this singleton run.
          state.doc_freq = 1;
          state.total_term_freq = 1;
          frame.stats_singleton_run_length -= 1;
        } else {
          let token = frame.stats_reader.read_vint()?;
          if (token & 1) == 1 {
            // The high bits count the remaining singletons after this term.
            state.doc_freq = 1;
            state.total_term_freq = 1;
            frame.stats_singleton_run_length = (token as u32 >> 1) as i32;
          } else {
            state.doc_freq = (token as u32 >> 1) as i32;
            if *ste.fr.field_info.get_index_options() == IndexOptions::Docs {
              state.total_term_freq = state.doc_freq as i64;
            } else {
              // Frequencies are stored as the excess over the document count.
              state.total_term_freq = state.doc_freq as i64 + frame.stats_reader.read_vlong()?;
            }
          }
        }

        // The postings codec interprets the remaining per-term data.
        ste
          .fr
          .parent
          .as_ref()
          .ok_or_else(|| LuceneError::illegal_state("block-tree terms reader is missing"))?
          .postings_reader
          .decode_term(
            &mut frame.bytes_reader,
            &ste.fr.field_info,
            &mut frame.state,
            absolute,
          )?;

        frame.meta_data_upto += 1;
        absolute = false;
      }

      let state = frame.state.as_mut();
      state.term_block_ord = frame.meta_data_upto;

      Ok(state)
    }
  }

  /// Checks the target's shared prefix for debug assertions.
  fn prefix_matches<I, P, BS>(
    frame_idx: usize,
    target: &BytesRef<BS>,
    ste: &SegmentTermsEnum<I, P>,
  ) -> bool
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
    BS: ByteSource,
  {
    let frame = &ste.stack[frame_idx];
    for byte_pos in 0..frame.prefix_length {
      if target.as_byte_slice()[byte_pos] != ste.term.byte_at(byte_pos) {
        return false;
      }
    }
    true
  }
  /// Scans past the child at `sub_fp` when `next` resumes in the parent block.
  /// Leaves `start_byte_pos` and `suffix_length` unchanged.
  pub fn scan_to_sub_block<I, P>(
    frame_idx: usize,
    sub_fp: usize,
    ste: &mut SegmentTermsEnum<I, P>,
  ) -> Result<()>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
  {
    let frame = &mut ste.stack[frame_idx];
    debug_assert!(!frame.is_leaf_block);
    if frame.last_sub_fp == Some(sub_fp) {
      return Ok(());
    }

    debug_assert!(sub_fp < frame.fp, "fp={} sub_fp={}", frame.fp, sub_fp);
    // While returning to the parent, scan for the child's backward file offset without
    // materializing the term suffix.
    let target_sub_code = frame.fp as i64 - sub_fp as i64;

    loop {
      debug_assert!(frame.next_ent < frame.ent_count);
      frame.next_ent += 1;

      let code = frame.suffix_lengths_reader.read_vint()?;
      frame
        .suffixes_reader
        .skip_bytes((code as u64 >> 1) as i64)?;

      if (code & 1) != 0 {
        let sub_code = frame.suffix_lengths_reader.read_vlong()?;
        if target_sub_code == sub_code {
          frame.last_sub_fp = Some(sub_fp);
          return Ok(());
        }
      } else {
        frame.state.as_mut().term_block_ord += 1;
      }
    }
  }
  /// Finds a term within the block, updating `start_byte_pos` and `suffix_length`
  /// for the selected entry. `SeekStatus::End` means the block is exhausted.
  /// The caller advances to the next frame for a ceiling seek.
  pub(crate) fn scan_to_term<I, P, BS>(
    frame_idx: usize,
    target: &BytesRef<BS>,
    exact_only: bool,
    ste: &mut SegmentTermsEnum<I, P>,
  ) -> Result<SeekStatus>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
    BS: ByteSource,
  {
    let frame = &mut ste.stack[frame_idx];
    // The prefix already matches. Binary search requires a leaf whose
    // length stream uses the repeated-byte encoding. Scan other leaves
    // and all blocks containing child pointers in entry order.
    if frame.is_leaf_block {
      if frame.all_equal {
        Self::binary_search_term_leaf(frame_idx, target, exact_only, ste)
      } else {
        Self::scan_to_term_leaf(frame_idx, target, exact_only, ste)
      }
    } else {
      Self::scan_to_term_non_leaf(frame_idx, target, exact_only, ste)
    }
  }
  /// Scans a leaf with a matching prefix when the suffix lengths are
  /// stored explicitly. Even equal lengths can use multiple VInt bytes.
  pub fn scan_to_term_leaf<I, P, BS>(
    frame_idx: usize,
    target: &BytesRef<BS>,
    exact_only: bool,
    ste: &mut SegmentTermsEnum<I, P>,
  ) -> Result<SeekStatus>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
    BS: ByteSource,
  {
    {
      let frame = &mut ste.stack[frame_idx];
      debug_assert!(frame.next_ent != -1);
      ste.term_exists = true;
      frame.sub_code = 0;

      if frame.next_ent == frame.ent_count {
        if exact_only {
          Self::fill_term(frame_idx, ste)?;
        }
        return Ok(SeekStatus::End);
      }
    }

    debug_assert!(Self::prefix_matches(frame_idx, target, ste));

    // Visit the remaining terms in order, leaving the prefix in the term buffer.
    loop {
      let frame = &mut ste.stack[frame_idx];
      frame.next_ent += 1;
      frame.suffix_length = frame.suffix_lengths_reader.read_vint()?.try_convert()?;
      debug_assert!(frame.suffixes_reader.get_position() <= i32::MAX as usize);
      frame.start_byte_pos = frame.suffixes_reader.get_position();
      frame
        .suffixes_reader
        .skip_bytes(frame.suffix_length as i64)?;

      let suffix_start = frame.start_byte_pos;
      let suffix_end = suffix_start + frame.suffix_length;

      // Compare the suffix in place. Only copy it when the scan stops.
      let cmp = frame.suffixes_reader.bytes[suffix_start..suffix_end]
        .cmp(&target.as_byte_slice()[frame.prefix_length..])
        .to_int();

      if cmp < 0 {
        // This entry precedes the target. Keep scanning.
      } else if cmp > 0 {
        // The first greater term is the ceiling of the missing target.
        Self::fill_term(frame_idx, ste)?;
        return Ok(SeekStatus::NotFound);
      } else {
        // A matching suffix identifies a term. The index would have directed
        // us into the child if this prefix identified a sub-block.
        Self::fill_term(frame_idx, ste)?;
        return Ok(SeekStatus::Found);
      }
      if frame.next_ent >= frame.ent_count {
        break;
      }
    }
    // A target can sort between this block and the next one. For example,
    // `foozzz` selects the `foo` block but follows its last term `fooz` and
    // precedes the next block's first term `fop`.
    if exact_only {
      Self::fill_term(frame_idx, ste)?;
    }
    // TODO: Consider handling the move to the next frame here for ceiling seeks.
    Ok(SeekStatus::End)
  }

  /// Binary-searches a leaf with a matching prefix and fixed-length suffixes.
  pub fn binary_search_term_leaf<I, P, BS>(
    frame_idx: usize,
    target: &BytesRef<BS>,
    exact_only: bool,
    ste: &mut SegmentTermsEnum<I, P>,
  ) -> Result<SeekStatus>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
    BS: ByteSource,
  {
    {
      let frame = &mut ste.stack[frame_idx];
      debug_assert!(frame.next_ent != -1);
      ste.term_exists = true;
      frame.sub_code = 0;

      if frame.next_ent == frame.ent_count {
        if exact_only {
          Self::fill_term(frame_idx, ste)?;
        }
        return Ok(SeekStatus::End);
      }
    }

    debug_assert!(Self::prefix_matches(frame_idx, target, ste));
    let frame = &mut ste.stack[frame_idx];

    frame.suffix_length = frame.suffix_lengths_reader.read_vint()?.try_convert()?;

    // TODO: An unequal target length rules out an exact match, but any early
    // exit must preserve the position and status returned by `scan_to_term_leaf`.
    let mut start = frame.next_ent;
    let mut end = frame.ent_count - 1;
    let mut cmp = 0;

    // Equal widths allow direct access to each candidate suffix.
    while start <= end {
      let mid = ((start + end) as u32 >> 1) as i32;
      frame.next_ent = mid + 1;
      frame.start_byte_pos = mid as usize * frame.suffix_length;

      let suffix_start = frame.start_byte_pos;
      let suffix_end = suffix_start + frame.suffix_length;

      cmp = frame.suffixes_reader.bytes[suffix_start..suffix_end]
        .cmp(&target.as_byte_slice()[frame.prefix_length..])
        .to_int();

      if cmp < 0 {
        start = mid + 1;
      } else if cmp > 0 {
        end = mid - 1;
      } else {
        // Exact match. Leave the suffix reader ready for sequential iteration.
        frame
          .suffixes_reader
          .set_position(frame.start_byte_pos + frame.suffix_length);
        Self::fill_term(frame_idx, ste)?;
        return Ok(SeekStatus::Found);
      }
    }
    // As in a linear scan, the target may fall between blocks. For example,
    // `foozzz` can follow the last term `fooz` and precede the next block's `fop`.
    let seek_status;

    if end < frame.ent_count - 1 {
      seek_status = SeekStatus::NotFound;
      // If the last probe was below the target, advance to the first greater term.
      if cmp < 0 {
        frame.start_byte_pos += frame.suffix_length;
        frame.next_ent += 1;
      }
      frame
        .suffixes_reader
        .set_position(frame.start_byte_pos + frame.suffix_length);
      Self::fill_term(frame_idx, ste)?;
    } else {
      // The caller of a ceiling seek must continue into the next frame.
      seek_status = SeekStatus::End;
      frame
        .suffixes_reader
        .set_position(frame.start_byte_pos + frame.suffix_length);
      if exact_only {
        Self::fill_term(frame_idx, ste)?;
      }
    }

    Ok(seek_status)
  }
  /// Scans terms and child prefixes in a mixed block whose prefix matches the target.
  pub fn scan_to_term_non_leaf<I, P, BS>(
    frame_idx: usize,
    target: &BytesRef<BS>,
    exact_only: bool,
    ste: &mut SegmentTermsEnum<I, P>,
  ) -> Result<SeekStatus>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
    BS: ByteSource,
  {
    debug_assert!({
      let frame = &mut ste.stack[frame_idx];
      frame.next_ent != -1
    });

    let v = {
      let frame = &mut ste.stack[frame_idx];
      frame.next_ent == frame.ent_count
    };
    if v {
      if exact_only {
        Self::fill_term(frame_idx, ste)?;
        let frame = &mut ste.stack[frame_idx];
        ste.term_exists = frame.sub_code == 0;
      }
      return Ok(SeekStatus::End);
    }
    debug_assert!(Self::prefix_matches(frame_idx, target, ste));
    // Each entry encodes a suffix and a tag distinguishing terms from children.
    while {
      let frame = &mut ste.stack[frame_idx];
      frame.next_ent < frame.ent_count
    } {
      let cmp = {
        let frame = &mut ste.stack[frame_idx];
        frame.next_ent += 1;
        let code = frame.suffix_lengths_reader.read_vint()?;
        frame.suffix_length = (code as u32 >> 1) as usize;
        debug_assert!(frame.suffixes_reader.get_position() <= i32::MAX as usize);
        frame.start_byte_pos = frame.suffixes_reader.get_position();
        frame
          .suffixes_reader
          .skip_bytes(frame.suffix_length as i64)?;

        let exists = {
          ste.term_exists = (code & 1) == 0;
          ste.term_exists
        };
        if exists {
          frame.state.as_mut().term_block_ord += 1;
          frame.sub_code = 0;
        } else {
          frame.sub_code = frame.suffix_lengths_reader.read_vlong()?;
          frame.last_sub_fp = Some((frame.fp as i64 - frame.sub_code) as usize);
        }

        // Compare directly against the suffix because the prefix already matches.
        let suffix_start = frame.start_byte_pos;
        let suffix_end = suffix_start + frame.suffix_length;

        frame.suffixes_reader.bytes[suffix_start..suffix_end]
          .cmp(&target.as_byte_slice()[frame.prefix_length..])
          .to_int()
      };

      if cmp < 0 {
        // This entry precedes the target. Keep scanning.
      } else if cmp > 0 {
        // This entry sorts after the target, so an exact match is impossible.
        Self::fill_term(frame_idx, ste)?;
        if !exact_only && !ste.term_exists {
          // A ceiling seek must return an actual term. Follow the first child
          // at each level until the smallest term in this subtree is reached.
          let last_sub_fp = {
            let current_frame = &mut ste.stack[ste.current_frame_idx];
            current_frame
              .last_sub_fp
              .ok_or_else(|| LuceneError::illegal_state("term block has no current sub-block"))?
          };
          let frame = &mut ste.stack[frame_idx];
          let prefix_len = frame.prefix_length + frame.suffix_length;
          let mut current_frame_idx = ste.push_frame(None, last_sub_fp, prefix_len)?;
          ste.current_frame_idx = current_frame_idx;

          Self::load_block(current_frame_idx, ste)?;
          while Self::next(current_frame_idx, ste)? {
            let last_sub_fp = {
              let current_frame = &mut ste.stack[ste.current_frame_idx];
              current_frame
                .last_sub_fp
                .ok_or_else(|| LuceneError::illegal_state("term block has no current sub-block"))?
            };

            let next_prefix = ste.term.length();
            current_frame_idx = ste.push_frame(None, last_sub_fp, next_prefix)?;
            ste.current_frame_idx = current_frame_idx;
            Self::load_block(current_frame_idx, ste)?;
          }
        }

        return Ok(SeekStatus::NotFound);
      } else {
        // This exact match is a term. The FST would already have followed a matching child prefix.
        debug_assert!(ste.term_exists);
        Self::fill_term(frame_idx, ste)?;
        return Ok(SeekStatus::Found);
      }
    }
    // The last entry may precede the target even though the prefix matches.
    // For `foozzz` after `fooz`, the ceiling may be `fop` in the next block.
    // As for a leaf, the caller advances to that block for a ceiling seek.
    if exact_only {
      Self::fill_term(frame_idx, ste)?;
    }

    Ok(SeekStatus::End)
  }
  pub(crate) fn fill_term<I, P>(frame_idx: usize, ste: &mut SegmentTermsEnum<I, P>) -> Result<()>
  where
    I: IndexInput,
    P: PostingsReaderBase<TermState = S>,
  {
    let frame = &mut ste.stack[frame_idx];
    let term_length = frame.prefix_length + frame.suffix_length;
    ste.term.set_length(term_length);
    ste.term.grow(term_length)?;

    let dest: &mut [u8] = ste.term.get_bytes_mut_ref().bytes.as_mut();
    let src = &frame.suffixes_reader.bytes;
    let start = frame.start_byte_pos;
    let end = start + frame.suffix_length;
    let copy_source = &src[start..end];
    dest[frame.prefix_length..][..copy_source.len()].copy_from_slice(copy_source);
    Ok(())
  }
}
