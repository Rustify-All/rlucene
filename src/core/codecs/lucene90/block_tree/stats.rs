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
use crate::core::codecs::block_term_state::BlockTermState;
use std::fmt;
use std::fmt::{Display, Formatter};

use crate::core::codecs::lucene90::block_tree::compression_algorithm::CompressionAlgorithm;
use crate::core::codecs::lucene90::block_tree::segment_terms_enum_frame::SegmentTermsEnumFrame;
use crate::core::index::BytesRef;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Internal statistics for one field in the block tree terms dictionary.
/// `FieldReader::get_stats_object` collects these statistics and
/// `get_stats` formats them for diagnostics.
pub struct Stats {
  /// RAM usage reported by the field's FST store. The off-heap store
  /// reports zero even when the index occupies bytes in `.tip`.
  pub index_num_bytes: i64,

  /// Total number of terms in the field.
  pub total_term_count: i64,

  /// Total number of bytes (sum of term lengths) across all terms in the
  /// field.
  pub total_term_bytes: i64,

  /// The number of normal (non-floor) blocks in the terms file.
  pub non_floor_block_count: i32,

  /// Number of floor groups, counted when visiting each group’s first block.
  pub floor_block_count: i32,

  /// Number of physical blocks in floor groups, including each first block.
  pub floor_sub_block_count: i32,

  /// The number of "internal" blocks (that have both terms and sub-blocks).
  pub mixed_block_count: i32,

  /// The number of "leaf" blocks (blocks that have only terms).
  pub terms_only_block_count: i32,

  /// The number of "internal" blocks that do not contain terms (have only
  /// sub-blocks).
  pub sub_blocks_only_block_count: i32,

  /// Total number of blocks.
  pub total_block_count: i32,

  /// Number of blocks at each prefix depth.
  pub block_count_by_prefix_len: Vec<i32>,

  start_block_count: i32,
  end_block_count: i32,

  /// Bytes occupied by the encoded suffix and suffix-length sections.
  pub total_block_suffix_bytes: i64,

  /// Number of times each compression method has been used.
  /// 0 = uncompressed, 1 = lowercase_ascii, 2 = LZ4
  pub compression_algorithms: [i64; 3],

  /// Combined length of the decoded suffix and suffix-length buffers.
  pub total_uncompressed_block_suffix_bytes: i64,

  /// Bytes in the term statistics streams, excluding their length prefixes.
  pub total_block_stats_bytes: i64,

  /// Remaining block bytes after subtracting the stored suffix sections
  /// and statistics streams, including headers and postings metadata.
  pub total_block_other_bytes: i64,

  /// Segment name.
  pub segment: String,

  /// Field name.
  pub field: String,
}
impl Stats {
  pub(crate) fn new(segment: String, field: String) -> Self {
    Self {
      index_num_bytes: 0,
      total_term_count: 0,
      total_term_bytes: 0,
      non_floor_block_count: 0,
      floor_block_count: 0,
      floor_sub_block_count: 0,
      mixed_block_count: 0,
      terms_only_block_count: 0,
      sub_blocks_only_block_count: 0,
      total_block_count: 0,
      block_count_by_prefix_len: vec![0; 10],
      start_block_count: 0,
      end_block_count: 0,
      total_block_suffix_bytes: 0,
      compression_algorithms: [0; 3],
      total_uncompressed_block_suffix_bytes: 0,
      total_block_stats_bytes: 0,
      total_block_other_bytes: 0,
      segment,
      field,
    }
  }

  pub(crate) fn start_block<S>(&mut self, frame: &SegmentTermsEnumFrame<S>, is_floor: bool) {
    self.total_block_count += 1;
    if is_floor {
      if frame.fp == frame.fp_orig {
        self.floor_block_count += 1;
      }
      self.floor_sub_block_count += 1;
    } else {
      self.non_floor_block_count += 1;
    }

    if self.block_count_by_prefix_len.len() <= frame.prefix_length {
      self
        .block_count_by_prefix_len
        .resize(frame.prefix_length + 1, 0);
    }
    self.block_count_by_prefix_len[frame.prefix_length] += 1;
    self.start_block_count += 1;
    self.total_block_suffix_bytes += frame.total_suffix_bytes;
    self.total_uncompressed_block_suffix_bytes += frame.suffixes_reader.length() as i64;
    self.total_uncompressed_block_suffix_bytes += frame.suffix_lengths_reader.length() as i64;
    self.total_block_stats_bytes += frame.stats_reader.length() as i64;
    self.compression_algorithms[frame.compression_alg.code() as usize] += 1;
  }

  pub(crate) fn end_block<S: AsRef<BlockTermState>>(
    &mut self,
    frame: &SegmentTermsEnumFrame<S>,
  ) -> Result<()> {
    let term_count = if frame.is_leaf_block {
      frame.ent_count
    } else {
      frame.state.as_ref().term_block_ord
    };
    let sub_block_count = frame.ent_count - term_count;
    self.total_term_count += term_count as i64;
    if term_count != 0 && sub_block_count != 0 {
      self.mixed_block_count += 1;
    } else if term_count != 0 {
      self.terms_only_block_count += 1;
    } else if sub_block_count != 0 {
      self.sub_blocks_only_block_count += 1;
    } else {
      return Err(LuceneError::illegal_state("empty terms block"));
    }
    self.end_block_count += 1;
    let other_bytes = frame.fp_end as i64
      - frame.fp as i64
      - frame.total_suffix_bytes
      - frame.stats_reader.length() as i64;
    debug_assert!(
      other_bytes > 0,
      "otherBytes={} frame.fp={} frame.fpEnd={}",
      other_bytes,
      frame.fp,
      frame.fp_end
    );
    self.total_block_other_bytes += other_bytes;
    Ok(())
  }

