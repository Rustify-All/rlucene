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
use crate::core::index::bytes_ref::BytesRefValueEnum;
use crate::core::index::index_writer::MAX_POSITION;
use crate::core::index::merge_state::DocMap;
use crate::core::index::merge_state::SharedDocMap;
use crate::core::index::multi_postings_enum::MultiPostingsEnum;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::{DocIDMergerEnum, DocIDMergerSub, Sub, of_with_max_count};
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::rc::Rc;
use std::sync::Arc;

/// Merges the input segments' postings, skipping deleted documents and
/// translating live document IDs into the merged segment's numbering.
pub struct MappingMultiPostingsEnum<PE, DM> {
  // Owns each segment's postings across terms. The merger stores slot indices.
  multi_docs_and_positions_enum: Option<MultiPostingsEnum<PE>>,
  pub(crate) field: Arc<str>,
  doc_id_merger: DocIDMergerEnum<MappingPostingsSub<DM>>,
  current: Option<usize>,
  doc_maps: Vec<SharedDocMap<DM>>,
}
impl<PE, DM> MappingMultiPostingsEnum<PE, DM>
where
  PE: PostingsEnum,
  DM: DocMap,
{
  fn current_postings_index(&self) -> Result<usize> {
    let idx = self
      .current
      .ok_or_else(|| LuceneError::illegal_state("No current sub PostingsEnum"))?;
    Ok(
      self
        .doc_id_merger
        .get_subs()
        .get(idx)
        .ok_or_else(|| LuceneError::illegal_state("Current postings sub is missing"))?
        .sub
        .postings_enum_idx,
    )
  }

  fn current_postings_mut(&mut self) -> Result<&mut PE> {
    let idx = self.current_postings_index()?;
    self
      .multi_docs_and_positions_enum
      .as_mut()
      .and_then(|postings| postings.postings_enums_mut().get_mut(idx))
      .and_then(Option::as_mut)
      .ok_or_else(|| LuceneError::illegal_state("Current sub PostingsEnum is not set"))
  }

  fn current_postings_ref(&self) -> Result<&PE> {
    let idx = self.current_postings_index()?;
    self
      .multi_docs_and_positions_enum
      .as_ref()
      .and_then(|postings| postings.sub_postings_enums.get(idx))
      .and_then(Option::as_ref)
      .ok_or_else(|| LuceneError::illegal_state("Current sub PostingsEnum is not set"))
  }

  /// Creates a postings iterator that maps document IDs during a merge.
  pub(crate) fn new(
    field: Arc<str>,
    doc_maps: &Rc<Vec<DM>>,
    fields_producers_len: usize,
    needs_index_sort: bool,
  ) -> Result<Self> {
    let maps = (0..doc_maps[..fields_producers_len].len())
      .map(|index| SharedDocMap::new(doc_maps.clone(), index))
      .collect();

    let postings: &mut [Option<PE>] = &mut [];
    let doc_id_merger =
      of_with_max_count(Vec::new(), fields_producers_len, needs_index_sort, postings)?;

    Ok(Self {
      multi_docs_and_positions_enum: None,
      field,
      doc_id_merger,
      current: None,
      doc_maps: maps,
    })
  }
  /// Reuse this merger for a new term. Each active slice selects its document map
  /// by reader index and its postings by slot in the supplied multi-segment iterator.
  pub(crate) fn reset(&mut self, postings_enum: MultiPostingsEnum<PE>) -> Result<&mut Self> {
    let count = postings_enum.get_num_subs();
    let subs = self.doc_id_merger.get_subs_vec();
    subs.clear();
    subs.reserve(count);
    for sub in postings_enum.get_subs().iter().take(count) {
      subs.push(Sub::new(MappingPostingsSub {
        postings_enum_idx: sub.postings_enum_idx,
        doc_map: self.doc_maps[sub.slice.get_reader_index()].clone(),
      }));
    }
    let postings = self.multi_docs_and_positions_enum.insert(postings_enum);
    self
      .doc_id_merger
      .reset_with(postings.postings_enums_mut())?;
    Ok(self)
  }
  pub(crate) fn take_multi_docs_and_positions_enum(&mut self) -> Option<MultiPostingsEnum<PE>> {
    self.multi_docs_and_positions_enum.take()
  }
}

