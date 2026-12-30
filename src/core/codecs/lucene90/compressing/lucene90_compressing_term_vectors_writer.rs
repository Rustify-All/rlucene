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
use crate::core::codecs::compressing::lucene90_compressing_stored_fields_writer::BULK_MERGE_ENABLED;
use crate::core::codecs::compressing::lucene90_compressing_term_vectors_reader::Lucene90CompressingTermVectorsReader;
use crate::core::codecs::compression::compression_mode::{
  CompressionModeBase, CompressionModeEnum, CompressorEnum,
};
use crate::core::codecs::compression::compressor::Compressor;
use crate::core::codecs::compression::matching_readers::MatchingReaders;
use crate::core::codecs::lucene90::fields_index::FieldsIndex;
use crate::core::codecs::lucene90::fields_index_writer::FieldsIndexWriter;
use crate::core::codecs::term_vectors_reader::TermVectorsReader;
use crate::core::codecs::term_vectors_writer::TermVectorsWriter;
use crate::core::index::codec_reader::CodecReader;
use crate::core::index::field_info::FieldInfo;
use crate::core::index::merge_state::SharedDocMap;
use crate::core::index::merge_state::{DocMap, MergeState, MergeStateDocMap, MergeStateMeta};
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::term_vectors::{RawTermVectors, TermVectors};
use crate::core::index::{BytesRef, DocIDMerger, IndexFileNames, Sub, SubBase, of};
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::store::directory::Directory;
use crate::core::store::{
  ByteBuffersDataOutput, DataInput, DataOutput, IOContext, IndexInput, IndexOutput,
};
use crate::core::util::accountable::Accountable;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::io_utils::IOUtils;
use crate::core::util::packed::Format::Packed;
use crate::core::util::packed::abstract_block_packed_writer::AbstractBlockPackedWriter;
use crate::core::util::packed::block_packed_writer::BlockPackedWriter;
use crate::core::util::packed::direct_writer::{DirectWriter, bits_required};
use crate::core::util::packed::{PackedImpl, PackedInts, Writer};
use crate::core::util::ram_usage_estimator::size_of_vec;
use crate::core::util::{StringHelper, TryIntoInt};
use std::sync::LazyLock;

