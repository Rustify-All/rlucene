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

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct OrderedIntervalsSource {
  base: MinimizingConjunctionIntervalsSource,
}

impl OrderedIntervalsSource {
  pub(super) fn build<S: Eq + Into<IntervalsSourceEnum>>(
    mut sources: Vec<S>,
  ) -> Result<IntervalsSourceEnum> {
    if sources.len() == 1 {
      return Ok(sources.remove(0).into());
    }
    let mut rewritten = Self::deduplicate(sources)?;
    if rewritten.len() == 1 {
      return Ok(rewritten.remove(0));
    }
    Ok(IntervalsSourceEnum::Ordered(Self::new(rewritten)))
  }

  fn deduplicate<S: Eq + Into<IntervalsSourceEnum>>(
    sources: Vec<S>,
  ) -> Result<Vec<IntervalsSourceEnum>> {
    let mut deduplicated = Vec::new();
    let mut current = None;
    let mut count = 0;
    for source in sources {
      if current.as_ref() == Some(&source) {
        count += 1;
      } else {
        if let Some(previous) = current.replace(source) {
          deduplicated.push(RepeatingIntervalsSource::build(previous.into(), count));
        }
        count = 1;
      }
    }
    let last =
      current.ok_or_else(|| LuceneError::illegal_argument("Ordered intervals require a source"))?;
    deduplicated.push(RepeatingIntervalsSource::build(last.into(), count));
    if let [IntervalsSourceEnum::Repeating(r)] = deduplicated.as_mut_slice() {
      r.set_name("ORDERED");
    }
    Ok(deduplicated)
  }

  fn new(sources: Vec<IntervalsSourceEnum>) -> Self {
    Self {
      base: MinimizingConjunctionIntervalsSource::new(sources),
    }
  }

  fn combine<P: PostingsEnum>(
    iterators: Vec<IntervalIteratorEnum<P>>,
    on_match: MatchCallback,
  ) -> Result<OrderedIntervalIterator<P>> {
    OrderedIntervalIterator::new(iterators, on_match)
  }
}

impl IntervalsSource for OrderedIntervalsSource {
  type Iter<LR: LeafReader> = OrderedIntervalIterator<LRPosting<LR>>;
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
      IntervalsSourceEnum::Ordered(Self::new(sources))
    })
  }
}

impl OrderedIntervalsSource {
  pub(super) fn description(&self) -> Result<String> {
    let parts = self
      .base
      .sub_sources
      .iter()
      .map(IntervalsSourceEnum::description)
      .collect::<Result<Vec<_>>>()?;
    Ok(format!("ORDERED({})", parts.join(",")))
  }
}

pub struct OrderedIntervalIterator<P> {
  pub(super) base: ConjunctionIntervalIterator<P>,
  i: usize,
  on_match: MatchCallback,
  start: i32,
  end: i32,
  slop: i32,
}

impl<P: PostingsEnum> OrderedIntervalIterator<P> {
  fn new(sub_intervals: Vec<IntervalIteratorEnum<P>>, on_match: MatchCallback) -> Result<Self> {
    Ok(Self {
      base: ConjunctionIntervalIterator::new(sub_intervals)?,
      i: 1,
      on_match,
      start: -1,
      end: -1,
      slop: 0,
    })
  }
}

impl<P: PostingsEnum> IntervalIterator for OrderedIntervalIterator<P> {
  fn start(&self) -> Result<i32> {
    Ok(self.start)
  }
  fn end(&self) -> Result<i32> {
    Ok(self.end)
  }

  fn next_interval(&mut self) -> Result<i32> {
    self.start = NO_MORE_INTERVALS;
    self.end = NO_MORE_INTERVALS;
    self.slop = NO_MORE_INTERVALS;
    let mut last_start = i32::MAX;
    let mut minimizing = false;
    let subs = &mut self.base.approximation.all_disi;
    let mut current_index = self.i;
    loop {
      let mut prev_end = subs[current_index - 1].end()?;
      loop {
        if prev_end >= last_start {
          self.i = current_index;
          return Ok(self.start);
        }
        if current_index == subs.len() {
          break;
        }
        let current = &mut subs[current_index];
        if minimizing && current.start()? > prev_end {
          break;
        }
        loop {
          if current.end()? >= last_start {
            self.i = current_index;
            return Ok(self.start);
          }
          let current_start = current.next_interval()?;
          if current_start == NO_MORE_INTERVALS {
            self.i = current_index;
            return Ok(self.start);
          }
          if current_start > prev_end {
            break;
          }
        }
        current_index += 1;
        prev_end = current.end()?;
      }
      self.start = subs[0].start()?;
      if self.start == NO_MORE_INTERVALS {
        self.i = current_index;
        self.end = NO_MORE_INTERVALS;
        return Ok(self.end);
      }
      self.end = subs[subs.len() - 1].end()?;
      let mut slop = self.end.wrapping_sub(self.start).wrapping_add(1);
      // The sub-iterators support random access. Traverse their slice directly
      // to avoid allocating in this hot nested loop.
      for it in subs.iter() {
        slop = slop.wrapping_sub(it.width()?);
      }
      self.slop = slop;
      self.on_match.on_match(subs)?;
      current_index = 1;
      if subs[0].next_interval()? == NO_MORE_INTERVALS {
        self.i = current_index;
        return Ok(self.start);
      }
      last_start = subs[subs.len() - 1].start()?;
      minimizing = true;
    }
  }

  fn gaps(&self) -> Result<i32> {
    Ok(self.slop)
  }
  fn match_cost(&self) -> f32 {
    self.base.cost
  }
}

impl<P: PostingsEnum> OrderedIntervalIterator<P> {
  fn reset(&mut self) -> Result<()> {
    self.base.approximation.all_disi[0].next_interval()?;
    self.i = 1;
    self.start = -1;
    self.end = -1;
    self.slop = -1;
    Ok(())
  }
}

impl_conjunction_doc_iterator!(OrderedIntervalIterator);