impl<PE, DM> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for MappingMultiPostingsEnum<PE, DM>
where
  PE: PostingsEnum,
  DM: DocMap,
{
}
impl<PE, DM> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for MappingMultiPostingsEnum<PE, DM>
where
  PE: PostingsEnum,
  DM: DocMap,
{
}

impl<PE, DM> DocIdSetIterator for MappingMultiPostingsEnum<PE, DM>
where
  PE: PostingsEnum,
  DM: DocMap,
{
  fn doc_id(&self) -> i32 {
    match self.current {
      None => -1,
      Some(idx) => self.doc_id_merger.get_subs()[idx].mapped_doc_id,
    }
  }

  fn next_doc(&mut self) -> Result<i32> {
    let postings = self
      .multi_docs_and_positions_enum
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("current is None"))?;
    self.current = self
      .doc_id_merger
      .next_with(postings.postings_enums_mut())?;
    match self.current {
      None => Ok(NO_MORE_DOCS),
      Some(idx) => Ok(self.doc_id_merger.get_subs()[idx].mapped_doc_id),
    }
  }

  fn advance(&mut self, _target: i32) -> Result<i32> {
    Err(LuceneError::unsupported_operation(""))
  }

  fn cost(&self) -> Result<i64> {
    let Some(postings_enum) = &self.multi_docs_and_positions_enum else {
      return Ok(0);
    };
    let mut cost = 0;
    for sub in self.doc_id_merger.get_subs() {
      if let Some(postings) = &postings_enum.sub_postings_enums[sub.sub.postings_enum_idx] {
        cost += postings.cost()?;
      }
    }
    Ok(cost)
  }
}

impl<PE, DM> PostingsEnum for MappingMultiPostingsEnum<PE, DM>
where
  PE: PostingsEnum,
  DM: DocMap,
{
  fn freq(&mut self) -> Result<i32> {
    self.current_postings_mut()?.freq()
  }

  fn next_position(&mut self) -> Result<i32> {
    let pos = self.current_postings_mut()?.next_position()?;
    if pos < 0 {
      return Err(LuceneError::corrupt_index(format!(
        "position={} is negative, field=\"{}\" doc={}",
        pos,
        self.field,
        self.doc_id(),
      )));
    }
    if pos > MAX_POSITION {
      return Err(LuceneError::corrupt_index(format!(
        "position={} is too large (> IndexWriter::MAX_POSITION={}), field=\"{}\" doc={}",
        pos,
        MAX_POSITION,
        self.field,
        self.doc_id(),
      )));
    }
    Ok(pos)
  }

  fn start_offset(&self) -> Result<i32> {
    self.current_postings_ref()?.start_offset()
  }

  fn end_offset(&self) -> Result<i32> {
    self.current_postings_ref()?.end_offset()
  }

  fn get_payload(&self) -> Result<Option<BytesRefValueEnum<'_>>> {
    self.current_postings_ref()?.get_payload()
  }
}
struct MappingPostingsSub<DM> {
  postings_enum_idx: usize,
  doc_map: SharedDocMap<DM>,
}
impl<PE, DM> DocIDMergerSub<[Option<PE>]> for MappingPostingsSub<DM>
where
  PE: PostingsEnum,
  DM: DocMap,
{
  fn next_doc_with(&mut self, postings: &mut [Option<PE>]) -> Result<i32> {
    match &mut postings[self.postings_enum_idx] {
      Some(postings_enum) => postings_enum.next_doc(),
      None => Err(LuceneError::illegal_state("PostingsEnum is not set")),
    }
  }

  type DocMap = DM;

  fn doc_map(&self) -> Result<&Self::DocMap> {
    Ok(&self.doc_map)
  }
}
