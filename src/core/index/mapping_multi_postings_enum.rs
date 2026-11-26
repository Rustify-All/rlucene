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
use crate::core::index::{DocIDMerger, DocIDMergerEnum, Sub, SubBase, of_with_max_count};
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::rc::Rc;
use std::sync::Arc;

/// Exposes flex API, merged from flex API of sub-segments, remapping docIDs (this is used for segment merging).
pub struct MappingMultiPostingsEnum<PE, DM> {
  // for easy taken
  multi_docs_and_positions_enum: Option<MultiPostingsEnum<PE>>,
  pub(crate) field: Arc<str>,
  doc_id_merger: DocIDMergerEnum<MappingPostingsSub<PE, DM>>,
  current: Option<usize>,
  doc_maps: Vec<SharedDocMap<DM>>,
  idxs: Vec<(usize, usize)>,
}
impl<PE, DM> MappingMultiPostingsEnum<PE, DM>
where
  PE: PostingsEnum,
  DM: DocMap,
{
  fn current_postings_mut(&mut self) -> Result<&mut PE> {
    let idx = self
      .current
      .ok_or_else(|| LuceneError::illegal_state("No current sub PostingsEnum"))?;
    self
      .doc_id_merger
      .get_subs_mut()
      .get_mut(idx)
      .ok_or_else(|| LuceneError::illegal_state("Current postings sub is missing"))?
      .sub
      .postings
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("Current sub PostingsEnum is not set"))
  }

  fn current_postings_ref(&self) -> Result<&PE> {
    let idx = self
      .current
      .ok_or_else(|| LuceneError::illegal_state("No current sub PostingsEnum"))?;
    self
      .doc_id_merger
      .get_subs()
      .get(idx)
      .ok_or_else(|| LuceneError::illegal_state("Current postings sub is missing"))?
      .sub
      .postings
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("Current sub PostingsEnum is not set"))
  }

  pub(crate) fn new(
    field: Arc<str>,
    doc_maps: &Rc<Vec<DM>>,
    fields_producers_len: usize,
    needs_index_sort: bool,
  ) -> Result<Self> {
    let maps = (0..doc_maps[..fields_producers_len].len())
      .map(|index| SharedDocMap::new(doc_maps.clone(), index))
      .collect();

    let doc_id_merger = of_with_max_count(Vec::new(), fields_producers_len, needs_index_sort)?;

    Ok(Self {
      multi_docs_and_positions_enum: None,
      field,
      doc_id_merger,
      current: None,
      doc_maps: maps,
      idxs: Vec::new(),
    })
  }
  pub(crate) fn reset(&mut self, mut postings_enum: MultiPostingsEnum<PE>) -> Result<&mut Self> {
    let count = postings_enum.get_num_subs();
    self.idxs.clear();
    self.idxs.reserve(count);
    for sub in postings_enum.get_subs().iter().take(count) {
      self
        .idxs
        .push((sub.slice.get_reader_index(), sub.postings_enum_idx));
    }

    self.doc_id_merger.clear_subs();
    let subs = self.doc_id_merger.get_subs_vec();
    for (reader_index, postings_enum_idx) in &mut self.idxs {
      let doc_map = self.doc_maps[*reader_index].clone();
      let postings = postings_enum.postings_enums_mut()[*postings_enum_idx].take();
      *reader_index = subs.len();
      subs.push(Sub::new(MappingPostingsSub::new(doc_map, postings)));
    }
    self.multi_docs_and_positions_enum = Some(postings_enum);
    self.doc_id_merger.reset()?;
    Ok(self)
  }
  pub(crate) fn take_multi_docs_and_positions_enum(&mut self) -> Option<MultiPostingsEnum<PE>> {
    let mut postings_enum = self.multi_docs_and_positions_enum.take()?;

    debug_assert!(self.idxs.len() == postings_enum.get_num_subs());

    let subs = self.doc_id_merger.get_subs_mut();
    for (idx, enum_with_slice_postings_enum_idx) in &self.idxs {
      let v = subs[*idx].sub.postings.take();
      postings_enum.postings_enums_mut()[*enum_with_slice_postings_enum_idx] = v;
    }

    Some(postings_enum)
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
    self.current = self.doc_id_merger.next()?;
    match self.current {
      None => Ok(NO_MORE_DOCS),
      Some(idx) => Ok(self.doc_id_merger.get_subs()[idx].mapped_doc_id),
    }
  }

  fn advance(&mut self, _target: i32) -> Result<i32> {
    Err(LuceneError::unsupported_operation(""))
  }

  fn cost(&self) -> Result<i64> {
    let mut cost = 0;
    for sub in self.doc_id_merger.get_subs() {
      if let Some(postings) = &sub.sub.postings {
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
pub(crate) struct MappingPostingsSub<PE, DM> {
  postings: Option<PE>,
  doc_map: SharedDocMap<DM>,
}
impl<PE, DM> MappingPostingsSub<PE, DM> {
  fn new(doc_map: SharedDocMap<DM>, postings: Option<PE>) -> Self {
    Self { postings, doc_map }
  }
}
impl<PE, DM> SubBase for MappingPostingsSub<PE, DM>
where
  PE: PostingsEnum,
  DM: DocMap,
{
  fn next_doc(&mut self) -> Result<i32> {
    match self.postings {
      Some(ref mut postings_enum) => postings_enum.next_doc(),
      None => Err(LuceneError::illegal_state("PostingsEnum is not set")),
    }
  }

  type DocMap = DM;

  fn get_doc_map(&self) -> Result<&Self::DocMap> {
    Ok(&self.doc_map)
  }
}