pub(crate) static FLAGS_BITS: LazyLock<i32> = LazyLock::new(|| {
  expect_invariant!(
    bits_required((POSITIONS | OFFSETS | PAYLOADS) as i64),
    "built-in term-vector flags form a fixed valid bit mask",
  )
});
/// [`TermVectorsWriter`] for [`Lucene90CompressingTermVectorsFormat`](crate::core::codecs::lucene90::compressing::lucene90_compressing_term_vectors_format::Lucene90CompressingTermVectorsFormat).
pub struct Lucene90CompressingTermVectorsWriter<D>
where
  D: Directory,
{
  index_writer: FieldsIndexWriter<D>,
  meta_stream: D::IndexOutput,
  vectors_stream: D::IndexOutput,
  closed: bool,
  compression_mode: CompressionModeEnum,
  compressor: CompressorEnum,
  chunk_size: i32,
  // number of chunks
  num_chunks: i64,
  // number of incomplete compressed blocks written
  num_dirty_chunks: i64,
  // cumulative number of docs in incomplete chunks
  num_dirty_docs: i64,

  // Number of finished documents, including those still buffered.
  num_docs: i32,
  // pending docs
  pending_docs: smallvec::SmallVec<DocData, 1>,
  // current document
  cur_doc: usize,
  // current field
  cur_field: usize,
  last_term: BytesRef<Vec<u8>>,
  field_nums: smallvec::SmallVec<i32, 4>,

  positions_buf: Vec<i32>,
  // Each pair stores the start offset and length for one occurrence with offsets.
  offsets_buf: Vec<[i32; 2]>,
  payload_lengths_buf: Vec<i32>,
  // Each finished document contributes its term suffixes followed by its payload bytes.
  term_suffixes: ByteBuffersDataOutput,
  // Accumulate payloads separately until the current document finishes.
  payload_bytes: ByteBuffersDataOutput,
  writer: AbstractBlockPackedWriter<BlockPackedWriter>,
  packed_scratch: Vec<i64>,
  // Hard limit on the number of documents in one chunk.
  max_docs_per_chunk: i32,
  scratch_buffer: ByteBuffersDataOutput,
}
impl<D> Lucene90CompressingTermVectorsWriter<D>
where
  D: Directory,
{
  #[allow(clippy::too_many_arguments)]
  pub fn new<D2>(
    directory: D,
    si: &SegmentInfo<D2>,
    segment_suffix: &str,
    context: &IOContext,
    format_name: &str,
    compression_mode: CompressionModeEnum,
    chunk_size: i32,
    max_docs_per_chunk: i32,
    block_shift: i32,
  ) -> Result<Self> {
    debug_assert!(chunk_size > 0);
    debug_assert!(max_docs_per_chunk > 0);

    let segment = &si.name;
    let compressor = compression_mode.new_compressor();
    let term_suffixes = ByteBuffersDataOutput::new_resettable_instance();
    let payload_bytes = ByteBuffersDataOutput::new_resettable_instance();
    let scratch_buffer = ByteBuffersDataOutput::new_resettable_instance();
    let last_term = BytesRef::with_capacity(ArrayUtil::oversize(30, 1)?)?;

    let mut directory = Some(directory);
    let mut meta_stream = None;
    let mut vectors_stream = None;
    let mut index_writer = None;
    let mut success = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<_> {
      let dir = directory
        .as_ref()
        .ok_or_else(|| LuceneError::illegal_state("directory is missing"))?;
      meta_stream = Some(IndexFileNames::with_segment_file_name(
        segment,
        segment_suffix,
        VECTORS_META_EXTENSION,
        |name| dir.create_output(name, context),
      )?);
      let meta = meta_stream
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("metadata output is missing"))?;
      CodecUtil::write_index_header(
        meta,
        VECTORS_META_CODEC_NAME,
        VERSION_CURRENT,
        si.get_id(),
        segment_suffix,
      )?;
      debug_assert_eq!(
        CodecUtil::index_header_length(VECTORS_META_CODEC_NAME, segment_suffix),
        meta.get_file_pointer()?
      );

      vectors_stream = Some(IndexFileNames::with_segment_file_name(
        segment,
        segment_suffix,
        VECTORS_EXTENSION,
        |name| dir.create_output(name, context),
      )?);
      let vectors = vectors_stream
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("term vectors output is missing"))?;
      CodecUtil::write_index_header(
        vectors,
        format_name,
        VERSION_CURRENT,
        si.get_id(),
        segment_suffix,
      )?;
      debug_assert_eq!(
        CodecUtil::index_header_length(format_name, segment_suffix),
        vectors.get_file_pointer()?
      );

      index_writer = Some(FieldsIndexWriter::new(
        directory
          .take()
          .ok_or_else(|| LuceneError::illegal_state("directory is missing"))?,
        segment,
        segment_suffix,
        VECTORS_INDEX_EXTENSION,
        VECTORS_INDEX_CODEC_NAME,
        *si.get_id(),
        block_shift,
        context.clone(),
      )?);

      meta_stream
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("metadata output is missing"))?
        .write_vint(PackedInts::VERSION_CURRENT)?;
      meta_stream
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("metadata output is missing"))?
        .write_vint(chunk_size)?;

      let writer = AbstractBlockPackedWriter::new(PACKED_BLOCK_SIZE, BlockPackedWriter)?;
      let positions_buf = Vec::new();
      let offsets_buf = Vec::new();
      let payload_lengths_buf = Vec::new();
      success = true;
      Ok((writer, positions_buf, offsets_buf, payload_lengths_buf))
    }));
    if !success {
      IOUtils::close_while_handling_exception_with(0..4, |operation| match operation {
        0 => meta_stream.as_mut().map_or(Ok(()), Closeable::close),
        1 => vectors_stream.as_mut().map_or(Ok(()), Closeable::close),
        _ => index_writer.as_mut().map_or(Ok(()), Closeable::close),
      });
    }
    let (writer, positions_buf, offsets_buf, payload_lengths_buf) = unwrap_caught_result!(result)?;
    let meta_stream =
      meta_stream.ok_or_else(|| LuceneError::illegal_state("metadata output is missing"))?;
    let vectors_stream =
      vectors_stream.ok_or_else(|| LuceneError::illegal_state("term vectors output is missing"))?;
    let index_writer =
      index_writer.ok_or_else(|| LuceneError::illegal_state("fields index writer is missing"))?;

    Ok(Self {
      index_writer,
      meta_stream,
      vectors_stream,
      closed: false,
      compression_mode,
      compressor,
      chunk_size,
      num_chunks: 0,
      num_dirty_chunks: 0,
      num_dirty_docs: 0,
      num_docs: 0,
      pending_docs: smallvec::SmallVec::new(),
      cur_doc: 0,
      cur_field: 0,
      last_term,
      field_nums: smallvec::SmallVec::new(),
      positions_buf,
      offsets_buf,
      payload_lengths_buf,
      term_suffixes,
      payload_bytes,
      writer,
      packed_scratch: Vec::new(),
      max_docs_per_chunk,
      scratch_buffer,
    })
  }
  fn add_doc_data(&mut self, num_vector_fields: i32) -> usize {
    let mut last: Option<&FieldData> = None;

    for doc in self.pending_docs.iter().rev() {
      if let Some(field) = doc.fields.last() {
        last = Some(field);
        break;
      }
    }

    let (pos_start, off_start, pay_start) = if let Some(last_field) = last {
      let total = last_field.total_positions;
      let pos_start = last_field.pos_start + if last_field.has_positions { total } else { 0 };
      let off_start = last_field.off_start + if last_field.has_offsets { total } else { 0 };
      let pay_start = last_field.pay_start + if last_field.has_payloads { total } else { 0 };
      (pos_start, off_start, pay_start)
    } else {
      (0, 0, 0)
    };

    let doc = DocData::new(num_vector_fields, pos_start, off_start, pay_start);

    let index = self.pending_docs.len();
    self.pending_docs.push(doc);
    index
  }
  fn trigger_flush(&self) -> bool {
    self.term_suffixes.size() >= self.chunk_size as usize
      || self.pending_docs.len() >= self.max_docs_per_chunk as usize
  }
  fn flush(&mut self, force: bool) -> Result<()> {
    debug_assert_ne!(force, self.trigger_flush());

    let chunk_docs = self.pending_docs.len();
    debug_assert!(chunk_docs > 0);
    debug_assert!(chunk_docs <= i32::MAX as usize);

    self.num_chunks += 1;
    if force {
      // incomplete: we had to force this flush
      self.num_dirty_chunks += 1;
      self.num_dirty_docs += chunk_docs as i64;
    }

    // write the index file
    self
      .index_writer
      .write_index(chunk_docs as i32, self.vectors_stream.get_file_pointer()?)?;

    let doc_base = self.num_docs - chunk_docs as i32;
    self.vectors_stream.write_vint(doc_base)?;

    let dirty_bit = if force { 1 } else { 0 };
    self
      .vectors_stream
      .write_vint(((chunk_docs as i32) << 1) | dirty_bit)?;
    // total number of fields of the chunk
    let total_fields = self.flush_num_fields(chunk_docs)?;

    if total_fields > 0 {
      let mut field_nums = std::mem::take(&mut self.field_nums);
      let result = (|| -> Result<()> {
        // unique field numbers (sorted)
        self.flush_field_nums(&mut field_nums)?;
        // offsets in the array of unique field numbers
        self.flush_fields(total_fields, &field_nums)?;
        // flags (does the field have positions, offsets, payloads?)
        self.flush_flags(total_fields, &field_nums)?;
        // number of terms of each field
        self.flush_num_terms(total_fields)?;
        // prefix and suffix lengths for each field
        self.flush_term_lengths()?;
        // term freqs - 1 (because termFreq is always >=1) for each term
        self.flush_term_freqs()?;
        // positions for all terms, when enabled
        self.flush_positions()?;
        // offsets for all terms, when enabled
        self.flush_offsets(&field_nums)?;
        // payload lengths for all terms, when enabled
        self.flush_payload_lengths()?;

        // Compress the buffered term suffixes and payloads through a borrowed input
        // so the compressor can read the blocks without an intermediate copy.
        let mut input = self.term_suffixes.get_data_input_ref()?;
        self
          .compressor
          .compress(&mut input, &mut self.vectors_stream)?;
        Ok(())
      })();
      self.field_nums = field_nums;
      result?;
    }

    // reset state
    self.pending_docs.clear();
    self.cur_doc = 0;
    self.cur_field = 0;
    self.term_suffixes.reset();

    Ok(())
  }

  fn flush_num_fields(&mut self, chunk_docs: usize) -> Result<i32> {
    if chunk_docs == 1 {
      let num_fields = self
        .pending_docs
        .first()
        .ok_or_else(|| LuceneError::illegal_state("pending term-vector document is missing"))?
        .num_fields;
      self.vectors_stream.write_vint(num_fields)?;
      Ok(num_fields)
    } else {
      self.writer.reset();
      let mut total_fields = 0;
      for doc in &self.pending_docs {
        self
          .writer
          .add(doc.num_fields as i64, &mut self.vectors_stream)?;
        total_fields += doc.num_fields;
      }
      self.writer.finish(&mut self.vectors_stream)?;
      Ok(total_fields)
    }
  }
  /// Populates a sorted array containing unique field numbers
  pub(crate) fn flush_field_nums(
    &mut self,
    field_nums: &mut smallvec::SmallVec<i32, 4>,
  ) -> Result<()> {
    // Insert only missing field numbers and keep the list sorted for binary search.
    field_nums.clear();
    let first_field_count = self.pending_docs.first().map_or(0, |doc| doc.fields.len());
    if field_nums.spilled() {
      field_nums.reserve(first_field_count);
    } else {
      field_nums.reserve_exact(first_field_count);
    }
    for doc in &self.pending_docs {
      for field in &doc.fields {
        if let Err(index) = field_nums.binary_search(&field.field_num) {
          field_nums.insert(index, field.field_num);
        }
      }
    }

    let num_distinct_fields = field_nums.len();
    debug_assert!(num_distinct_fields > 0);

    let max_field_num = field_nums[num_distinct_fields - 1];
    let bits_required = PackedInts::bits_required(max_field_num as i64)?;

    let token = ((num_distinct_fields - 1).min(0x07) << 5) as u8 | (bits_required as u8);
    self.vectors_stream.write_byte(token)?;

    if num_distinct_fields > 0x07 {
      self
        .vectors_stream
        .write_vint((num_distinct_fields - 1 - 0x07) as i32)?;
    }
    debug_assert!(num_distinct_fields <= i32::MAX as usize);
    let mut writer = PackedInts::get_writer_no_header(
      &mut self.vectors_stream,
      Packed(PackedImpl::new(0)),
      num_distinct_fields as i32,
      bits_required,
      1,
    )?;

    for &field_num in field_nums.iter() {
      writer.add(field_num as i64)?;
    }
    writer.finish()?;

    Ok(())
  }
  fn flush_fields(&mut self, total_fields: i32, field_nums: &[i32]) -> Result<()> {
    self.scratch_buffer.reset();
    let bits_required = bits_required((field_nums.len() - 1) as i64)?;
    DirectWriter::write_with_scratch(
      &mut self.scratch_buffer,
      total_fields as i64,
      bits_required,
      &mut self.packed_scratch,
      |writer| {
        for doc in &self.pending_docs {
          for field in &doc.fields {
            let field_num = field.field_num;
            let field_index = match field_nums.binary_search(&field_num) {
              Ok(index) => index,
              Err(_) => {
                return Err(LuceneError::illegal_state(format!(
                  "Field number {field_num} not found in field_nums"
                )));
              },
            };
            writer.add(field_index as i64)?
          }
        }
        Ok(())
      },
    )?;
    self
      .vectors_stream
      .write_vlong(self.scratch_buffer.size() as i64)?;
    self.scratch_buffer.copy_to(&mut self.vectors_stream)
  }
  fn flush_flags(&mut self, total_fields: i32, field_nums: &[i32]) -> Result<()> {
    // check if fields always have the same flags
    let mut non_changing_flags = true;
    stack_or_heap_buffer!(field_flags, i32, field_nums.len(), 16, -1);

    'outer: for doc in &self.pending_docs {
      for fd in &doc.fields {
        let field_num = fd.field_num;
        let field_index = match field_nums.binary_search(&field_num) {
          Ok(index) => index,
          Err(_) => {
            return Err(LuceneError::illegal_state(format!(
              "field_num {field_num} not found in field_nums"
            )));
          },
        };

        if field_flags[field_index] == -1 {
          field_flags[field_index] = fd.flags;
        } else if field_flags[field_index] != fd.flags {
          non_changing_flags = false;
          break 'outer;
        }
      }
    }

    self.scratch_buffer.reset();
    if non_changing_flags {
      // write one flag per field num
      self.vectors_stream.write_vint(0)?;
      DirectWriter::write_with_scratch(
        &mut self.scratch_buffer,
        field_flags.len() as i64,
        *FLAGS_BITS,
        &mut self.packed_scratch,
        |writer| {
          for &flags in field_flags.iter() {
            debug_assert!(flags >= 0);
            writer.add(flags as i64)?;
          }
          Ok(())
        },
      )?;
      self
        .vectors_stream
        .write_vint(self.scratch_buffer.size().try_convert()?)?;
      self.scratch_buffer.copy_to(&mut self.vectors_stream)?;
    } else {
      // write one flag for every field instance
      self.vectors_stream.write_vint(1)?;
      DirectWriter::write_with_scratch(
        &mut self.scratch_buffer,
        total_fields as i64,
        *FLAGS_BITS,
        &mut self.packed_scratch,
        |writer| {
          for doc in &self.pending_docs {
            for field in &doc.fields {
              writer.add(field.flags as i64)?;
            }
          }
          Ok(())
        },
      )?;
      self
        .vectors_stream
        .write_vint(self.scratch_buffer.size() as i32)?;
      self.scratch_buffer.copy_to(&mut self.vectors_stream)?;
    }

    Ok(())
  }
  fn flush_num_terms(&mut self, total_fields: i32) -> Result<()> {
    let mut max_num_terms = 0;
    for doc in &self.pending_docs {
      for field in &doc.fields {
        max_num_terms |= field.num_terms;
      }
    }

    let bits_required = bits_required(max_num_terms as i64)?;
    self.vectors_stream.write_vint(bits_required)?;
    self.scratch_buffer.reset();

    DirectWriter::write_with_scratch(
      &mut self.scratch_buffer,
      total_fields as i64,
      bits_required,
      &mut self.packed_scratch,
      |writer| {
        for doc in &self.pending_docs {
          for field in &doc.fields {
            writer.add(field.num_terms as i64)?;
          }
        }
        Ok(())
      },
    )?;
    self
      .vectors_stream
      .write_vint(self.scratch_buffer.size().try_convert()?)?;
    self.scratch_buffer.copy_to(&mut self.vectors_stream)
  }
  fn flush_term_lengths(&mut self) -> Result<()> {
    self.writer.reset();

    for doc in &self.pending_docs {
      for field in &doc.fields {
        let lengths = field.prefix_lengths();
        if lengths.len() >= 8 {
          self
            .writer
            .add_term_lengths(lengths, &mut self.vectors_stream)?;
        } else {
          for &length in lengths {
            self.writer.add(length as i64, &mut self.vectors_stream)?;
          }
        }
      }
    }

    self.writer.finish(&mut self.vectors_stream)?;

    self.writer.reset();

    for doc in &self.pending_docs {
      for field in &doc.fields {
        let lengths = field.suffix_lengths();
        if lengths.len() >= 8 {
          self
            .writer
            .add_term_lengths(lengths, &mut self.vectors_stream)?;
        } else {
          for &length in lengths {
            self.writer.add(length as i64, &mut self.vectors_stream)?;
          }
        }
      }
    }

    self.writer.finish(&mut self.vectors_stream)
  }
  fn flush_term_freqs(&mut self) -> Result<()> {
    self.writer.reset();

    for doc in &self.pending_docs {
      for field in &doc.fields {
        if !cfg!(debug_assertions) && field.freqs().len() >= 8 {
          self
            .writer
            .add_term_freqs(field.freqs(), &mut self.vectors_stream)?;
        } else {
          for &freq in field.freqs() {
            self
              .writer
              .add((freq - 1) as i64, &mut self.vectors_stream)?;
          }
        }
      }
    }

    self.writer.finish(&mut self.vectors_stream)
  }
  fn flush_positions(&mut self) -> Result<()> {
    self.writer.reset();

    for dd in &self.pending_docs {
      for fd in &dd.fields {
        if fd.has_positions {
          let mut pos = 0;
          for i in 0..fd.num_terms {
            let freq = fd.freqs()[i];
            if !cfg!(debug_assertions) && freq >= 8 {
              let end = pos + freq as usize;
              self.writer.add_position_deltas(
                &self.positions_buf[fd.pos_start + pos..fd.pos_start + end],
                &mut self.vectors_stream,
              )?;
              pos = end;
              continue;
            }
            let mut previous_position = 0;
            for _ in 0..freq {
              let index = fd.pos_start + pos;
              let position = self.positions_buf[index];
              self.writer.add(
                (position - previous_position) as i64,
                &mut self.vectors_stream,
              )?;
              previous_position = position;
              pos += 1;
            }
          }
          debug_assert_eq!(pos, fd.total_positions);
        }
      }
    }

    self.writer.finish(&mut self.vectors_stream)
  }
  fn flush_offsets(&mut self, field_nums: &[i32]) -> Result<()> {
    let mut has_offsets = false;
    let mut sums = smallvec::SmallVec::<[u64; 2], 16>::new();

    for doc in &self.pending_docs {
      for field in &doc.fields {
        has_offsets |= field.has_offsets;
        if field.has_offsets && field.has_positions {
          if sums.is_empty() {
            sums.resize(field_nums.len(), [0; 2]);
          }
          let field_index = match field_nums.binary_search(&field.field_num) {
            Ok(idx) => idx,
            Err(_) => {
              return Err(LuceneError::illegal_state(format!(
                "field_num {} not found in field_nums",
                field.field_num
              )));
            },
          };

          let mut pos = 0;
          for i in 0..field.num_terms {
            let freq = field.freqs()[i] as usize;
            let position_idx = field.pos_start + pos + freq - 1;
            let offset_idx = field.off_start + pos + freq - 1;
            sums[field_index][0] += self.positions_buf[position_idx] as u64;
            sums[field_index][1] += self.offsets_buf[offset_idx][0] as u64;
            pos += freq;
          }
          debug_assert_eq!(pos, field.total_positions);
        }
      }
    }

    if !has_offsets {
      // With no offsets in this chunk, omit even the per-field predictors.
      return Ok(());
    }

    stack_or_heap_buffer!(chars_per_term, f32, field_nums.len(), 16, 0.0);
    for (i, chars) in chars_per_term.iter_mut().enumerate() {
      let [sum_pos, sum_offsets] = sums.get(i).copied().unwrap_or_default();
      *chars = if sum_pos == 0 || sum_offsets == 0 {
        0.0
      } else {
        (sum_offsets as f64 / sum_pos as f64) as f32
      };
      // Use the last occurrence of each term that has both features.
      // Store the ratio of summed start offsets to summed positions, or
      // zero when no prediction is available for this distinct field.
      self.vectors_stream.write_int(chars.to_bits() as i32)?;
    }

    // Predict the change in start offset from the position delta, then
    // encode only the residual. Both previous values start at zero per term.
    self.writer.reset();

    for doc in &self.pending_docs {
      for field in &doc.fields {
        if field.flags & OFFSETS != 0 {
          let field_num_off = match field_nums.binary_search(&field.field_num) {
            Ok(idx) => idx,
            Err(_) => {
              return Err(LuceneError::illegal_state(format!(
                "field_num {} not found",
                field.field_num
              )));
            },
          };
          let cpt = chars_per_term[field_num_off];
          let has_positions = field.has_positions;
          let mut pos = 0;
          for i in 0..field.num_terms {
            let freq = field.freqs()[i];
            if !cfg!(debug_assertions) && has_positions && freq >= 8 {
              let end = pos + freq as usize;
              self.writer.add_start_offset_residuals(
                &self.positions_buf[field.pos_start + pos..field.pos_start + end],
                &self.offsets_buf[field.off_start + pos..field.off_start + end],
                cpt,
                &mut self.vectors_stream,
              )?;
              pos = end;
              continue;
            }
            let mut previous_pos = 0;
            let mut previous_off = 0;
            for _ in 0..freq {
              let position = if has_positions {
                self.positions_buf[field.pos_start + pos]
              } else {
                0
              };
              let start_offset = self.offsets_buf[field.off_start + pos][0];
              let predicted = (cpt * (position - previous_pos) as f32) as i32;
              self.writer.add(
                (start_offset - previous_off - predicted) as i64,
                &mut self.vectors_stream,
              )?;
              previous_pos = position;
              previous_off = start_offset;
              pos += 1;
            }
          }
        }
      }
    }

    self.writer.finish(&mut self.vectors_stream)?;

    // Store each occurrence length as a difference from the term's byte length.
    self.writer.reset();

    for doc in &self.pending_docs {
      for field in &doc.fields {
        if field.flags & OFFSETS != 0 {
          let mut pos = 0;
          for i in 0..field.num_terms {
            let prefix = field.prefix_lengths()[i];
            let suffix = field.suffix_lengths()[i];
            for _ in 0..field.freqs()[i] {
              let length = self.offsets_buf[field.off_start + pos][1];
              self.writer.add(
                i64::from(length - prefix - suffix),
                &mut self.vectors_stream,
              )?;
              pos += 1;
            }
          }
          debug_assert_eq!(pos, field.total_positions);
        }
      }
    }

    self.writer.finish(&mut self.vectors_stream)
  }
  fn flush_payload_lengths(&mut self) -> Result<()> {
    self.writer.reset();

    for doc in &self.pending_docs {
      for field in &doc.fields {
        if field.has_payloads {
          for i in 0..field.total_positions {
            let value = self.payload_lengths_buf[field.pay_start + i];
            self.writer.add(value as i64, &mut self.vectors_stream)?;
          }
        }
      }
    }

    self.writer.finish(&mut self.vectors_stream)
  }
  fn copy_chunks<MD, CR>(
    &mut self,
    merge_state: &mut MergeState<MD, CR>,
    merge_state_meta: &MergeStateMeta<MergeStateDocMap<CR>>,
    sub: &CompressingTermVectorsSub<MergeStateDocMap<CR>>,
    from_doc_id: i32,
    to_doc_id: i32,
  ) -> Result<()>
  where
    CR: CodecReader,
  {
    let reader_wrap = merge_state.term_vectors_readers[sub.reader_index]
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("TermVectorsReader is None"))?;
    let reader = reader_wrap.raw_term_vectors_mut()?;

    debug_assert_eq!(reader.get_version(), VERSION_CURRENT);
    debug_assert_eq!(reader.get_chunk_size(), self.chunk_size);
    debug_assert_eq!(*reader.get_compression_mode(), self.compression_mode);
    debug_assert!(!self.too_dirty(reader)?);
    debug_assert!(merge_state.live_docs[sub.reader_index].is_none());

    let mut doc_id = from_doc_id;

    // Finish the previously loaded chunk by re-encoding its remaining documents.
    while doc_id < to_doc_id && reader.is_loaded(doc_id) {
      let fields = reader.get(doc_id)?;
      self.add_all_doc_vectors(fields.as_ref(), merge_state_meta)?;
      doc_id += 1;
    }

    if doc_id >= to_doc_id {
      return Ok(());
    }

    // copy chunks
    let mut from_pointer = reader.index_reader.get_start_pointer(doc_id)?;
    let to_pointer = if to_doc_id == sub.max_doc {
      reader.get_max_pointer()
    } else {
      reader.index_reader.get_start_pointer(to_doc_id)?
    };

    if from_pointer < to_pointer {
      // flush any pending chunks
      if !self.pending_docs.is_empty() {
        self.flush(true)?;
      }

      reader.vectors_stream.seek(from_pointer)?;

      loop {
        // Validate the source document base at each indexed boundary. Keep
        // the encoded count and dirty bit, replace the base and copy the
        // remainder of the chunk without decoding its term vectors.
        let base = reader.vectors_stream.read_vint()?;
        if base != doc_id {
          return Err(LuceneError::corrupt_index(format!(
            "invalid state: base={}, docID={}",
            base, doc_id
          )));
        }

        let code = reader.vectors_stream.read_vint()?;
        let buffered_docs = (code as u32 >> 1) as i32;

        // write a new index entry and new header for this chunk.
        self
          .index_writer
          .write_index(buffered_docs, self.vectors_stream.get_file_pointer()?)?;
        // Rebase the chunk on the next document ID in the merged segment.
        self.vectors_stream.write_vint(self.num_docs)?;
        self.vectors_stream.write_vint(code)?;

        doc_id += buffered_docs;
        self.num_docs += buffered_docs;

        if doc_id > to_doc_id {
          return Err(LuceneError::corrupt_index(format!(
            "invalid state: base={}, count={}, toDocID={}",
            base, buffered_docs, to_doc_id
          )));
        }

        // Copy up to the next boundary in the term vectors index, or the end of vector data.
        // Consulting the index also gives an independent check on the chunk header.
        let end = if doc_id == sub.max_doc {
          reader.get_max_pointer()
        } else {
          reader.index_reader.get_start_pointer(doc_id)?
        };

        let len = end - reader.vectors_stream.get_file_pointer()?;
        self
          .vectors_stream
          .copy_bytes(&mut reader.vectors_stream, len)?;
        self.num_chunks += 1;
        let dirty_chunk = (code & 1) != 0;
        if dirty_chunk {
          self.num_dirty_chunks += 1;
          self.num_dirty_docs += buffered_docs as i64;
        }
        from_pointer = end;
        if from_pointer >= to_pointer {
          break;
        }
      }
    }

    // copy leftover docs that don't form a complete chunk
    debug_assert!(!reader.is_loaded(doc_id));
    while doc_id < to_doc_id {
      let fields = reader.get(doc_id)?;
      self.add_all_doc_vectors(fields.as_ref(), merge_state_meta)?;
      doc_id += 1;
    }

    Ok(())
  }
  /// Returns `true` if this reader should be recompressed, even though bulk
  /// merging of compressed data would otherwise be possible.
  ///
  /// The last chunk written for a segment is typically incomplete, so without
  /// recompressing, in some worst-case situations (for example frequent reopen
  /// operations with very small flushes), the compression ratio can degrade
  /// over time. This method acts as a safety switch.
  ///
  /// A segment is considered *dirty* only if:
  /// - its dirty document count strictly exceeds `max_docs_per_chunk`, **and**
  /// - more than 1% of its chunks are dirty.
  fn too_dirty<I>(&self, candidate: &Lucene90CompressingTermVectorsReader<I>) -> Result<bool>
  where
    I: IndexInput,
  {
    Ok(
      // Check both the number of affected documents and the fraction of incomplete chunks
      // before deciding to recompress.
      candidate.get_num_dirty_docs()? > self.max_docs_per_chunk as i64
        && candidate.get_num_dirty_chunks()? * 100 > candidate.get_num_chunks()?,
    )
  }
  fn can_perform_bulk_merge<MD, CR>(
    &self,
    merge_state: &MergeState<MD, CR>,
    matching_readers: &MatchingReaders,
    reader_index: usize,
  ) -> Result<bool>
  where
    CR: CodecReader,
  {
    match merge_state.term_vectors_readers[reader_index] {
      Some(ref reader) => {
        let reader = match reader.raw_term_vectors() {
          Ok(reader) => reader,
          Err(error) if matches!(error.kind(), LuceneErrorKind::UnsupportedOperation(_)) => {
            return Ok(false);
          },
          Err(err) => return Err(err),
        };
        // Honor the same bulk-copy switch as stored fields so suspect compressed chunks can be
        // rewritten.
        let v = *BULK_MERGE_ENABLED
          && matching_readers.matching_readers[reader_index]
          && *reader.get_compression_mode() == self.compression_mode
          && reader.get_chunk_size() == self.chunk_size
          && reader.get_version() == VERSION_CURRENT
          && reader.get_packed_ints_version() == PackedInts::VERSION_CURRENT
          && merge_state.live_docs[reader_index].is_none()
          && !self.too_dirty(reader)?;
        Ok(v)
      },
      None => Ok(false),
    }
  }
}

