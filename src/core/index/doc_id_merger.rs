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

use crate::core::index::merge_state::DocMap;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::priority_queue::{Compare, PriorityQueue};

/// Merges input document streams in concatenation order or by the index
/// sort. Each input's document map skips deleted documents and assigns the
/// remaining documents their IDs in the merged segment.
pub trait DocIDMerger<S> {
  /// Resets the merger for another pass after the inputs have been prepared for reuse.
  fn reset(&mut self) -> Result<()>;

  /// Advances to the next live document and returns the index of the input
  /// that supplies it. Read the mapped document ID from that input. Stop
  /// calling this method after it returns `None`.
  fn next(&mut self) -> Result<Option<usize>>;
}

pub(crate) struct SequentialDocIDMerger<S> {
  subs: Vec<Sub<S>>,
  current: Option<usize>,
  next_index: usize,
}
impl<S> SequentialDocIDMerger<S> {
  fn new(subs: Vec<Sub<S>>) -> Self {
    let mut doc_id_merger = Self {
      subs,
      current: None,
      next_index: 0,
    };
    doc_id_merger.reset();
    doc_id_merger
  }

  fn reset(&mut self) {
    if !self.subs.is_empty() {
      self.current = Some(0);
      self.next_index = 1;
    } else {
      self.current = None;
      self.next_index = 0;
    }
  }

  fn next_with<C: ?Sized>(&mut self, context: &mut C) -> Result<Option<usize>>
  where
    S: DocIDMergerSub<C>,
  {
    loop {
      match self.current {
        Some(current) => {
          let next_mapped_doc = {
            let current = &mut self.subs[current];
            current.next_mapped_doc(context)?
          };
          if next_mapped_doc != NO_MORE_DOCS {
            return Ok(Some(current));
          }
          if self.next_index == self.subs.len() {
            self.current = None;
            return Ok(None);
          }

          self.current = Some(self.next_index);
          self.next_index += 1;
        },
        None => return Err(LuceneError::illegal_state("current is None")),
      }
    }
  }
}

pub(crate) struct SortedDocIDMerger<S> {
  current: Option<usize>,
  queue: PriorityQueue<QueuedSub, SubCompare>,
  subs: Vec<Sub<S>>,
  queue_min_doc_id: i32,
}
impl<S> SortedDocIDMerger<S> {
  fn new<C: ?Sized>(subs: Vec<Sub<S>>, max_count: usize, context: &mut C) -> Result<Self>
  where
    S: DocIDMergerSub<C>,
  {
    if max_count <= 1 {
      return Err(LuceneError::illegal_argument(""));
    }
    let queue = PriorityQueue::new(max_count - 1, SubCompare)?;
    let mut merger = Self {
      current: None,
      queue,
      subs,
      queue_min_doc_id: 0,
    };
    merger.reset_with(context)?;
    Ok(merger)
  }
  fn set_queue_min_doc_id(&mut self) -> Result<()> {
    if self.queue.size() > 0 {
      let top = self
        .queue
        .top()
        .ok_or_else(|| LuceneError::illegal_state("no top available"))?;
      self.queue_min_doc_id = top.mapped_doc_id;
    } else {
      self.queue_min_doc_id = NO_MORE_DOCS;
    }
    Ok(())
  }

  fn reset_with<C: ?Sized>(&mut self, context: &mut C) -> Result<()>
  where
    S: DocIDMergerSub<C>,
  {
    // Discard any queued inputs left over from a partially consumed pass.
    self.queue.clear();
    self.current = None;
    if !self.subs.is_empty() {
      // Keep the first input outside the queue and mark it unpositioned. The first
      // call to next_with advances it before comparing it with the queued minimum.
      self.subs[0].mapped_doc_id = -1;
      self.current = Some(0);
    }
    for (index, sub) in self.subs.iter_mut().enumerate().skip(1) {
      let mapped_doc_id = sub.next_mapped_doc(context)?;
      // Omit a subreader if every document in it was deleted.
      if mapped_doc_id != NO_MORE_DOCS {
        self.queue.add(QueuedSub {
          index,
          mapped_doc_id,
        })?;
      }
    }

    self.set_queue_min_doc_id()?;
    Ok(())
  }

