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
use super::*;
use crate::core::util::priority_queue::{Compare, PriorityQueue};
#[derive(Clone)]
pub struct DisjunctionIntervalsSource {
  sub_sources: Vec<IntervalsSourceEnum>,
  pull_up_disjunctions: bool,
}
impl DisjunctionIntervalsSource {
  pub(super) fn create<S: Into<IntervalsSourceEnum>, I: IntoIterator<Item = S>>(
    sources: I,
    pull_up_disjunctions: bool,
  ) -> IntervalsSourceEnum {
    let mut sub_sources = Self::simplify(sources);
    if sub_sources.len() == 1 {
      return sub_sources.remove(0);
    }
    IntervalsSourceEnum::Or(Self::new(sub_sources, pull_up_disjunctions))
  }

  fn new(sub_sources: Vec<IntervalsSourceEnum>, pull_up_disjunctions: bool) -> Self {
    Self {
      sub_sources: Self::simplify(sub_sources),
      pull_up_disjunctions,
    }
  }

  fn simplify<S: Into<IntervalsSourceEnum>, I: IntoIterator<Item = S>>(
    sources: I,
  ) -> Vec<IntervalsSourceEnum> {
    // A Vec owns the sources in visitation order. Equality and hashing use set semantics.
    let mut simplified = Vec::new();
    for source in sources {
      let children = match source.into() {
        IntervalsSourceEnum::Or(Self {
          sub_sources,
          pull_up_disjunctions: true,
        }) => sub_sources,
        other => vec![other],
      };
      for child in children {
        if !simplified.contains(&child) {
          simplified.push(child);
        }
      }
    }
    simplified
  }

  pub(super) fn description(&self) -> Result<String> {
    let mut parts = self
      .sub_sources
      .iter()
      .map(IntervalsSourceEnum::description)
      .collect::<Result<Vec<_>>>()?;
    parts.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    Ok(format!("or({})", parts.join(",")))
  }
}

impl IntervalsSource for DisjunctionIntervalsSource {
  type Iter<LR: LeafReader> = DisjunctionIntervalIterator<LRPosting<LR>>;
  type Matches<LR: LeafReader> = DisjunctionIntervalMatchesIterator<LRPosting<LR>>;

  fn intervals<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>> {
    let mut sub_iterators = Vec::new();
    for sub_source in &self.sub_sources {
      if let Some(it) = sub_source.intervals(field, ctx)? {
        sub_iterators.push(it);
      }
    }
    if sub_iterators.is_empty() {
      return Ok(None);
    }
    Ok(Some(DisjunctionIntervalIterator::new(sub_iterators)?))
  }

  fn matches<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
  ) -> Result<Option<Self::Matches<LR>>> {
    let mut sub_matches = Vec::new();
    for sub_source in &self.sub_sources {
      if let Some(mi) = sub_source.matches(field, ctx, doc)? {
        sub_matches.push(mi);
      }
    }
    if sub_matches.is_empty() {
      return Ok(None);
    }
    // Wrapped iterators own the match cursors so the adapter can use their original indices.
    let sub_iterators = sub_matches
      .into_iter()
      .map(|mi| IntervalMatches::wrap_matches(mi, doc).into())
      .collect();
    let mut iterator = DisjunctionIntervalIterator::new(sub_iterators)?;
    if iterator.advance(doc)? != doc {
      return Ok(None);
    }
    Ok(Some(DisjunctionIntervalMatchesIterator { iterator }))
  }

  fn visit<QV: QueryVisitor>(&self, field: &str, visitor: &mut QV) -> Result<()> {
    let parent = IntervalQuery::new(field, self.clone())?;
    let mut v = visitor.get_sub_visitor(Occur::Should, (&parent).into());
    for sub_source in &self.sub_sources {
      sub_source.visit(field, &mut v)?;
    }
    Ok(())
  }

  fn min_extent(&self) -> i32 {
    let mut min_extent = i32::MAX;
    for sub_source in &self.sub_sources {
      min_extent = min_extent.min(sub_source.min_extent());
    }
    min_extent
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    if self.pull_up_disjunctions {
      return Ok(self.sub_sources.clone());
    }
    Ok(vec![IntervalsSourceEnum::Or(self.clone())])
  }
}
// Compare the clauses as a set, ignoring the rewrite option.
impl PartialEq for DisjunctionIntervalsSource {
  fn eq(&self, other: &Self) -> bool {
    self.sub_sources.len() == other.sub_sources.len()
      && self
        .sub_sources
        .iter()
        .all(|s| other.sub_sources.contains(s))
  }
}
impl Eq for DisjunctionIntervalsSource {}
impl Hash for DisjunctionIntervalsSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    let mut code = 0u64;
    for s in &self.sub_sources {
      let mut h = std::hash::DefaultHasher::new();
      s.hash(&mut h);
      code = code.wrapping_add(h.finish());
    }
    code.hash(state);
  }
}

pub(super) struct IntervalEndComparator;

impl Compare<IntervalPosition> for IntervalEndComparator {
  fn less_than(&self, a: &IntervalPosition, b: &IntervalPosition) -> Result<bool> {
    Ok(a.end < b.end || (a.end == b.end && a.start >= b.start))
  }
}

enum Current {
  Empty,
  Positioned(usize),
  Exhausted,
}