impl<D> Accountable for Lucene90CompressingTermVectorsWriter<D>
where
  D: Directory,
{
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(
      size_of_vec(&self.positions_buf)
        .saturating_add(size_of_vec(&self.offsets_buf))
        .saturating_add(size_of_vec(&self.payload_lengths_buf))
        .saturating_add(
          crate::core::util::ram_usage_estimator::size_of_array_capacity::<i32>(
            if self.field_nums.spilled() {
              self.field_nums.capacity()
            } else {
              0
            },
          ),
        )
        .saturating_add(self.term_suffixes.ram_bytes_used()?)
        .saturating_add(self.compressor.input_scratch_bytes_used())
        .saturating_add(self.payload_bytes.ram_bytes_used()?)
        .saturating_add(size_of_vec(&self.packed_scratch))
        .saturating_add(size_of_vec(&self.last_term.bytes))
        .saturating_add(self.scratch_buffer.ram_bytes_used()?),
    )
  }
}

impl<D> Closeable for Lucene90CompressingTermVectorsWriter<D>
where
  D: Directory,
{
  fn close(&mut self) -> Result<()> {
    if self.closed {
      return Ok(());
    }

    let close_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      IOUtils::close_with(0..3, |operation| match operation {
        0 => self.meta_stream.close(),
        1 => self.vectors_stream.close(),
        _ => self.index_writer.close(),
      })
    }));
    self.closed = true;
    unwrap_caught_result!(close_result)
  }
}

