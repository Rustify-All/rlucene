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
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::{LeafReaderContext, TopParentMeta};

/// Common utility methods for dealing with
/// [`IndexReader`](crate::core::index::index_reader::IndexReader)s and
/// [`IndexReaderContext`](crate::core::index::index_reader_context::IndexReaderContext)s.
///
/// This API is intended for internal use.
pub struct ReaderUtil;
impl ReaderUtil {
  /// Borrows the top-level metadata recorded in this leaf context. No traversal
  /// or reconstruction of the reader tree is required.
  pub fn get_top_level_context<LR>(leaf_reader: &LeafReaderContext<LR>) -> &TopParentMeta
  where
    LR: LeafReader,
  {
    leaf_reader.top_parent()
  }
  /// Returns the last index whose document base is at most `n`, or `-1` if none
  /// qualifies. A trailing `max_doc` sentinel can be selected for an out-of-range ID.
  pub fn sub_index(n: usize, doc_starts: &[usize]) -> i32 {
    debug_assert!(doc_starts.len() <= i32::MAX as usize);
    // Search all supplied bases, including any sentinel.
    let size = doc_starts.len() as i32;
    let mut lo: i32 = 0; // search starts array
    let mut hi: i32 = size - 1; // On a miss, hi ends at the last start below n.

    while hi >= lo {
      let mid = (lo + hi) >> 1;
      let mid_value = doc_starts[mid as usize];
      if n < mid_value {
        hi = mid - 1;
      } else if n > mid_value {
        lo = mid + 1;
      } else {
        // Several adjacent readers may have the same base when some are empty.
        let mut mid = mid;
        while (mid + 1) < size && doc_starts[(mid + 1) as usize] == mid_value {
          mid += 1; // Skip earlier empty ranges.
        }
        return mid;
      }
    }
    hi
  }
  /// Finds the last leaf whose document base is at most `n`. Returns zero for an
  /// empty slice or a target below the first base. The caller must validate the ID.
  pub fn sub_index_with_leaves<LR>(n: i32, leaves: &[LeafReaderContext<LR>]) -> usize
  where
    LR: LeafReader,
  {
    // Search the flattened leaves by absolute document base.
    let size = leaves.len() as i32;
    let mut lo: i32 = 0; // Search the leaf document bases.
    let mut hi: i32 = size - 1; // On a miss, use the preceding leaf or zero.

    while hi >= lo {
      let mid = (lo + hi) >> 1;
      let mid_value = leaves[mid as usize].doc_base;

      let mid_doc = mid_value as i32;
      if n < mid_doc {
        hi = mid - 1;
      } else if n > mid_doc {
        lo = mid + 1;
      } else {
        // An exact match may be shared by several leaves.
        let mut mid = mid;
        while (mid + 1) < size && leaves[(mid + 1) as usize].doc_base == mid_value {
          // Advance to the last matching leaf, skipping empty ones.
          mid += 1;
        }
        return mid as usize;
      }
    }

    hi.max(0) as usize
  }
}
