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
use crate::core::codecs::compressing::lucene90_compressing_term_vectors_reader::Lucene90CompressingTermVectorsReader;
use crate::core::codecs::compressing::lucene90_compressing_term_vectors_writer::Lucene90CompressingTermVectorsWriter;
use crate::core::codecs::compression::compression_mode::CompressionModeEnum;
use crate::core::codecs::term_vectors_format::TermVectorsFormat;

use crate::core::index::field_infos::FieldInfos;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::store::directory::Directory;
use crate::core::store::{IOContext, IndexInput};
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

/// A [`TermVectorsFormat`] that compresses chunks of documents together in order to improve the compression ratio.
#[derive(Clone)]
pub struct Lucene90CompressingTermVectorsFormat {
  format_name: Cow<'static, str>,
  segment_suffix: Cow<'static, str>,
  compression_mode: CompressionModeEnum,
  chunk_size: i32,
  max_docs_per_chunk: i32,
  block_size: i32,
}

impl Lucene90CompressingTermVectorsFormat {
  /// Configures compression of term vectors for a segment.
  ///
  /// - `format_name` identifies the format for [header checks](crate::core::codecs::codec_util::CodecUtil::check_index_header).
  ///   Use different names for incompatible compression modes.
  /// - `segment_suffix` distinguishes files within a segment.
  /// - `compression_mode` determines the trade-off between compression ratio,
  ///   indexing speed and retrieval speed.
  /// - `chunk_size` is the byte threshold for buffered term suffixes and payloads.
  ///   Larger chunks can improve compression at the cost of indexing memory
  ///   and potentially slower reads, depending on the operating system cache.
  /// - `max_docs_per_chunk` limits the number of documents buffered together.
  ///   The writer checks both thresholds after each complete document.
  /// - `block_size` is passed to the fields index writer as a **shift**. Each
  ///   monotonic block can contain `1 << block_size` entries.
  ///
  /// This constructor checks that `chunk_size` and `block_size` are positive.
  pub fn new<N: Into<Cow<'static, str>>, S: Into<Cow<'static, str>>>(
    format_name: N,
    segment_suffix: S,
    compression_mode: CompressionModeEnum,
    chunk_size: i32,
    max_docs_per_chunk: i32,
    block_size: i32,
  ) -> Result<Self> {
    if chunk_size < 1 {
      return Err(LuceneError::illegal_argument(
        "chunk_size must be >= 1".to_string(),
      ));
    }
    if block_size < 1 {
      return Err(LuceneError::illegal_argument(
        "block_size must be >= 1".to_string(),
      ));
    }

    Ok(Self {
      format_name: format_name.into(),
      segment_suffix: segment_suffix.into(),
      compression_mode,
      chunk_size,
      max_docs_per_chunk,
      block_size,
    })
  }
}

impl TermVectorsFormat for Lucene90CompressingTermVectorsFormat {
  type TermVectorsReader<T: IndexInput> = Lucene90CompressingTermVectorsReader<T>;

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
    Lucene90CompressingTermVectorsReader::new(
      directory,
      segment_info,
      &self.segment_suffix,
      field_infos,
      context,
      &self.format_name,
      self.compression_mode.clone(),
    )
  }

  type TermVectorsWriter<D: Directory> = Lucene90CompressingTermVectorsWriter<D>;

  fn vectors_writer<D1, D2>(
    &self,
    directory: D1,
    segment_info: &SegmentInfo<D2>,
    context: &IOContext,
  ) -> Result<Self::TermVectorsWriter<D1>>
  where
    D1: Directory,
  {
    Lucene90CompressingTermVectorsWriter::new(
      directory,
      segment_info,
      &self.segment_suffix,
      context,
      &self.format_name,
      self.compression_mode.clone(),
      self.chunk_size,
      self.max_docs_per_chunk,
      self.block_size,
    )
  }
}

impl fmt::Display for Lucene90CompressingTermVectorsFormat {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "Lucene90CompressingTermVectorsFormat(compressionMode={}, chunkSize={}, maxDocsPerChunk={}, blockSize={})",
      self.compression_mode, self.chunk_size, self.max_docs_per_chunk, self.block_size
    )
  }
}