impl<D> TermVectorsWriter for Lucene90CompressingTermVectorsWriter<D>
where
  D: Directory,
{
  fn start_document(&mut self, num_vector_fields: i32) -> Result<()> {
    self.cur_doc = self.add_doc_data(num_vector_fields);
    Ok(())
  }

  fn finish_document(&mut self) -> Result<()> {
    // append the payload bytes of the doc after its terms
    self.payload_bytes.copy_to(&mut self.term_suffixes)?;
    self.payload_bytes.reset();
    self.num_docs += 1;

    if self.trigger_flush() {
      self.flush(false)?;
    }

    self.cur_doc = 0;

    Ok(())
  }

  fn start_field(
    &mut self,
    field_info: &FieldInfo,
    num_terms: usize,
    positions: bool,
    offsets: bool,
    payloads: bool,
  ) -> Result<()> {
    self.cur_field = self.pending_docs[self.cur_doc].add_field(
      field_info.number,
      num_terms,
      positions,
      offsets,
      payloads,
    );
    if positions && self.positions_buf.is_empty() {
      ArrayUtil::grow_capacity(&mut self.positions_buf, 1024)?;
    }
    if offsets && self.offsets_buf.is_empty() {
      ArrayUtil::grow_capacity(&mut self.offsets_buf, 1024)?;
    }
    if payloads && self.payload_lengths_buf.is_empty() {
      ArrayUtil::grow_capacity(&mut self.payload_lengths_buf, 1024)?;
    }
    self.last_term.length = 0;
    Ok(())
  }

  fn finish_field(&mut self) -> Result<()> {
    self.cur_field = 0;
    Ok(())
  }

  fn start_term(&mut self, term: &BytesRef<&[u8]>, freq: i32) -> Result<()> {
    debug_assert!(freq >= 1);

    // The first term in a field has no previous term to share a prefix with.
    let prefix: usize = if self.last_term.length == 0 {
      0
    } else {
      StringHelper::bytes_difference(&self.last_term, term)?
    };

    let suffix_len = term.length - prefix;
    debug_assert!(suffix_len <= i32::MAX as usize);

    let cur_field = match self.pending_docs[self.cur_doc]
      .fields
      .get_mut(self.cur_field)
    {
      Some(cur_field) => cur_field,
      None => {
        return Err(LuceneError::illegal_state(format!(
          "No field found at index {} for current doc {}",
          self.cur_field, self.cur_doc
        )));
      },
    };
    cur_field.add_term(freq, prefix.try_convert()?, suffix_len.try_convert()?);

    debug_assert!((term.offset + prefix) <= i32::MAX as usize);
    self
      .term_suffixes
      .write_bytes_range(term.bytes, term.offset + prefix, suffix_len)?;
    // Retain this term for the next prefix comparison. Copy only its
    // suffix when the existing allocation preserves the prefix. If
    // `grow_no_copy` must reallocate, copy the whole term.
    let copy_from = if self.last_term.bytes.len() < term.length {
      let copy_from = if self.last_term.bytes.capacity() >= term.length {
        prefix
      } else {
        0
      };
      ArrayUtil::grow_no_copy(&mut self.last_term.bytes, term.length, || 0)?;
      copy_from
    } else {
      prefix
    };

    self.last_term.offset = 0;
    self.last_term.length = term.length;
    let copy_source = &term.bytes[term.offset + copy_from..term.offset + term.length];
    self.last_term.bytes[copy_from..][..copy_source.len()].copy_from_slice(copy_source);

    Ok(())
  }

  fn add_position(
    &mut self,
    position: i32,
    start_offset: i32,
    end_offset: i32,
    payload: Option<&BytesRef<&[u8]>>,
  ) -> Result<()> {
    let cur_field = match self.pending_docs[self.cur_doc]
      .fields
      .get_mut(self.cur_field)
    {
      Some(cur_field) => cur_field,
      None => {
        return Err(LuceneError::illegal_state(format!(
          "No field found at index {} for current doc {}",
          self.cur_field, self.cur_doc
        )));
      },
    };
    debug_assert!(cur_field.flags != 0);

    let length = end_offset - start_offset;
    let payload_len = payload.map_or(0, |p| p.length) as i32;

    cur_field.add_position(
      position,
      start_offset,
      length,
      payload_len,
      &mut self.positions_buf,
      &mut self.offsets_buf,
      &mut self.payload_lengths_buf,
    )?;

    if cur_field.has_payloads
      && let Some(p) = payload
    {
      self
        .payload_bytes
        .write_bytes_range(p.bytes, p.offset, p.length)?;
    }
    Ok(())
  }

  fn finish(&mut self, num_docs: i32) -> Result<()> {
    if !self.pending_docs.is_empty() {
      self.flush(true)?;
    }

    if num_docs != self.num_docs {
      return Err(LuceneError::illegal_state(format!(
        "Wrote {} docs, finish called with numDocs={}",
        self.num_docs, num_docs
      )));
    }

    self.index_writer.finish(
      num_docs,
      self.vectors_stream.get_file_pointer()?,
      &mut self.meta_stream,
    )?;

    self.meta_stream.write_vlong(self.num_chunks)?;
    self.meta_stream.write_vlong(self.num_dirty_chunks)?;
    self.meta_stream.write_vlong(self.num_dirty_docs)?;

    CodecUtil::write_footer(&mut self.meta_stream)?;
    CodecUtil::write_footer(&mut self.vectors_stream)?;

    Ok(())
  }

  fn add_prox<DI, DI2>(
    &mut self,
    num_prox: usize,
    positions: Option<&mut DI>,
    offsets: Option<&mut DI2>,
  ) -> Result<()>
  where
    DI: DataInput,
    DI2: DataInput,
  {
    let cur_field = match self.pending_docs[self.cur_doc]
      .fields
      .get_mut(self.cur_field)
    {
      Some(cur_field) => cur_field,
      None => {
        return Err(LuceneError::illegal_state(format!(
          "No field found at index {} for current doc {}",
          self.cur_field, self.cur_doc
        )));
      },
    };

    debug_assert_eq!(cur_field.has_positions, positions.is_some());
    debug_assert_eq!(cur_field.has_offsets, offsets.is_some());

    if cur_field.has_positions {
      let positions = positions.ok_or_else(|| LuceneError::illegal_state("Positions is None"))?;
      let pos_start = cur_field.pos_start + cur_field.total_positions;
      let len = pos_start + num_prox;
      if len > self.positions_buf.len() {
        ArrayUtil::grow_with(&mut self.positions_buf, len, || 0)?;
      }

      let mut position = 0;
      if cur_field.has_payloads {
        let pay_start = cur_field.pay_start + cur_field.total_positions;
        let len = pay_start + num_prox;
        if len > self.payload_lengths_buf.len() {
          ArrayUtil::grow_with(&mut self.payload_lengths_buf, len, || 0)?;
        }

        for i in 0..num_prox {
          let code = positions.read_vint()?;
          if (code & 1) != 0 {
            // This position has a payload
            let payload_len = positions.read_vint()?;
            self.payload_lengths_buf[pay_start + i] = payload_len;
            self
              .payload_bytes
              .copy_bytes(positions, payload_len as usize)?;
          } else {
            self.payload_lengths_buf[pay_start + i] = 0;
          }
          let code = ((code as u32) >> 1) as i32;
          position += code;
          self.positions_buf[pos_start + i] = position;
        }
      } else {
        for i in 0..num_prox {
          let code = positions.read_vint()?;
          position += (code as u32 >> 1) as i32;
          self.positions_buf[pos_start + i] = position;
        }
      }
    }

    if cur_field.has_offsets {
      let offsets = offsets.ok_or_else(|| LuceneError::illegal_state("Offsets is None"))?;
      let off_start = cur_field.off_start + cur_field.total_positions;
      let len = off_start + num_prox;
      if self.offsets_buf.len() < len {
        let new_length = ArrayUtil::oversize(len, 4)?;
        ArrayUtil::grow_exact(&mut self.offsets_buf, new_length, || [0; 2])?;
      }

      let mut last_offset = 0;
      for i in 0..num_prox {
        let start_offset = last_offset + offsets.read_vint()?;
        let end_offset = start_offset + offsets.read_vint()?;
        last_offset = end_offset;
        self.offsets_buf[off_start + i][0] = start_offset;
        self.offsets_buf[off_start + i][1] = end_offset - start_offset;
      }
    }

    cur_field.total_positions += num_prox;
    Ok(())
  }

  fn merge<MD, CR>(&mut self, merge_state: &mut MergeState<MD, CR>) -> Result<i32>
  where
    CR: CodecReader,
  {
    let num_readers = merge_state.term_vectors_readers.len();
    let matching_readers = MatchingReaders::new(merge_state)?;
    let mut subs = Vec::with_capacity(num_readers);
    for reader_index in 0..num_readers {
      if let Some(reader) = &merge_state.term_vectors_readers[reader_index] {
        reader.check_integrity()?;
      }

      let bulk_merge = self.can_perform_bulk_merge(merge_state, &matching_readers, reader_index)?;
      subs.push(Sub::new(CompressingTermVectorsSub::new(
        merge_state.doc_map(reader_index),
        merge_state.max_docs[reader_index],
        bulk_merge,
        reader_index,
      )));
    }

    let mut doc_count = 0;

    let mut doc_id_merger = of(subs, merge_state.needs_index_sort)?;
    let merge_state_meta = merge_state.get_meta();

    let mut sub_opt = doc_id_merger.next()?;
    while let Some(sub_idx) = sub_opt {
      let sub = &doc_id_merger.get_subs()[sub_idx];

      debug_assert!(
        sub.mapped_doc_id == doc_count,
        "{} != {}",
        sub.mapped_doc_id,
        doc_count
      );

      if sub.sub.can_perform_bulk_merge {
        let from_doc_id = sub.sub.doc_id;
        let mut to_doc_id = from_doc_id;
        let current_idx = sub_idx;
        // consume all contiguous docs from the same sub
        loop {
          let next = doc_id_merger.next()?;
          match next {
            Some(idx) if idx == current_idx => {
              to_doc_id += 1;
              debug_assert!(doc_id_merger.get_subs()[idx].sub.doc_id == to_doc_id);
            },
            other => {
              sub_opt = other;
              break;
            },
          }
        }

        to_doc_id += 1; // exclusive bound
        self.copy_chunks(
          merge_state,
          &merge_state_meta,
          &doc_id_merger.get_subs()[current_idx].sub,
          from_doc_id,
          to_doc_id,
        )?;

        doc_count += to_doc_id - from_doc_id;
      } else {
        let vectors = match merge_state.term_vectors_readers[sub.sub.reader_index] {
          Some(ref mut reader) => reader.get(sub.sub.doc_id)?,
          None => None,
        };

        self.add_all_doc_vectors(vectors.as_ref(), &merge_state_meta)?;
        doc_count += 1;
        sub_opt = doc_id_merger.next()?;
      }
    }
    self.finish(doc_count)?;
    Ok(doc_count)
  }
}
pub struct CompressingTermVectorsSub<DM> {
  max_doc: i32,
  reader_index: usize,
  can_perform_bulk_merge: bool,
  doc_id: i32,
  doc_map: SharedDocMap<DM>,
}