  pub(crate) fn term(&mut self, term: &BytesRef<Vec<u8>>) {
    self.total_term_bytes += term.length as i64;
  }

  pub(crate) fn finish(&self) {
    debug_assert_eq!(
      self.start_block_count, self.end_block_count,
      "startBlockCount={} endBlockCount={}",
      self.start_block_count, self.end_block_count
    );

    debug_assert_eq!(
      self.total_block_count,
      self.floor_sub_block_count + self.non_floor_block_count,
      "floorSubBlockCount={} nonFloorBlockCount={} totalBlockCount={}",
      self.floor_sub_block_count,
      self.non_floor_block_count,
      self.total_block_count
    );

    debug_assert_eq!(
      self.total_block_count,
      self.mixed_block_count + self.terms_only_block_count + self.sub_blocks_only_block_count,
      "totalBlockCount={} mixedBlockCount={} subBlocksOnlyBlockCount={} termsOnlyBlockCount={}",
      self.total_block_count,
      self.mixed_block_count,
      self.sub_blocks_only_block_count,
      self.terms_only_block_count
    );
  }
}
impl Display for Stats {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    writeln!(f, "  index FST:")?;
    writeln!(f, "    {} bytes", self.index_num_bytes)?;

    writeln!(f, "  terms:")?;
    writeln!(f, "    {} terms", self.total_term_count)?;
    if self.total_term_count != 0 {
      writeln!(
        f,
        "    {} bytes ({:.1} bytes/term)",
        self.total_term_bytes,
        self.total_term_bytes as f64 / self.total_term_count as f64
      )?;
    } else {
      writeln!(f, "    {} bytes", self.total_term_bytes)?;
    }

    writeln!(f, "  blocks:")?;
    writeln!(f, "    {} blocks", self.total_block_count)?;
    writeln!(f, "    {} terms-only blocks", self.terms_only_block_count)?;
    writeln!(
      f,
      "    {} sub-block-only blocks",
      self.sub_blocks_only_block_count
    )?;
    writeln!(f, "    {} mixed blocks", self.mixed_block_count)?;
    writeln!(f, "    {} floor blocks", self.floor_block_count)?;
    writeln!(
      f,
      "    {} non-floor blocks",
      self.total_block_count - self.floor_sub_block_count
    )?;
    writeln!(f, "    {} floor sub-blocks", self.floor_sub_block_count)?;

    if self.total_block_count != 0 {
      writeln!(
        f,
        "    {} term suffix bytes before compression ({:.1} suffix-bytes/block)",
        self.total_uncompressed_block_suffix_bytes,
        self.total_block_suffix_bytes as f64 / self.total_block_count as f64
      )?;
    } else {
      writeln!(
        f,
        "    {} term suffix bytes before compression",
        self.total_uncompressed_block_suffix_bytes
      )?;
    }

    // Compression algorithm usage summary
    let mut compression_summary = [None; 3];
    let mut filled = 0;
    for (code, &count) in self.compression_algorithms.iter().enumerate() {
      if count > 0 {
        match CompressionAlgorithm::by_code(code as u8) {
          Ok(v) => {
            compression_summary[filled] = Some((v, count));
            filled += 1;
          },
          Err(e) => {
            writeln!(
              f,
              "    failed to decode compression algorithm code {code}: {e}"
            )?;
            return Err(fmt::Error);
          },
        }
      }
    }
    let compression_ratio = if self.total_uncompressed_block_suffix_bytes > 0 {
      self.total_block_suffix_bytes as f64 / self.total_uncompressed_block_suffix_bytes as f64
    } else {
      0.0
    };
    write!(
      f,
      "    {} compressed term suffix bytes ({:.2} compression ratio - compression count by algorithm: ",
      self.total_block_suffix_bytes, compression_ratio
    )?;
    for (index, &(algorithm, count)) in compression_summary[..filled].iter().flatten().enumerate() {
      if index != 0 {
        f.write_str(", ")?;
      }
      write!(f, "{algorithm:?}: {count}")?;
    }
    writeln!(f, ")")?;

    // Term stats bytes
    if self.total_block_count != 0 {
      writeln!(
        f,
        "    {} term stats bytes ({:.1} stats-bytes/block)",
        self.total_block_stats_bytes,
        self.total_block_stats_bytes as f64 / self.total_block_count as f64
      )?;
    } else {
      writeln!(f, "    {} term stats bytes", self.total_block_stats_bytes)?;
    }

    // Other bytes
    if self.total_block_count != 0 {
      writeln!(
        f,
        "    {} other bytes ({:.1} other-bytes/block)",
        self.total_block_other_bytes,
        self.total_block_other_bytes as f64 / self.total_block_count as f64
      )?;
    } else {
      writeln!(f, "    {} other bytes", self.total_block_other_bytes)?;
    }

    // Block count by prefix length
    if self.total_block_count != 0 {
      writeln!(f, "    by prefix length:")?;
      let mut total = 0;
      for (prefix, &count) in self.block_count_by_prefix_len.iter().enumerate() {
        total += count;
        if count > 0 {
          writeln!(f, "      {prefix:2}: {count}")?;
        }
      }
      debug_assert_eq!(self.total_block_count, total);
    }

    Ok(())
  }
}
