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
pub struct BlockIntervalsSource {
  base: ConjunctionIntervalsSource,
}

impl BlockIntervalsSource {
  pub(super) fn build<S: IntervalsSource + Into<IntervalsSourceEnum>>(
    mut sources: Vec<S>,
  ) -> Result<IntervalsSourceEnum> {
    if sources.len() == 1 {
      return Ok(sources.remove(0).into());
    }
    Ok(Intervals::or(Disjunctions::pull_up(&sources, Self::new)?))
  }

  fn flatten(sources: Vec<IntervalsSourceEnum>) -> Vec<IntervalsSourceEnum> {
    let mut flattened = Vec::new();
    for source in sources {
      if let IntervalsSourceEnum::Phrase(block) = source {
        // Block sources can be flattened because they do not increase the gap (gap = 0).
        flattened.extend(block.base.sub_sources);
      } else {
        flattened.push(source);
      }
    }
    flattened
  }

  fn new(sources: Vec<IntervalsSourceEnum>) -> Self {
    Self {
      base: ConjunctionIntervalsSource::new(Self::flatten(sources)),
    }
  }

  fn combine<P: PostingsEnum>(
    iterators: Vec<IntervalIteratorEnum<P>>,
  ) -> Result<BlockIntervalIterator<P>> {
    BlockIntervalIterator::new(iterators)
  }
}

impl IntervalsSource for BlockIntervalsSource {
  type Iter<LR: LeafReader> = BlockIntervalIterator<LRPosting<LR>>;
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
    self.base.matches(
      field,
      ctx,
      doc,
      Self::combine,
      ConjunctionIntervalsSource::create_matches_iterator,
    )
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
    // Disjunctions already pulled up in build().
    Ok(vec![IntervalsSourceEnum::Phrase(self.clone())])
  }
}

impl BlockIntervalsSource {
  pub(super) fn description(&self) -> Result<String> {
    let parts = self
      .base
      .sub_sources
      .iter()
      .map(IntervalsSourceEnum::description)
      .collect::<Result<Vec<_>>>()?;
    Ok(format!("BLOCK({})", parts.join(",")))
  }
}

pub struct BlockIntervalIterator<P> {
  pub(super) base: ConjunctionIntervalIterator<P>,
  start: i32,
  end: i32,
}

impl<P: PostingsEnum> BlockIntervalIterator<P> {
  fn new(sub_iterators: Vec<IntervalIteratorEnum<P>>) -> Result<Self> {
    Ok(Self {
      base: ConjunctionIntervalIterator::new(sub_iterators)?,
      start: -1,
      end: -1,
    })
  }
}

impl<P: PostingsEnum> IntervalIterator for BlockIntervalIterator<P> {
  fn start(&self) -> Result<i32> {
    Ok(self.start)
  }

  fn end(&self) -> Result<i32> {
    Ok(self.end)
  }

  fn gaps(&self) -> Result<i32> {
    Ok(0)
  }

  fn next_interval(&mut self) -> Result<i32> {
    let subs = &mut self.base.approximation.all_disi;
    if subs[0].next_interval()? == NO_MORE_INTERVALS {
      self.start = NO_MORE_INTERVALS;
      self.end = NO_MORE_INTERVALS;
      return Ok(self.start);
    }
    let mut i = 1;
    while i < subs.len() {
      while subs[i].start()? <= subs[i - 1].end()? {
        if subs[i].next_interval()? == NO_MORE_INTERVALS {
          self.start = NO_MORE_INTERVALS;
          self.end = NO_MORE_INTERVALS;
          return Ok(self.start);
        }
      }
      if subs[i].start()? == subs[i - 1].end()?.wrapping_add(1) {
        i += 1;
      } else {
        if subs[0].next_interval()? == NO_MORE_INTERVALS {
          self.start = NO_MORE_INTERVALS;
          self.end = NO_MORE_INTERVALS;
          return Ok(self.start);
        }
        i = 1;
      }
    }
    self.start = subs[0].start()?;
    self.end = subs[subs.len() - 1].end()?;
    Ok(self.start)
  }

  fn match_cost(&self) -> f32 {
    self.base.cost
  }
}

impl<P> BlockIntervalIterator<P> {
  fn reset(&mut self) -> Result<()> {
    self.start = -1;
    self.end = -1;
    Ok(())
  }
}

impl_conjunction_doc_iterator!(BlockIntervalIterator);
