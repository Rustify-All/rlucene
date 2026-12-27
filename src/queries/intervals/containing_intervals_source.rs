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
pub struct ContainingIntervalsSource {
  base: ConjunctionIntervalsSource,
}

impl ContainingIntervalsSource {
  pub(super) fn build<S: IntervalsSource>(
    big: S,
    small: IntervalsSourceEnum,
  ) -> Result<IntervalsSourceEnum> {
    Ok(Intervals::or(Disjunctions::pull_up_source(&big, |s| {
      Self::new(s, small.clone())
    })?))
  }

  fn new(big: IntervalsSourceEnum, small: IntervalsSourceEnum) -> Self {
    Self {
      base: ConjunctionIntervalsSource::new(vec![big, small]),
    }
  }

  fn combine<P: PostingsEnum>(
    iterators: Vec<IntervalIteratorEnum<P>>,
  ) -> Result<ContainingIntervalIterator<P>> {
    debug_assert_eq!(iterators.len(), 2);
    Ok(ContainingIntervalIterator {
      filtering: FilteringIntervalIterator::new(iterators)?,
    })
  }
}

impl IntervalsSource for ContainingIntervalsSource {
  type Iter<LR: LeafReader> = ContainingIntervalIterator<LRPosting<LR>>;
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
    self.base.sub_sources[0].min_extent()
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    let small = &self.base.sub_sources[1];
    Disjunctions::pull_up_source(&self.base.sub_sources[0], |s| {
      IntervalsSourceEnum::Containing(Self::new(s, small.clone()))
    })
  }
}

impl ContainingIntervalsSource {
  pub(super) fn description(&self) -> Result<String> {
    let sources = &self.base.sub_sources;
    Ok(format!(
      "CONTAINING({},{})",
      sources[0].description()?,
      sources[1].description()?
    ))
  }
}

pub struct ContainingIntervalIterator<P> {
  pub(super) filtering: FilteringIntervalIterator<P>,
}

impl<P: PostingsEnum> IntervalIterator for ContainingIntervalIterator<P> {
  filtering_interval_methods!();

  fn next_interval(&mut self) -> Result<i32> {
    if !self.filtering.bpos {
      return Ok(NO_MORE_INTERVALS);
    }
    let (a, b) = self.filtering.inputs_mut();
    while a.next_interval()? != NO_MORE_INTERVALS {
      while b.start()? < a.start()? && b.end()? < a.end()? {
        if b.next_interval()? == NO_MORE_INTERVALS {
          self.filtering.bpos = false;
          return Ok(NO_MORE_INTERVALS);
        }
      }
      if a.start()? <= b.start()? && a.end()? >= b.end()? {
        return a.start();
      }
    }
    Ok(NO_MORE_INTERVALS)
  }
}

impl_conjunction_doc_iterator!(ContainingIntervalIterator, filtering);