impl<DM> CompressingTermVectorsSub<DM> {
  pub fn new(
    doc_map: SharedDocMap<DM>,
    max_doc: i32,
    can_perform_bulk_merge: bool,
    reader_index: usize,
  ) -> Self {
    Self {
      max_doc,
      reader_index,
      can_perform_bulk_merge,
      doc_id: -1,
      doc_map,
    }
  }
}

impl<DM> SubBase for CompressingTermVectorsSub<DM>
where
  DM: DocMap,
{
  fn next_doc(&mut self) -> Result<i32> {
    self.doc_id += 1;
    if self.doc_id == self.max_doc {
      Ok(NO_MORE_DOCS)
    } else {
      Ok(self.doc_id)
    }
  }

  type DocMap = DM;

  fn get_doc_map(&self) -> Result<&Self::DocMap> {
    Ok(&self.doc_map)
  }
}

/// a pending doc
pub(crate) struct DocData {
  pub num_fields: i32,
  pub fields: smallvec::SmallVec<FieldData, 1>,
  pub pos_start: usize,
  pub off_start: usize,
  pub pay_start: usize,
}
impl DocData {
  pub(crate) fn new(num_fields: i32, pos_start: usize, off_start: usize, pay_start: usize) -> Self {
    Self {
      num_fields,
      fields: smallvec::SmallVec::with_capacity(num_fields as usize),
      pos_start,
      off_start,
      pay_start,
    }
  }
  fn add_field(
    &mut self,
    field_num: i32,
    num_terms: usize,
    positions: bool,
    offsets: bool,
    payloads: bool,
  ) -> usize {
    let (pos_start, off_start, pay_start) = if let Some(last) = self.fields.last() {
      let total = last.total_positions;
      let pos_start = last.pos_start + if last.has_positions { total } else { 0 };
      let off_start = last.off_start + if last.has_offsets { total } else { 0 };
      let pay_start = last.pay_start + if last.has_payloads { total } else { 0 };
      (pos_start, off_start, pay_start)
    } else {
      (self.pos_start, self.off_start, self.pay_start)
    };

    let field = FieldData::new(
      field_num, num_terms, positions, offsets, payloads, pos_start, off_start, pay_start,
    );
    let index = self.fields.len();
    self.fields.push(field);
    index
  }
}
/// a pending field
pub(crate) struct FieldData {
  pub has_positions: bool,
  pub has_offsets: bool,
  pub has_payloads: bool,
  pub field_num: i32,
  pub flags: i32,
  pub num_terms: usize,
  // Frequencies, prefix lengths and suffix lengths occupy consecutive ranges.
  term_metadata: smallvec::SmallVec<i32, 6>,
  pub pos_start: usize,
  pub off_start: usize,
  pub pay_start: usize,
  pub total_positions: usize,
  pub ord: usize,
}
impl FieldData {
  #[allow(clippy::too_many_arguments)]
  pub(crate) fn new(
    field_num: i32,
    num_terms: usize,
    positions: bool,
    offsets: bool,
    payloads: bool,
    pos_start: usize,
    off_start: usize,
    pay_start: usize,
  ) -> Self {
    let flags = (if positions { POSITIONS } else { 0 })
      | (if offsets { OFFSETS } else { 0 })
      | (if payloads { PAYLOADS } else { 0 });

    Self {
      has_positions: positions,
      has_offsets: offsets,
      has_payloads: payloads,
      field_num,
      flags,
      num_terms,
      term_metadata: smallvec::SmallVec::from_iter(std::iter::repeat_n(0, num_terms * 3)),
      pos_start,
      off_start,
      pay_start,
      total_positions: 0,
      ord: 0,
    }
  }
  fn freqs(&self) -> &[i32] {
    &self.term_metadata[..self.num_terms]
  }

