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
use crate::core::codecs::compressing::lucene90_compressing_stored_fields_reader::Lucene90CompressingStoredFieldsReader;
use crate::core::codecs::compressing::lucene90_compressing_stored_fields_writer::Lucene90CompressingStoredFieldsWriter;
use crate::core::codecs::compression::compression_mode::CompressionModeEnum;
use crate::core::codecs::stored_fields_format::StoredFieldsFormat;

use crate::core::index::field_infos::FieldInfos;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::store::directory::Directory;
use crate::core::store::{IOContext, IndexInput};
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::packed::direct_monotonic_writer::{MAX_BLOCK_SHIFT, MIN_BLOCK_SHIFT};
use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

/// A [`StoredFieldsFormat`] that compresses documents together to exploit
/// redundancy across fields and documents.
///
/// The writer checks the byte threshold after a complete document. A chunk
/// can already contain up to `chunk_size - 1` bytes before the next document
/// is added. To keep its end offset within a signed 32-bit integer, limit
/// each encoded document to `2^31 - chunk_size` bytes.
///
/// For better merge performance, consider a
/// [`MergePolicy`](crate::core::index::merge_policy::MergePolicy) that orders
/// segments by decreasing size in bytes.
#[derive(Clone)]
pub struct Lucene90CompressingStoredFieldsFormat {
  format_name: Cow<'static, str>,
  segment_suffix: Cow<'static, str>,
  compression_mode: CompressionModeEnum,
  chunk_size: i32,
  max_docs_per_chunk: i32,
  block_shift: i32,
}
impl Lucene90CompressingStoredFieldsFormat {
  /// Create a new [`Lucene90CompressingStoredFieldsFormat`] with an empty
  /// segment suffix.
  pub fn new<N: Into<Cow<'static, str>>>(
    format_name: N,
    compression_mode: CompressionModeEnum,
    chunk_size: i32,
    max_docs_per_chunk: i32,
    block_shift: i32,
  ) -> Result<Self> {
    Self::with_suffix(
      format_name,
      "",
      compression_mode,
      chunk_size,
      max_docs_per_chunk,
      block_shift,
    )
  }
  /// Configures the stored fields writer and the matching reader.
  ///
  /// - `format_name` identifies the format in the [index header](crate::core::codecs::codec_util::CodecUtil::check_index_header).
  ///   Use a distinct name for each incompatible compression mode.
  /// - A nonempty `segment_suffix` is included in the file names.
  /// - `compression_mode` selects the compressor and decompressor. Choose the
  ///   balance of compression ratio, indexing speed and retrieval speed that
  ///   suits the workload.
  /// - `chunk_size` is the uncompressed byte threshold for flushing. Setting it
  ///   to one permits compression across fields of a single document. Larger
  ///   chunks may compress better but require more memory at indexing time and
  ///   can slow retrieval, depending on how much of the index is cached.
  /// - `max_docs_per_chunk` bounds the work per chunk even for tiny documents.
  ///   Reaching this limit or finishing the segment can produce a smaller chunk.
  /// - `block_shift` sets the number of entries per monotonic index block to
  ///   `1 << block_shift`.
  ///
  /// Returns an error if either limit is below one or the block shift lies
  /// outside the range supported by the direct monotonic writer.
  pub fn with_suffix<N: Into<Cow<'static, str>>, S: Into<Cow<'static, str>>>(
    format_name: N,
    segment_suffix: S,
    compression_mode: CompressionModeEnum,
    chunk_size: i32,
    max_docs_per_chunk: i32,
    block_shift: i32,
  ) -> Result<Self> {
    if chunk_size < 1 {
      return Err(LuceneError::illegal_argument(
        "chunk_size must be >= 1".to_string(),
      ));
    }
    if max_docs_per_chunk < 1 {
      return Err(LuceneError::illegal_argument(
        "max_docs_per_chunk must be >= 1".to_string(),
      ));
    }
    if !(MIN_BLOCK_SHIFT..=MAX_BLOCK_SHIFT).contains(&block_shift) {
      return Err(LuceneError::illegal_argument(format!(
        "block_shift must be in {}-{}, got {}",
        MIN_BLOCK_SHIFT, MAX_BLOCK_SHIFT, block_shift
      )));
    }

    Ok(Self {
      format_name: format_name.into(),
      segment_suffix: segment_suffix.into(),
      compression_mode,
      chunk_size,
      max_docs_per_chunk,
      block_shift,
    })
  }
}
impl StoredFieldsFormat for Lucene90CompressingStoredFieldsFormat {
  type StoredFieldsReader<T: IndexInput> = Lucene90CompressingStoredFieldsReader<T>;

  fn fields_reader<D1, D2>(
    &self,
    directory: &D1,
    segment_info: &SegmentInfo<D2>,
    field_infos: Arc<FieldInfos>,
    context: &IOContext,
  ) -> Result<Self::StoredFieldsReader<D1::IndexInput>>
  where
    D1: Directory,
  {
    Lucene90CompressingStoredFieldsReader::new(
      directory,
      segment_info,
      &self.segment_suffix,
      field_infos,
      context,
      &self.format_name,
      self.compression_mode.clone(),
    )
  }

  type StoredFieldsWriter<D: Directory> = Lucene90CompressingStoredFieldsWriter<D>;

  fn fields_writer<D1, D2>(
    &self,
    directory: D1,
    segment_info: &mut SegmentInfo<D2>,
    context: &IOContext,
  ) -> Result<Self::StoredFieldsWriter<D1>>
  where
    D1: Directory,
  {
    Lucene90CompressingStoredFieldsWriter::new(
      directory,
      segment_info,
      &self.segment_suffix,
      context,
      &self.format_name,
      self.compression_mode.clone(),
      self.chunk_size,
      self.max_docs_per_chunk,
      self.block_shift,
    )
  }
}
impl fmt::Display for Lucene90CompressingStoredFieldsFormat {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "Lucene90CompressingStoredFieldsFormat(compressionMode={}, chunkSize={}, maxDocsPerChunk={}, blockShift={})",
      self.compression_mode, self.chunk_size, self.max_docs_per_chunk, self.block_shift
    )
  }
}