  fn next_with<C: ?Sized>(&mut self, context: &mut C) -> Result<Option<usize>>
  where
    S: DocIDMergerSub<C>,
  {
    let (next_doc, current) = match self.current {
      Some(current) => (self.subs[current].next_mapped_doc(context)?, current),
      None => {
        return Err(LuceneError::illegal_state("current is None"))?;
      },
    };

    if next_doc < self.queue_min_doc_id {
      // Keep advancing this input without touching the queue while it sorts first.
      // Long runs are common when a low-cardinality sort key or one correlated with
      // index order keeps documents from the same input together.
      return Ok(Some(current));
    }

    if next_doc == NO_MORE_DOCS {
      if self.queue.size() == 0 {
        self.current = None;
      } else {
        self.current = self.queue.pop()?.map(|sub| sub.index);
      }
    } else if self.queue.size() > 0 {
      debug_assert!(self.queue.top().is_some_and(|top| {
        self.queue_min_doc_id == top.mapped_doc_id
          && top.mapped_doc_id == self.subs[top.index].mapped_doc_id
      }));
      debug_assert!(next_doc > self.queue_min_doc_id);
      let new_current_idx = self
        .queue
        .top()
        .ok_or_else(|| LuceneError::illegal_state("no top available"))?
        .index;
      self.queue.update_top_with_new_top(QueuedSub {
        index: self
          .current
          .take()
          .ok_or_else(|| LuceneError::illegal_state("current merge sub is missing"))?,
        mapped_doc_id: next_doc,
      })?;
      self.current = Some(new_current_idx);
    }

    self.set_queue_min_doc_id()?;
    match self.current {
      Some(current) => Ok(Some(current)),
      None => Ok(None),
    }
  }
}
pub(crate) enum DocIDMergerEnum<S> {
  Sequential(SequentialDocIDMerger<S>),
  Sorted(SortedDocIDMerger<S>),
}
impl<S> DocIDMergerEnum<S> {
  pub(crate) fn get_subs_mut(&mut self) -> &mut [Sub<S>] {
    match self {
      DocIDMergerEnum::Sequential(merger) => &mut merger.subs,
      DocIDMergerEnum::Sorted(merger) => &mut merger.subs,
    }
  }
  pub(crate) fn get_subs_vec(&mut self) -> &mut Vec<Sub<S>> {
    match self {
      DocIDMergerEnum::Sequential(merger) => &mut merger.subs,
      DocIDMergerEnum::Sorted(merger) => &mut merger.subs,
    }
  }
  pub(crate) fn get_subs(&self) -> &[Sub<S>] {
    match self {
      DocIDMergerEnum::Sequential(merger) => &merger.subs,
      DocIDMergerEnum::Sorted(merger) => &merger.subs,
    }
  }
  pub(crate) fn reset_with<C: ?Sized>(&mut self, context: &mut C) -> Result<()>
  where
    S: DocIDMergerSub<C>,
  {
    match self {
      DocIDMergerEnum::Sequential(merger) => {
        merger.reset();
        Ok(())
      },
      DocIDMergerEnum::Sorted(merger) => merger.reset_with(context),
    }
  }

  pub(crate) fn next_with<C: ?Sized>(&mut self, context: &mut C) -> Result<Option<usize>>
  where
    S: DocIDMergerSub<C>,
  {
    match self {
      DocIDMergerEnum::Sequential(merger) => merger.next_with(context),
      DocIDMergerEnum::Sorted(merger) => merger.next_with(context),
    }
  }
}

impl<S: SubBase> DocIDMerger<S> for DocIDMergerEnum<S> {
  fn reset(&mut self) -> Result<()> {
    self.reset_with(&mut ())
  }

