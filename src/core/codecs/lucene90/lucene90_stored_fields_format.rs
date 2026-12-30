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
use crate::core::codecs::compressing::lucene90_compressing_stored_fields_format::Lucene90CompressingStoredFieldsFormat;
use crate::core::codecs::compression::compression_mode::CompressionModeEnum;
use crate::core::codecs::lucene90::deflate_with_preset_dict_compression_mode::DeflateWithPresetDictCompressionMode;
use crate::core::codecs::lz4_with_preset_dict_compression_mode::LZ4WithPresetDictCompressionMode;
use crate::core::codecs::stored_fields_format::StoredFieldsFormat;

use crate::core::index::field_infos::FieldInfos;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::store::directory::Directory;
use crate::core::store::{IOContext, IndexInput};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::sync::Arc;

/// Lucene 9.0 stored fields format.
///
/// Compressing whole documents together lets the compressor exploit repeated
/// content in logs, HTML and plain text. The segment records which of two
/// modes to use when reopening its stored fields.
///
/// - [`Mode::BestSpeed`] uses [LZ4](https://github.com/lz4/lz4) with an 80 KiB
///   target and at most 1,024 documents per chunk. This is the default.
/// - [`Mode::BestCompression`] uses [DEFLATE](https://en.wikipedia.org/wiki/DEFLATE)
///   with a 480 KiB target and at most 4,096 documents per chunk. It favors
///   compression ratio at the expense of retrieval speed.
///
/// To select the mode through the codec, use `Mode` from `lucene101_codec`.
/// The codec maps it to the corresponding stored fields mode.
///
/// ```text
/// index_writer_config.set_codec(Lucene101Codec::with_mode(Mode::BestSpeed)?);
/// index_writer_config.set_codec(Lucene101Codec::with_mode(Mode::BestCompression)?);
/// ```
///
/// # Files
///
/// - `.fdt` stores the compressed documents. After each document the writer
///   checks the uncompressed byte count and the document count. Reaching
///   either limit flushes the chunk. A forced flush can produce a shorter
///   chunk. Its header records the initial document ID, document count,
///   slicing and forced-flush flags, field counts and document lengths.
/// - `.fdx` stores two [monotonic sequences](crate::core::util::packed::direct_monotonic_writer::DirectMonotonicWriter).
///   The reader binary-searches the first document IDs and uses the matching
///   file pointer to locate the chunk in `.fdt`.
/// - `.fdm` records the chunk size, index metadata and counts of all chunks,
///   forced chunks and documents in forced chunks.
///
/// # Large documents
///
/// A chunk at least twice the byte target is compressed in slices of at most
/// the target size. Smaller chunks are compressed as a unit. Within each
/// compression unit, the compressor encodes an initial dictionary and divides
/// the remaining bytes among up to ten sub-blocks. These share the dictionary.
/// The nominal sub-block sizes are about 8 KiB and 48 KiB respectively, and
/// the actual sizes depend on the input length. Compression also adds length
/// and framing overhead for incompressible data. Lucene estimates less
/// than 0.5% compression overhead for incompressible LZ4 input. This
/// estimate excludes chunk headers and the separate index files.
///
/// The recorded lengths let a [`StoredFieldVisitor`](crate::core::index::stored_field_visitor::StoredFieldVisitor)
/// read early fields of a large document without decompressing all of its
/// slices. To allow for bytes already buffered before a document is appended,
/// keep the encoded document size within `2^31 - chunk_size` bytes, where
/// `chunk_size` is the byte target for the selected mode.
#[derive(Clone)]
pub struct Lucene90StoredFieldsFormat {
  pub mode: Mode,
}
impl Default for Lucene90StoredFieldsFormat {
  fn default() -> Self {
    Self::new()
  }
}

impl Lucene90StoredFieldsFormat {
  /// Attribute key for compression mode persisted in segment metadata.
  const MODE_KEY: &'static str = "Lucene90StoredFieldsFormat.mode";

  /// Target ten sub-blocks of about 48 KiB, including the shared dictionary in the budget.
  const BEST_COMPRESSION_BLOCK_LENGTH: usize = 10 * 48 * 1024;