pub struct DisjunctionIntervalIterator<P> {
  approximation: DisjunctionDISIApproximation,
  queue: PriorityQueue<IntervalPosition, IntervalEndComparator>,
  pub(super) subs: Vec<IntervalIteratorEnum<P>>,
  match_cost: f32,
  current: Current,
}

impl<P: PostingsEnum> DisjunctionIntervalIterator<P> {
  pub(super) fn new(subs: Vec<IntervalIteratorEnum<P>>) -> Result<Self> {
    let mut disi_queue = DisiPriorityQueue::new(subs.len());
    for (ord, sub) in subs.iter().enumerate() {
      disi_queue.add(DisiWrapper::new(ord, sub)?);
    }
    let approximation = DisjunctionDISIApproximation::new(disi_queue);
    let queue = PriorityQueue::new(subs.len(), IntervalEndComparator)?;
    let mut match_cost = 0.0;
    for sub in &subs {
      match_cost += sub.cost()? as f32;
    }
    Ok(Self {
      approximation,
      queue,
      subs,
      match_cost,
      current: Current::Empty,
    })
  }

  fn reset(&mut self) -> Result<()> {
    self.queue.clear();
    for i in self.approximation.sub_iterators.top_list() {
      self.subs[i].next_interval()?;
      self.queue.add(IntervalPosition::new(i, &self.subs[i])?)?;
    }
    self.current = Current::Empty;
    Ok(())
  }

  pub(super) fn current_ord(&self) -> Result<usize> {
    match self.current {
      Current::Positioned(ord) => Ok(ord),
      _ => Err(LuceneError::illegal_state(
        "No current disjunction interval",
      )),
    }
  }

  fn contains(it: &IntervalPosition, start: i32, end: i32) -> bool {
    start >= it.start && start <= it.end && end >= it.start && end <= it.end
  }
}

impl<P: PostingsEnum> IntervalIterator for DisjunctionIntervalIterator<P> {
  fn match_cost(&self) -> f32 {
    self.match_cost
  }

  fn start(&self) -> Result<i32> {
    match self.current {
      Current::Empty => Ok(-1),
      Current::Positioned(ord) => self.subs[ord].start(),
      Current::Exhausted => Ok(NO_MORE_INTERVALS),
    }
  }

  fn end(&self) -> Result<i32> {
    match self.current {
      Current::Empty => Ok(-1),
      Current::Positioned(ord) => self.subs[ord].end(),
      Current::Exhausted => Ok(NO_MORE_INTERVALS),
    }
  }

  fn gaps(&self) -> Result<i32> {
    self.subs[self.current_ord()?].gaps()
  }

  fn next_interval(&mut self) -> Result<i32> {
    let ord = match (&self.current, self.queue.top()) {
      (Current::Empty | Current::Exhausted, Some(top)) => {
        self.current = Current::Positioned(top.ord);
        return Ok(top.start);
      },
      (Current::Empty, None) => return Ok(-1),
      (Current::Exhausted, None) => return Ok(NO_MORE_INTERVALS),
      (Current::Positioned(ord), _) => *ord,
    };
    let current = &self.subs[ord];
    let start = current.start()?;
    let end = current.end()?;
    while self
      .queue
      .top()
      .is_some_and(|it| Self::contains(it, start, end))
    {
      if let Some(it) = self.queue.pop()?
        && self.subs[it.ord].next_interval()? != NO_MORE_INTERVALS
      {
        self
          .queue
          .add(IntervalPosition::new(it.ord, &self.subs[it.ord])?)?;
      }
    }
    let Some(top) = self.queue.top() else {
      self.current = Current::Exhausted;
      return Ok(NO_MORE_INTERVALS);
    };
    self.current = Current::Positioned(top.ord);
    Ok(top.start)
  }
}

impl<P> DocIdSetIteratorExtensions for DisjunctionIntervalIterator<P> {}
impl<P> BitSetIteratorAccess for DisjunctionIntervalIterator<P> {}
impl<P: PostingsEnum> DocIdSetIterator for DisjunctionIntervalIterator<P> {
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

impl<P: PostingsEnum> std::fmt::Display for DisjunctionIntervalIterator<P> {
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

pub struct DisjunctionIntervalMatchesIterator<P> {
  iterator: DisjunctionIntervalIterator<P>,
}

impl<P: PostingsEnum> DisjunctionIntervalMatchesIterator<P> {
  pub(super) fn source(&self) -> Result<&IntervalMatchesIteratorEnum<P>> {
    let ord = self.iterator.current_ord()?;
    self.iterator.subs[ord].wrapped_matches()
  }
}

impl<P: PostingsEnum> MatchesIterator for DisjunctionIntervalMatchesIterator<P> {
  type SubMatches<'a>
    = IntervalSubMatchesIterator<'a, P>
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    Ok(self.iterator.next_interval()? != NO_MORE_INTERVALS)
  }

  fn start_position(&self) -> Result<i32> {
    self.iterator.start()
  }

  fn end_position(&self) -> Result<i32> {
    self.iterator.end()
  }

  fn start_offset(&self) -> Result<i32> {
    self.source()?.start_offset()
  }

  fn end_offset(&self) -> Result<i32> {
    self.source()?.end_offset()
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    self.source()?.sub_matches()
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    self.source()?.get_query()
  }
}

impl<P: PostingsEnum> IntervalMatchesIterator for DisjunctionIntervalMatchesIterator<P> {
  fn gaps(&self) -> Result<i32> {
    self.iterator.gaps()
  }

  fn width(&self) -> Result<i32> {
    self.iterator.width()
  }
}
