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
use super::disi_priority_queue::{DisiPriorityQueue, DisiWrapper};
use super::disjunction_disi_approximation::DisjunctionDISIApproximation;
use super::disjunction_intervals_source::IntervalEndComparator;
use super::unordered_intervals_source::IntervalStartComparator;
use super::*;
use crate::core::util::priority_queue::PriorityQueue;

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct MinimumShouldMatchIntervalsSource {
  min_should_match: usize,
  sources: Vec<IntervalsSourceEnum>,
}

impl MinimumShouldMatchIntervalsSource {
  pub(super) fn new(min_should_match: usize, sources: Vec<IntervalsSourceEnum>) -> Self {
    debug_assert!(min_should_match < sources.len());
    Self {
      min_should_match,
      sources,
    }
  }

  pub(super) fn description(&self) -> Result<String> {
    let parts = self
      .sources
      .iter()
      .map(IntervalsSourceEnum::description)
      .collect::<Result<Vec<_>>>()?;
    Ok(format!(
      "AtLeast({}~{})",
      parts.join(","),
      self.min_should_match
    ))
  }
}

impl IntervalsSource for MinimumShouldMatchIntervalsSource {
  type Iter<LR: LeafReader> = MinimumShouldMatchIntervalIterator<LRPosting<LR>>;
  type Matches<LR: LeafReader> = MinimumMatchesIterator<LRPosting<LR>>;

  fn intervals<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>> {
    let mut iterators = Vec::new();
    for source in &self.sources {
      if let Some(it) = source.intervals(field, ctx)? {
        iterators.push(it);
      }
    }
    if iterators.len() < self.min_should_match {
      return Ok(None);
    }
    Ok(Some(MinimumShouldMatchIntervalIterator::new(
      iterators,
      self.min_should_match,
      MatchCallback::NoOp,
    )?))
  }

  fn matches<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
  ) -> Result<Option<Self::Matches<LR>>> {
    // The wrapped cursors and the cache use the same stable child indices.
    let mut iterators = Vec::new();
    for source in &self.sources {
      if let Some(mi) = source.matches(field, ctx, doc)? {
        let cached = CachingMatchesIterator::new(mi);
        iterators.push(IntervalMatches::wrap_matches(cached, doc).into());
      }
    }
    if iterators.len() < self.min_should_match {
      return Ok(None);
    }
    let mut iterator = MinimumShouldMatchIntervalIterator::new(
      iterators,
      self.min_should_match,
      MinimizingConjunctionIntervalsSource::cache_iterators(),
    )?;
    if iterator.advance(doc)? != doc {
      return Ok(None);
    }
    if iterator.next_interval()? == NO_MORE_INTERVALS {
      return Ok(None);
    }
    Ok(Some(MinimumMatchesIterator {
      iterator,
      cached: true,
    }))
  }

  fn visit<QV: QueryVisitor>(&self, field: &str, visitor: &mut QV) -> Result<()> {
    let parent = IntervalQuery::new(field, self.clone())?;
    let mut v = visitor.get_sub_visitor(Occur::Should, (&parent).into());
    for source in &self.sources {
      source.visit(field, &mut v)?;
    }
    Ok(())
  }

  fn min_extent(&self) -> i32 {
    let mut sub_extents: Vec<_> = self
      .sources
      .iter()
      .map(IntervalsSource::min_extent)
      .collect();
    sub_extents.sort_unstable();
    let mut min_extent = 0i32;
    for &extent in &sub_extents[..self.min_should_match] {
      min_extent = min_extent.wrapping_add(extent);
    }
    min_extent
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    Ok(vec![IntervalsSourceEnum::AtLeast(self.clone())])
  }
}

// This combines unordered AND and OR.
// First, DisjunctionDISIApproximation advances the iterators to a document.
// Call next_interval() on each child on that document and put those with
// intervals into the OR (background) queue, ordered by end.
// Pop the first min_should_match iterators from this queue and add them to
// the AND (proximity) queue, ordered by start.
// Minimize the intervals in the proximity queue as in UnorderedIntervalIterator.
// When an iterator is popped, return it to the background queue if it still
// has intervals and replace it with the top iterator from that queue.
pub struct MinimumShouldMatchIntervalIterator<P> {
  approximation: DisjunctionDISIApproximation,
  proximity: PriorityQueue<IntervalPosition, IntervalStartComparator>,
  background: PriorityQueue<IntervalPosition, IntervalEndComparator>,
  pub(super) subs: Vec<IntervalIteratorEnum<P>>,
  match_cost: f32,
  min_should_match: usize,
  // The Java IdentityHashMap pairs each iterator with its own cached match.
  // Use the index in the original child slice for the same stable identity.
  on_match: MatchCallback,
  start: i32,
  end: i32,
  queue_end: i32,
  slop: i32,
  lead: Option<usize>,
}

