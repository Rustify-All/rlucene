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
use super::difference_intervals_source::DifferenceIntervalsSource;
use super::*;

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct NotContainedByIntervalsSource {
  base: DifferenceIntervalsSource,
}

impl NotContainedByIntervalsSource {
  pub(super) fn build<S: IntervalsSource>(
    minuend: IntervalsSourceEnum,
    subtrahend: S,
  ) -> Result<IntervalsSourceEnum> {
    Ok(Intervals::or(Disjunctions::pull_up_source(
      &subtrahend,
      |source| Self::new(minuend.clone(), source),
    )?))
  }

  fn new(minuend: IntervalsSourceEnum, subtrahend: IntervalsSourceEnum) -> Self {
    Self {
      base: DifferenceIntervalsSource::new(minuend, subtrahend),
    }
  }

  fn combine<P>(
    minuend: IntervalIteratorEnum<P>,
    subtrahend: IntervalIteratorEnum<P>,
  ) -> NotContainedByIterator<P> {
    NotContainedByIterator::new(minuend, subtrahend)
  }

  pub(super) fn description(&self) -> Result<String> {
    self.base.description("NOT_CONTAINED_BY")
  }
}

impl IntervalsSource for NotContainedByIntervalsSource {
  type Iter<LR: LeafReader> = IntervalIteratorEnum<LRPosting<LR>>;
  type Matches<LR: LeafReader> = IntervalMatchesIteratorEnum<LRPosting<LR>>;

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
    self.base.visit(field, self.clone(), visitor)
  }

  fn min_extent(&self) -> i32 {
    self.base.min_extent()
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    Ok(vec![IntervalsSourceEnum::NotContainedBy(self.clone())])
  }
}

pub struct NotContainedByIterator<P> {
  pub(super) base: RelativeIterator<P>,
}
impl<P> NotContainedByIterator<P> {
  fn new(a: IntervalIteratorEnum<P>, b: IntervalIteratorEnum<P>) -> Self {
    Self {
      base: RelativeIterator::new(a, b),
    }
  }
}
impl<P: PostingsEnum> IntervalIterator for NotContainedByIterator<P> {
  relative_interval_methods!();

  fn next_interval(&mut self) -> Result<i32> {
    let [a, b] = self.base.inputs.as_mut();
    if !self.base.bpos {
      return a.next_interval();
    }
    while a.next_interval()? != NO_MORE_INTERVALS {
      while b.end()? < a.end()? {
        if b.next_interval()? == NO_MORE_INTERVALS {
          return a.start();
        }
      }
      if a.start()? < b.start()? {
        return a.start();
      }
    }
    Ok(NO_MORE_INTERVALS)
  }
}

impl_relative_iterator!(NotContainedByIterator);
