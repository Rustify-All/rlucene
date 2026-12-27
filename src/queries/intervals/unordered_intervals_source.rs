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
use super::*;
use crate::core::util::priority_queue::{Compare, PriorityQueue};

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct UnorderedIntervalsSource {
  base: MinimizingConjunctionIntervalsSource,
}

impl UnorderedIntervalsSource {
  pub(super) fn build<S: Eq + Into<IntervalsSourceEnum>>(
    mut sources: Vec<S>,
  ) -> IntervalsSourceEnum {
    if sources.len() == 1 {
      return sources.remove(0).into();
    }
    let mut rewritten = Self::deduplicate(sources);
    if rewritten.len() == 1 {
      return rewritten.remove(0);
    }
    IntervalsSourceEnum::Unordered(Self::new(rewritten))
  }
  fn deduplicate<S: Eq + Into<IntervalsSourceEnum>>(sources: Vec<S>) -> Vec<IntervalsSourceEnum> {
    // Preserve insertion order for testing, as in LinkedHashMap.
    let mut counts: Vec<(S, usize)> = Vec::new();
    for s in sources {
      if let Some((_, n)) = counts.iter_mut().find(|(prev, _)| *prev == s) {
        *n += 1;
      } else {
        counts.push((s, 1));
      }
    }
    let mut deduplicated: Vec<_> = counts
      .into_iter()
      .map(|(s, n)| RepeatingIntervalsSource::build(s.into(), n))
      .collect();
    if let [IntervalsSourceEnum::Repeating(r)] = deduplicated.as_mut_slice() {
      r.set_name("UNORDERED");
    }
    deduplicated
  }

  fn new(sources: Vec<IntervalsSourceEnum>) -> Self {
    Self {
      base: MinimizingConjunctionIntervalsSource::new(sources),
    }
  }

  fn combine<P: PostingsEnum>(
    iterators: Vec<IntervalIteratorEnum<P>>,
    on_match: MatchCallback,
  ) -> Result<UnorderedIntervalIterator<P>> {
    UnorderedIntervalIterator::new(iterators, on_match)
  }
}

impl IntervalsSource for UnorderedIntervalsSource {
  type Iter<LR: LeafReader> = UnorderedIntervalIterator<LRPosting<LR>>;
  type Matches<LR: LeafReader> = ConjunctionMatchesIterator<LRPosting<LR>>;

  fn intervals<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>> {
    self.base.intervals(field, ctx, Self::combine)
  }
  fn matches<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
  ) -> Result<Option<Self::Matches<LR>>> {
    self.base.matches(field, ctx, doc, Self::combine)
  }
  fn visit<QV: QueryVisitor>(&self, field: &str, visitor: &mut QV) -> Result<()> {
    self.base.visit(field, visitor, self.clone())
  }
  fn min_extent(&self) -> i32 {
    let mut min_extent = 0i32;
    for source in &self.base.sub_sources {
      min_extent = min_extent.wrapping_add(source.min_extent());
    }
    min_extent
  }
  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    Disjunctions::pull_up(&self.base.sub_sources, |sources| {
      IntervalsSourceEnum::Unordered(Self::new(sources))
    })
  }
}

impl UnorderedIntervalsSource {
  pub(super) fn description(&self) -> Result<String> {
    let parts = self
      .base
      .sub_sources
      .iter()
      .map(IntervalsSourceEnum::description)
      .collect::<Result<Vec<_>>>()?;
    Ok(format!("UNORDERED({})", parts.join(",")))
  }
}

pub(super) struct IntervalStartComparator;

impl Compare<IntervalPosition> for IntervalStartComparator {
  fn less_than(&self, a: &IntervalPosition, b: &IntervalPosition) -> Result<bool> {
    Ok(a.start < b.start || (a.start == b.start && a.end >= b.end))
  }
}

pub struct UnorderedIntervalIterator<P> {
  pub(super) base: ConjunctionIntervalIterator<P>,
  queue: PriorityQueue<IntervalPosition, IntervalStartComparator>,
  queue_end: i32,
  on_match: MatchCallback,
  start: i32,
  end: i32,
  slop: i32,
}

impl<P: PostingsEnum> UnorderedIntervalIterator<P> {
  fn new(sub_intervals: Vec<IntervalIteratorEnum<P>>, on_match: MatchCallback) -> Result<Self> {
    let size = sub_intervals.len();
    Ok(Self {
      base: ConjunctionIntervalIterator::new(sub_intervals)?,
      queue: PriorityQueue::new(size, IntervalStartComparator)?,
      queue_end: 0,
      on_match,
      start: -1,
      end: -1,
      slop: 0,
    })
  }
}

impl<P: PostingsEnum> IntervalIterator for UnorderedIntervalIterator<P> {
  fn start(&self) -> Result<i32> {
    Ok(self.start)
  }
  fn end(&self) -> Result<i32> {
    Ok(self.end)
  }

  fn next_interval(&mut self) -> Result<i32> {
    let subs = &mut self.base.approximation.all_disi;
    // First, find a matching interval.
    while self.queue.size() == subs.len()
      && self.queue.top().is_some_and(|it| it.start == self.start)
    {
      if let Some(it) = self.queue.pop()?
        && subs[it.ord].next_interval()? != NO_MORE_INTERVALS
      {
        let it = IntervalPosition::new(it.ord, &subs[it.ord])?;
        self.queue.add(it)?;
        Self::update_right_extreme(&mut self.queue_end, it);
      }
    }
    if self.queue.size() < subs.len() {
      self.start = NO_MORE_INTERVALS;
      self.end = NO_MORE_INTERVALS;
      return Ok(self.start);
    }
    // Then, minimize it.
    loop {
      let top = self
        .queue
        .top()
        .ok_or_else(|| LuceneError::illegal_state("Empty interval queue"))?;
      self.start = top.start;
      self.end = self.queue_end;
      self.slop = self.end.wrapping_sub(self.start).wrapping_add(1);
      for it in subs.iter() {
        self.slop = self.slop.wrapping_sub(it.width()?);
      }
      self.on_match.on_match(subs)?;
      if top.end == self.end {
        return Ok(self.start);
      }
      if let Some(it) = self.queue.pop()?
        && subs[it.ord].next_interval()? != NO_MORE_INTERVALS
      {
        let it = IntervalPosition::new(it.ord, &subs[it.ord])?;
        self.queue.add(it)?;
        Self::update_right_extreme(&mut self.queue_end, it);
      }
      if self.queue.size() != subs.len() || self.end != self.queue_end {
        return Ok(self.start);
      }
    }
  }

  fn gaps(&self) -> Result<i32> {
    Ok(self.slop)
  }
  fn match_cost(&self) -> f32 {
    self.base.cost
  }
}

impl<P: PostingsEnum> UnorderedIntervalIterator<P> {
  fn update_right_extreme(queue_end: &mut i32, it: IntervalPosition) {
    let end = it.end;
    if end > *queue_end {
      *queue_end = end;
    }
  }

  fn reset(&mut self) -> Result<()> {
    self.queue_end = -1;
    self.start = -1;
    self.end = -1;
    self.queue.clear();
    let subs = &mut self.base.approximation.all_disi;
    for (ord, sub) in subs.iter_mut().enumerate() {
      if sub.next_interval()? == NO_MORE_INTERVALS {
        break;
      }
      let it = IntervalPosition::new(ord, sub)?;
      self.queue.add(it)?;
      Self::update_right_extreme(&mut self.queue_end, it);
    }
    Ok(())
  }
}

impl_conjunction_doc_iterator!(UnorderedIntervalIterator);