impl<P: PostingsEnum> MinimumShouldMatchIntervalIterator<P> {
  pub(super) fn new(
    subs: Vec<IntervalIteratorEnum<P>>,
    min_should_match: usize,
    on_match: MatchCallback,
  ) -> Result<Self> {
    let mut disi_queue = DisiPriorityQueue::new(subs.len());
    let mut match_cost = 0.0;
    for (ord, sub) in subs.iter().enumerate() {
      disi_queue.add(DisiWrapper::new(ord, sub)?);
      match_cost += sub.match_cost();
    }
    let approximation = DisjunctionDISIApproximation::new(disi_queue);
    let num_subs = subs.len();
    Ok(Self {
      approximation,
      proximity: PriorityQueue::new(min_should_match, IntervalStartComparator)?,
      background: PriorityQueue::new(num_subs, IntervalEndComparator)?,
      subs,
      match_cost,
      min_should_match,
      on_match,
      start: 0,
      end: 0,
      queue_end: 0,
      slop: 0,
      lead: None,
    })
  }

  fn get_current_iterators(&self) -> impl Iterator<Item = Result<&CachingMatchesIterator<P>>> {
    // Include lead even when the next candidate has advanced beyond end.
    self
      .lead
      .into_iter()
      .chain(
        self
          .proximity
          .iter_ref()
          .filter(|it| it.end <= self.end)
          .map(|it| it.ord),
      )
      .map(|i| {
        let IntervalMatchesIteratorEnum::Caching(cached) = self.subs[i].wrapped_matches()? else {
          return Err(LuceneError::illegal_state(
            "minimum matches wrap a caching iterator",
          ));
        };
        Ok(cached)
      })
  }

  fn reset(&mut self) -> Result<()> {
    self.proximity.clear();
    self.background.clear();
    // Populate the background queue first.
    for i in self.approximation.sub_iterators.top_list() {
      if self.subs[i].next_interval()? != NO_MORE_INTERVALS {
        self
          .background
          .add(IntervalPosition::new(i, &self.subs[i])?)?;
      }
    }
    // Move the first min_should_match entries into the proximity queue.
    self.queue_end = -1;
    for _ in 0..self.min_should_match {
      let Some(it) = self.background.pop()? else {
        break;
      };
      self.proximity.add(it)?;
      self.update_right_extreme(it);
    }
    self.start = -1;
    self.end = -1;
    Ok(())
  }

  fn update_right_extreme(&mut self, it: IntervalPosition) {
    let end = it.end;
    if end > self.queue_end {
      self.queue_end = end;
    }
  }
}

impl<P: PostingsEnum> IntervalIterator for MinimumShouldMatchIntervalIterator<P> {
  fn start(&self) -> Result<i32> {
    Ok(self.start)
  }

  fn end(&self) -> Result<i32> {
    Ok(self.end)
  }

  fn gaps(&self) -> Result<i32> {
    Ok(self.slop)
  }

