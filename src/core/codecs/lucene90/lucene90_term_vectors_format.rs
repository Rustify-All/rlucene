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
use crate::core::codecs::compressing::lucene90_compressing_term_vectors_format::Lucene90CompressingTermVectorsFormat;
use crate::core::codecs::compression::compression_mode::{
  CompressionModeEnum, LZ4FastCompressionMode,
};
use crate::core::codecs::term_vectors_format::TermVectorsFormat;

use crate::core::index::field_infos::FieldInfos;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::store::directory::Directory;
use crate::core::store::{IOContext, IndexInput};
use crate::core::util::error::lucene_error::Result;
use std::fmt::Display;
use std::sync::Arc;

/// Lucene 9.0 term vectors format.
///
/// Term vectors for a document stay together in one chunk. The writer flushes
/// after a document when it has buffered at least 4 KiB of term suffixes and
/// payloads or reached 128 documents. A forced flush may happen sooner.
/// Numeric streams use [packed integers](crate::core::util::packed::PackedInts)
/// and [block packing](crate::core::util::packed::block_packed_writer::BlockPackedWriter).
/// Term suffixes and payload bytes are compressed together with LZ4.
///
/// # Files
///
/// Each file has an [index header](crate::core::codecs::codec_util::CodecUtil::write_index_header)
/// and a [footer](crate::core::codecs::codec_util::CodecUtil::write_footer).
///
/// - `.tvm` stores the packed-integer version and chunk size as variable-length
///   integers, then the chunk index metadata. Three variable-length longs
///   count all chunks, forced chunks and documents in forced chunks.
/// - `.tvx` holds the [chunk index](crate::core::codecs::lucene90::fields_index_writer::FieldsIndexWriter).
///   The reader uses the first document IDs to look up the start of the
///   corresponding chunk in `.tvd`.
/// - `.tvd` holds the chunks in document order.
///
/// # Chunk layout in `.tvd`
///
/// 1. The first document ID and `(document_count << 1) | dirty` are written
///    as variable-length integers. The low bit marks a forced flush.
/// 2. Field counts are stored as a single variable-length integer for one
///    document or as a packed sequence for multiple documents. If no document
///    has vector fields, the chunk ends here.
/// 3. The writer packs the sorted distinct field numbers themselves, followed
///    by each field occurrence's index in that list. Flags indicate positions,
///    offsets and payloads. They are stored once per distinct field if stable
///    across documents, otherwise once per occurrence.
/// 4. Packed term counts are followed by shared prefix lengths, suffix
///    lengths and frequencies minus one. The first term of a field has no
///    shared prefix. Each subsequent prefix refers to the preceding term.
/// 5. Positions are delta-encoded within each term, starting from zero.
/// 6. If any field stores offsets, one 32-bit floating-point predictor is
///    written per distinct field. It estimates the change in start offset
///    per position from occurrences with both positions and offsets. Missing
///    or zero totals give a predictor of zero. Start offsets are encoded as
///    the change from the preceding start minus the predicted change, with
///    the prediction truncated to an integer. The first occurrence starts
///    from position and offset zero. Without positions the prediction is zero.
///    The next stream stores `end_offset - start_offset - prefix_length - suffix_length`.
/// 7. Payload lengths precede the compressed bytes. Each document contributes
///    its term suffixes followed by its payload bytes.
#[derive(Clone)]
pub struct Lucene90TermVectorsFormat {
  base: Lucene90CompressingTermVectorsFormat,
}

impl Lucene90TermVectorsFormat {
  /// Creates the Lucene 9.0 term vectors format with fast LZ4 compression.
  pub fn new() -> Result<Self> {
    let base = Lucene90CompressingTermVectorsFormat::new(
      "Lucene90TermVectorsData",
      "",
      CompressionModeEnum::Fast(LZ4FastCompressionMode),
      1 << 12,
      128,
      10,
    )?;
    Ok(Self { base })
  }
}
impl TermVectorsFormat for Lucene90TermVectorsFormat {
  type TermVectorsReader<T: IndexInput> =
    <Lucene90CompressingTermVectorsFormat as TermVectorsFormat>::TermVectorsReader<T>;

  fn vectors_reader<D1, D2>(
    &self,
    directory: &D1,
    segment_info: &SegmentInfo<D2>,
    field_infos: Arc<FieldInfos>,
    context: &IOContext,
  ) -> Result<Self::TermVectorsReader<D1::IndexInput>>
  where
    D1: Directory,
  {
    self
      .base
      .vectors_reader(directory, segment_info, field_infos, context)
  }

  type TermVectorsWriter<D: Directory> =
    <Lucene90CompressingTermVectorsFormat as TermVectorsFormat>::TermVectorsWriter<D>;

  fn vectors_writer<D1, D2>(
    &self,
    directory: D1,
    segment_info: &SegmentInfo<D2>,
    context: &IOContext,
  ) -> Result<Self::TermVectorsWriter<D1>>
  where
    D1: Directory,
  {
    self.base.vectors_writer(directory, segment_info, context)
  }
}
impl Display for Lucene90TermVectorsFormat {
  fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
    write!(f, "Lucene90TermVectorsFormat<{}>", self.base)
  }
}
