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
use crate::core::codecs::lucene90::lucene90_norms_consumer::Lucene90NormsConsumer;
use crate::core::codecs::lucene90_norms_producer::Lucene90NormsProducer;
use crate::core::codecs::norms_format::NormsFormat;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::segment_read_state::SegmentReadState;
use crate::core::index::segment_write_state::SegmentWriteState;
use crate::core::store::directory::Directory;
use crate::core::store::{IndexInput, IndexOutput};
use crate::core::util::error::lucene_error::Result;
/// Lucene 9.0 score normalization format.
///
/// Both the metadata file (`.nvm`) and data file (`.nvd`) start with an
/// [index header](crate::core::codecs::codec_util::CodecUtil::write_index_header)
/// and end with a [footer](crate::core::codecs::codec_util::CodecUtil::write_footer).
///
/// # Metadata
///
/// Each field record contains the following values in order. A 32-bit field
/// number of `-1` ends the list immediately before the footer.
///
/// 1. Field number (32 bits).
/// 2. Offset and byte length of the document set in `.nvd` (64 bits each).
///    Offset `-2` means no document has a norm, and `-1` means every document
///    does. Both cases have zero length and omit the document set.
/// 3. Jump-table entry count (16 bits) and dense rank power (8 bits). Both
///    are `-1` when the document set is omitted.
/// 4. Number of documents with norms (32 bits) and bytes per norm (8 bits).
/// 5. A 64-bit slot holding the constant norm when the width is zero, or
///    the offset of the first value in `.nvd` when the width is nonzero.
///    Empty fields ignore this slot.
///
/// # Data
///
/// Sparse fields first store the document IDs with [`IndexedDISI`](crate::core::codecs::indexed_disi::IndexedDISI).
/// For varying norms, the writer then stores one signed value per document
/// with a norm, in document order. It chooses the smallest width among 1,
/// 2, 4 and 8 bytes that represents both the minimum and maximum. Constant
/// and empty fields have zero width and store no individual values.
pub struct Lucene90NormsFormat;
impl Lucene90NormsFormat {
  const DATA_CODEC: &'static str = "Lucene90NormsData";
  const DATA_EXTENSION: &'static str = "nvd";
  const METADATA_CODEC: &'static str = "Lucene90NormsMetadata";
  const METADATA_EXTENSION: &'static str = "nvm";
  pub(crate) const VERSION_START: i32 = 0;
  pub(crate) const VERSION_CURRENT: i32 = Self::VERSION_START;
}
impl NormsFormat for Lucene90NormsFormat {
  type NormsConsumer<T: IndexOutput> = Lucene90NormsConsumer<T>;

  fn norms_consumer<D1, D2>(
    &self,
    state: &SegmentWriteState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::NormsConsumer<D1::IndexOutput>>
  where
    D1: Directory,
  {
    let norms_consumer = Lucene90NormsConsumer::new(
      state,
      Self::DATA_CODEC,
      Self::DATA_EXTENSION,
      Self::METADATA_CODEC,
      Self::METADATA_EXTENSION,
      segment_info,
    )?;
    Ok(norms_consumer)
  }

  type NormsProducer<T: IndexInput> = Lucene90NormsProducer<T>;

  fn norms_producer<D1, D2>(
    &self,
    state: &SegmentReadState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::NormsProducer<D1::IndexInput>>
  where
    D1: Directory,
  {
    let norms_producer = Lucene90NormsProducer::new(
      state,
      Self::DATA_CODEC,
      Self::DATA_EXTENSION,
      Self::METADATA_CODEC,
      Self::METADATA_EXTENSION,
      segment_info,
    )?;
    Ok(norms_producer)
  }
}