  fn next(&mut self) -> Result<Option<usize>> {
    self.next_with(&mut ())
  }
}

/// One input stream and its current document ID in the merged segment.
pub struct Sub<S> {
  /// Mapped ID of the current document, or a sentinel before iteration or at exhaustion.
  pub(crate) sub: S,
  pub mapped_doc_id: i32,
}
impl<S> Sub<S> {
  pub fn new(sub: S) -> Self {
    Self {
      sub,
      mapped_doc_id: 0,
    }
  }
  /// Like `next_doc()` but skips over unmapped docs and returns the next
  /// mapped doc ID, or [`NO_MORE_DOCS`] when exhausted.
  /// This method sets `mapped_doc_id` as a side effect.
  fn next_mapped_doc<C: ?Sized>(&mut self, context: &mut C) -> Result<i32>
  where
    S: DocIDMergerSub<C>,
  {
    loop {
      let doc = self.sub.next_doc_with(context)?;
      if doc == NO_MORE_DOCS {
        self.mapped_doc_id = NO_MORE_DOCS;
        return Ok(NO_MORE_DOCS);
      }
      let mapped_doc = self.sub.doc_map()?.get(doc)?;
      if mapped_doc != -1 {
        self.mapped_doc_id = mapped_doc;
        return Ok(mapped_doc);
      }
    }
  }
}
pub trait SubBase {
  /// Returns the next document ID from this sub reader,
  /// and [`NO_MORE_DOCS`] when done
  fn next_doc(&mut self) -> Result<i32>;
  type DocMap: DocMap;
  fn get_doc_map(&self) -> Result<&Self::DocMap>;
}

/// Advances a sub with state borrowed for this call. Owned subs use an empty context.
pub(crate) trait DocIDMergerSub<C: ?Sized> {
  type DocMap: DocMap;
  fn next_doc_with(&mut self, context: &mut C) -> Result<i32>;
  /// Maps document IDs from this input to their IDs in the merged segment.
  fn doc_map(&self) -> Result<&Self::DocMap>;
}

impl<S: SubBase> DocIDMergerSub<()> for S {
  type DocMap = S::DocMap;

  fn next_doc_with(&mut self, _context: &mut ()) -> Result<i32> {
    self.next_doc()
  }

  fn doc_map(&self) -> Result<&Self::DocMap> {
    self.get_doc_map()
  }
}

// Only the current sub advances. The mapped ID of a queued sub stays fixed.
struct QueuedSub {
  index: usize,
  /// Document ID after remapping, used to order the queued sub-readers.
  mapped_doc_id: i32,
}
struct SubCompare;
impl Compare<QueuedSub> for SubCompare {
  fn less_than(&self, a: &QueuedSub, b: &QueuedSub) -> Result<bool> {
    debug_assert_ne!(a.mapped_doc_id, b.mapped_doc_id);
    Ok(a.mapped_doc_id < b.mapped_doc_id)
  }
}

/// Uses a priority queue only when the index is sorted and `max_count` exceeds
/// one. Otherwise concatenate the mapped streams in input order.
pub(crate) fn of_with_max_count<S, C: ?Sized>(
  subs: Vec<Sub<S>>,
  max_count: usize,
  index_is_sorted: bool,
  context: &mut C,
) -> Result<DocIDMergerEnum<S>>
where
  S: DocIDMergerSub<C>,
{
  if index_is_sorted && max_count > 1 {
    Ok(DocIDMergerEnum::Sorted(SortedDocIDMerger::new(
      subs, max_count, context,
    )?))
  } else {
    Ok(DocIDMergerEnum::Sequential(SequentialDocIDMerger::new(
      subs,
    )))
  }
}
/// Selects the merger using the number of supplied inputs as the maximum count.
pub(crate) fn of<S>(subs: Vec<Sub<S>>, index_is_sorted: bool) -> Result<DocIDMergerEnum<S>>
where
  S: SubBase,
{
  let max_count = subs.len();
  of_with_max_count(subs, max_count, index_is_sorted, &mut ())
}