  fn prefix_lengths(&self) -> &[i32] {
    &self.term_metadata[self.num_terms..2 * self.num_terms]
  }

  fn suffix_lengths(&self) -> &[i32] {
    &self.term_metadata[2 * self.num_terms..]
  }

  pub(crate) fn add_term(&mut self, freq: i32, prefix_length: i32, suffix_length: i32) {
    self.term_metadata[self.ord] = freq;
    self.term_metadata[self.num_terms + self.ord] = prefix_length;
    self.term_metadata[2 * self.num_terms + self.ord] = suffix_length;
    self.ord += 1;
  }
  #[allow(clippy::too_many_arguments)]
  pub(crate) fn add_position(
    &mut self,
    position: i32,
    start_offset: i32,
    length: i32,
    payload_length: i32,
    positions_buf: &mut Vec<i32>,
    offsets_buf: &mut Vec<[i32; 2]>,
    payload_lengths_buf: &mut Vec<i32>,
  ) -> Result<()> {
    if self.has_positions {
      let required = self.pos_start + self.total_positions;
      if required == positions_buf.len() {
        ArrayUtil::grow_capacity(positions_buf, required + 1)?;
        positions_buf.push(position);
      } else {
        positions_buf[required] = position;
      }
    }

    if self.has_offsets {
      let required = self.off_start + self.total_positions;
      if required == offsets_buf.len() {
        ArrayUtil::grow_capacity(offsets_buf, required + 1)?;
        offsets_buf.push([start_offset, length]);
      } else {
        offsets_buf[required] = [start_offset, length];
      }
    }

    if self.has_payloads {
      let required = self.pay_start + self.total_positions;
      if required == payload_lengths_buf.len() {
        ArrayUtil::grow_capacity(payload_lengths_buf, required + 1)?;
        payload_lengths_buf.push(payload_length);
      } else {
        payload_lengths_buf[required] = payload_length;
      }
    }
    self.total_positions += 1;
    Ok(())
  }
}

pub(crate) const VECTORS_EXTENSION: &str = "tvd";
pub(crate) const VECTORS_INDEX_EXTENSION: &str = "tvx";
pub(crate) const VECTORS_META_EXTENSION: &str = "tvm";
pub(crate) const VECTORS_INDEX_CODEC_NAME: &str = "Lucene90TermVectorsIndex";
pub(crate) const VECTORS_META_CODEC_NAME: &str = "Lucene90TermVectorsIndexMeta";

pub(crate) const VERSION_START: i32 = 0;
pub(crate) const VERSION_CURRENT: i32 = VERSION_START;
pub(crate) const META_VERSION_START: i32 = 0;

pub(crate) const PACKED_BLOCK_SIZE: usize = 64;

pub(crate) const POSITIONS: i32 = 0x01;
pub(crate) const OFFSETS: i32 = 0x02;
pub(crate) const PAYLOADS: i32 = 0x04;