  /// Target ten sub-blocks of about 8 KiB, including the shared dictionary in the budget.
  const BEST_SPEED_BLOCK_LENGTH: usize = 10 * 8 * 1024;
  /// Stored fields format with default options.
  pub fn new() -> Self {
    Self::with_mode(Mode::BestSpeed)
  }
  /// Stored fields format with specified mode.
  pub fn with_mode(mode: Mode) -> Self {
    Self { mode }
  }

  fn stored_fields_format_impl(
    &self,
    mode: &Mode,
  ) -> Result<Lucene90CompressingStoredFieldsFormat> {
    match mode {
      Mode::BestSpeed => Lucene90CompressingStoredFieldsFormat::new(
        "Lucene90StoredFieldsFastData",
        BEST_SPEED_MODE.clone(),
        Self::BEST_SPEED_BLOCK_LENGTH as i32,
        1024,
        10,
      ),
      Mode::BestCompression => Lucene90CompressingStoredFieldsFormat::new(
        "Lucene90StoredFieldsHighData",
        BEST_COMPRESSION_MODE.clone(),
        Self::BEST_COMPRESSION_BLOCK_LENGTH as i32,
        4096,
        10,
      ),
    }
  }
}
impl StoredFieldsFormat for Lucene90StoredFieldsFormat {
  type StoredFieldsReader<T: IndexInput> =
    <Lucene90CompressingStoredFieldsFormat as StoredFieldsFormat>::StoredFieldsReader<T>;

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
    let value = segment_info.get_attribute(Self::MODE_KEY);
    let mode_name = value.ok_or_else(|| {
      LuceneError::illegal_state(format!(
        "missing value for {} for segment: {}",
        Self::MODE_KEY,
        segment_info.name
      ))
    })?;

    let mode = Mode::from_name(mode_name)?;

    let format = self.stored_fields_format_impl(&mode)?;
    format.fields_reader(directory, segment_info, field_infos, context)
  }

  type StoredFieldsWriter<D: Directory> =
    <Lucene90CompressingStoredFieldsFormat as StoredFieldsFormat>::StoredFieldsWriter<D>;

  fn fields_writer<D1, D2>(
    &self,
    directory: D1,
    segment_info: &mut SegmentInfo<D2>,
    context: &IOContext,
  ) -> Result<Self::StoredFieldsWriter<D1>>
  where
    D1: Directory,
  {
    let previous =
      segment_info.put_attribute(Self::MODE_KEY.to_string(), self.mode.name().to_string());

    if let Some(prev) = previous
      && prev != *self.mode.name()
    {
      return Err(LuceneError::illegal_state(format!(
        "found existing value for {} for segment: {}, old={}, new={}",
        Self::MODE_KEY,
        segment_info.name,
        prev,
        self.mode.name()
      )));
    }
    let format = self.stored_fields_format_impl(&self.mode)?;
    format.fields_writer(directory, segment_info, context)
  }
}
/// Compression mode for [`Mode::BestCompression`].
static BEST_COMPRESSION_MODE: CompressionModeEnum =
  CompressionModeEnum::DeflateDict(DeflateWithPresetDictCompressionMode);
/// Compression mode for [`Mode::BestSpeed`].
static BEST_SPEED_MODE: CompressionModeEnum =
  CompressionModeEnum::LZ4Dict(LZ4WithPresetDictCompressionMode);

/// Configuration option for stored fields.
#[derive(Clone, Copy)]
pub enum Mode {
  /// Trade compression ratio for retrieval speed.
  BestSpeed,
  /// Trade retrieval speed for compression ratio.
  BestCompression,
}
impl Mode {
  fn name(&self) -> &'static str {
    match self {
      Mode::BestSpeed => "BEST_SPEED",
      Mode::BestCompression => "BEST_COMPRESSION",
    }
  }
  fn from_name(name: &str) -> Result<Self> {
    match name {
      "BEST_SPEED" => Ok(Mode::BestSpeed),
      "BEST_COMPRESSION" => Ok(Mode::BestCompression),
      _ => Err(LuceneError::illegal_state("unknown mode name")),
    }
  }
}
