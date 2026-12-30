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
use crate::core::index::index_reader::{IndexReader, IndexReaderContextType};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::util::TryIntoInt;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bit_set_iterator::BitSetIterator;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::join::bit_set_producer::BitSetProducer;

/// Checks the parent boundaries and deletion state of blocks in a join index.
pub struct CheckJoinIndex;

impl CheckJoinIndex {
  /// Check that the given index is good to use for block joins.
  ///
  /// Returns [`IllegalState`](crate::core::util::error::lucene_error::LuceneErrorKind::IllegalState)
  /// if the index does not have an appropriate structure.
  pub fn check<IR, P>(reader: IR, parents_filter: &P) -> Result<()>
  where
    IR: IndexReader,
    IndexReaderContextType<IR>: 'static,
    IndexSearcher<IndexReaderContextType<IR>>: Sync,
    P: BitSetProducer,
  {
    let mut searcher = IndexSearcher::new(reader.get_context()?)?;
    searcher.set_query_cache(None);
    for context in searcher.get_leaf_contexts()? {
      let reader = context.reader();
      if reader.max_doc()? == 0 {
        continue;
      }
      let parents = match parents_filter.get_bit_set(context, &searcher)? {
        Some(parents) if parents.cardinality() != 0 => parents,
        _ => {
          return Err(LuceneError::illegal_state(format!(
            "Every segment should have at least one parent, but {reader} does not have any"
          )));
        },
      };
      if !parents.get((reader.max_doc()? - 1).try_convert()?)? {
        return Err(LuceneError::illegal_state(format!(
          "The last document of a segment must always be a parent, but {reader} has a child as a last doc"
        )));
      }
      let live_docs = reader.get_live_docs()?;
      if let Some(live_docs) = live_docs {
        let mut prev_parent_doc = -1;
        let mut it = BitSetIterator::new(parents, 0)?;
        let mut parent_doc = it.next_doc()?;
        while parent_doc != NO_MORE_DOCS {
          let parent_is_live = live_docs.get(parent_doc.try_convert()?)?;
          for child in prev_parent_doc + 1..parent_doc {
            let child_is_live = live_docs.get(child.try_convert()?)?;
            if parent_is_live != child_is_live {
              if parent_is_live {
                return Err(LuceneError::illegal_state(format!(
                  "Parent doc {parent_doc} of segment {reader} is live but has a deleted child document {child}"
                )));
              } else {
                return Err(LuceneError::illegal_state(format!(
                  "Parent doc {parent_doc} of segment {reader} is deleted but has a live child document {child}"
                )));
              }
            }
          }
          prev_parent_doc = parent_doc;
          parent_doc = it.next_doc()?;
        }
      }
    }
    Ok(())
  }
}