  fn next_interval(&mut self) -> Result<i32> {
    self.lead = None;
    if self.min_should_match == 0 {
      return Err(LuceneError::illegal_state("Empty proximity queue"));
    }
    // First, find a matching interval beyond the current start.
    while self.proximity.size() == self.min_should_match
      && self
        .proximity
        .top()
        .is_some_and(|it| it.start == self.start)
    {
      if let Some(it) = self.proximity.pop()?
        && self.subs[it.ord].next_interval()? != NO_MORE_INTERVALS
      {
        self
          .background
          .add(IntervalPosition::new(it.ord, &self.subs[it.ord])?)?;
        let next = self
          .background
          .pop()?
          .ok_or_else(|| LuceneError::illegal_state("Empty background queue"))?; // It has just been added.
        self.proximity.add(next)?;
        self.update_right_extreme(next);
      }
    }
    if self.proximity.size() < self.min_should_match {
      self.start = NO_MORE_INTERVALS;
      self.end = NO_MORE_INTERVALS;
      return Ok(NO_MORE_INTERVALS);
    }
    // Then, minimize it, promoting a replacement from the background queue.
    loop {
      self.on_match.on_match(&mut self.subs)?;
      let top = self
        .proximity
        .top()
        .ok_or_else(|| LuceneError::illegal_state("Empty proximity queue"))?;
      self.start = top.start;
      self.end = self.queue_end;
      self.slop = self.width()?;
      for it in self.proximity.iter_ref() {
        self.slop = self.slop.wrapping_sub(self.subs[it.ord].width()?);
      }
      if top.end == self.end {
        return Ok(self.start);
      }
      self.lead = self.proximity.pop()?.map(|it| it.ord);
      if let Some(lead) = self.lead {
        if self.subs[lead].next_interval()? != NO_MORE_INTERVALS {
          self
            .background
            .add(IntervalPosition::new(lead, &self.subs[lead])?)?;
        }
        if let Some(next) = self.background.pop()? {
          self.proximity.add(next)?;
          self.update_right_extreme(next);
        }
      }
      if self.proximity.size() != self.min_should_match || self.end != self.queue_end {
        return Ok(self.start);
      }
    }
  }

  fn match_cost(&self) -> f32 {
    self.match_cost
  }
}

impl<P> DocIdSetIteratorExtensions for MinimumShouldMatchIntervalIterator<P> {}
impl<P> BitSetIteratorAccess for MinimumShouldMatchIntervalIterator<P> {}
impl<P: PostingsEnum> DocIdSetIterator for MinimumShouldMatchIntervalIterator<P> {
  fn doc_id(&self) -> i32 {
    self.approximation.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    let doc = self.approximation.next_doc(&mut self.subs)?;
    self.reset()?;
    Ok(doc)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    let doc = self.approximation.advance(&mut self.subs, target)?;
    self.reset()?;
    Ok(doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.approximation.cost())
  }
}

impl<P: PostingsEnum> std::fmt::Display for MinimumShouldMatchIntervalIterator<P> {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "{}:[{}->{}]",
      self.doc_id(),
      self.start().map_err(|_| std::fmt::Error)?,
      self.end().map_err(|_| std::fmt::Error)?
    )
  }
}

pub struct MinimumMatchesIterator<P> {
  iterator: MinimumShouldMatchIntervalIterator<P>,
  cached: bool,
}

impl<P: PostingsEnum> MinimumMatchesIterator<P> {
  pub(super) fn sub_matches(&self) -> Result<Option<IntervalSubMatchesIterator<'_, P>>> {
    let mut matches = Vec::new();
    for cached in self.iterator.get_current_iterators() {
      // CachingMatchesIterator always returns a submatch, even for a single term.
      matches.push(IntervalSubMatchesIterator::Cached(cached?.sub_matches()));
    }
    IntervalSubMatchesIterator::disjunction(matches)
  }
}

impl<P: PostingsEnum> MatchesIterator for MinimumMatchesIterator<P> {
  type SubMatches<'a>
    = IntervalSubMatchesIterator<'a, P>
  where
    Self: 'a;
  fn next(&mut self) -> Result<bool> {
    if std::mem::take(&mut self.cached) {
      return Ok(true);
    }
    Ok(self.iterator.next_interval()? != NO_MORE_INTERVALS)
  }
  fn start_position(&self) -> Result<i32> {
    self.iterator.start()
  }
  fn end_position(&self) -> Result<i32> {
    self.iterator.end()
  }
  fn start_offset(&self) -> Result<i32> {
    let mut start = i32::MAX;
    for matches in self.iterator.get_current_iterators() {
      start = start.min(matches?.start_offset()?);
    }
    Ok(start)
  }
  fn end_offset(&self) -> Result<i32> {
    let mut end = 0;
    for matches in self.iterator.get_current_iterators() {
      end = end.max(matches?.end_offset()?);
    }
    Ok(end)
  }
  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    self.sub_matches()
  }
  fn get_query(&self) -> Result<&Arc<Query>> {
    Err(LuceneError::unsupported_operation(
      "No query for this compound interval",
    ))
  }
}

impl<P: PostingsEnum> IntervalMatchesIterator for MinimumMatchesIterator<P> {
  fn gaps(&self) -> Result<i32> {
    self.iterator.gaps()
  }

  fn width(&self) -> Result<i32> {
    self.iterator.width()
  }
}
