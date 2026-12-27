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
pub struct ContainedByIntervalsSource {
  base: ConjunctionIntervalsSource,
}

impl ContainedByIntervalsSource {
  pub(super) fn build<S: IntervalsSource>(
    small: IntervalsSourceEnum,
    big: S,
  ) -> Result<IntervalsSourceEnum> {
    Ok(Intervals::or(Disjunctions::pull_up_source(&big, |s| {
      Self::new(small.clone(), s)
    })?))
  }

  fn new(small: IntervalsSourceEnum, big: IntervalsSourceEnum) -> Self {
    Self {
      base: ConjunctionIntervalsSource::new(vec![small, big]),
    }
  }

  fn combine<P: PostingsEnum>(
    iterators: Vec<IntervalIteratorEnum<P>>,
  ) -> Result<ContainedByIntervalIterator<P>> {
    debug_assert_eq!(iterators.len(), 2);
    Ok(ContainedByIntervalIterator {
      filtering: FilteringIntervalIterator::new(iterators)?,
    })
  }

  fn create_matches_iterator<P: PostingsEnum>(
    it: IntervalIteratorEnum<P>,
  ) -> Result<ConjunctionMatchesIterator<P>> {
    if it.match_children()?.len() != 2 {
      return Err(LuceneError::illegal_state(
        "ContainedBy requires two child matches",
      ));
    }
    // Only the small source supplies sub-matches.
    Ok(ConjunctionMatchesIterator::new(it, true))
  }
}

impl IntervalsSource for ContainedByIntervalsSource {
  type Iter<LR: LeafReader> = ContainedByIntervalIterator<LRPosting<LR>>;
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
      Self::create_matches_iterator,
    )
  }
  fn visit<QV: QueryVisitor>(&self, field: &str, visitor: &mut QV) -> Result<()> {
    self.base.visit(field, visitor, self.clone())
  }

  fn min_extent(&self) -> i32 {
    self.base.sub_sources[0].min_extent()
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    let small = &self.base.sub_sources[0];
    Disjunctions::pull_up_source(&self.base.sub_sources[1], |s| {
      IntervalsSourceEnum::ContainedBy(Self::new(small.clone(), s))
    })
  }
}

impl ContainedByIntervalsSource {
  pub(super) fn description(&self) -> Result<String> {
    let sources = &self.base.sub_sources;
    Ok(format!(
      "CONTAINED_BY({},{})",
      sources[0].description()?,
      sources[1].description()?
    ))
  }
}

pub struct ContainedByIntervalIterator<P> {
  pub(super) filtering: FilteringIntervalIterator<P>,
}

impl<P: PostingsEnum> IntervalIterator for ContainedByIntervalIterator<P> {
  filtering_interval_methods!();

  fn next_interval(&mut self) -> Result<i32> {
    if !self.filtering.bpos {
      return Ok(NO_MORE_INTERVALS);
    }
    let (a, b) = self.filtering.inputs_mut();
    while a.next_interval()? != NO_MORE_INTERVALS {
      while b.end()? < a.end()? {
        if b.next_interval()? == NO_MORE_INTERVALS {
          self.filtering.bpos = false;
          return Ok(NO_MORE_INTERVALS);
        }
      }
      if b.start()? <= a.start()? {
        return a.start();
      }
    }
    self.filtering.bpos = false;
    Ok(NO_MORE_INTERVALS)
  }
}

impl_conjunction_doc_iterator!(ContainedByIntervalIterator, filtering);
