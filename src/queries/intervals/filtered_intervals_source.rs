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

impl FilteredIntervalsSource {
  pub(super) fn max_gaps<S: IntervalsSource>(
    source: S,
    max_gaps: i32,
  ) -> Result<IntervalsSourceEnum> {
    Ok(Intervals::or(
      source
        .pull_up_disjunctions()?
        .into_iter()
        .map(|s| MaxGaps::new(s, max_gaps)),
    ))
  }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct MaxGaps {
  base: FilteredIntervalsSource,
  max_gaps: i32,
}

impl MaxGaps {
  fn new(source: IntervalsSourceEnum, max_gaps: i32) -> Self {
    Self {
      base: FilteredIntervalsSource::new(source),
      max_gaps,
    }
  }

  /// Returns `false` if the current interval should be filtered out.
  fn accept<I: IntervalIterator>(it: &I, max_gaps: i32) -> Result<bool> {
    Ok(it.gaps()? <= max_gaps)
  }
}

impl IntervalsSource for MaxGaps {
  type Iter<LR: LeafReader> = MaxGapsIntervalIterator<LRPosting<LR>>;
  type Matches<LR: LeafReader> = AsMatchesIterator<LRPosting<LR>>;

  fn intervals<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>> {
    self
      .base
      .intervals(field, ctx, self.max_gaps, MaxGapsIntervalIterator::new)
  }

  fn matches<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
  ) -> Result<Option<Self::Matches<LR>>> {
    self
      .base
      .matches(field, ctx, doc, self.max_gaps, MaxGapsIntervalIterator::new)
  }

  fn min_extent(&self) -> i32 {
    self.base.min_extent()
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    Ok(vec![IntervalsSourceEnum::MaxGaps(self.clone())])
  }

  fn visit<QV: QueryVisitor>(&self, field: &str, visitor: &mut QV) -> Result<()> {
    self.base.visit(field, visitor)
  }
}

impl MaxGaps {
  pub(super) fn description(&self) -> Result<String> {
    self.base.description("MAXGAPS", self.max_gaps)
  }
}

pub struct MaxGapsIntervalIterator<P> {
  pub(super) base: IntervalFilter<P>,
  max_gaps: i32,
}

impl<P: PostingsEnum> MaxGapsIntervalIterator<P> {
  fn new(input: IntervalIteratorEnum<P>, max_gaps: i32) -> Self {
    Self {
      base: IntervalFilter::new(input),
      max_gaps,
    }
  }

  /// Returns `true` if the wrapped iterator's current interval should be passed on.
  fn accept(&self) -> Result<bool> {
    MaxGaps::accept(self.base.input.as_ref(), self.max_gaps)
  }
}

impl_interval_filter!(MaxGapsIntervalIterator);

impl FilteredIntervalsSource {
  pub(super) fn max_width(source: IntervalsSourceEnum, max_width: i32) -> MaxWidth {
    MaxWidth::new(source, max_width)
  }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct MaxWidth {
  base: FilteredIntervalsSource,
  max_width: i32,
}

impl MaxWidth {
  fn new(source: IntervalsSourceEnum, max_width: i32) -> Self {
    Self {
      base: FilteredIntervalsSource::new(source),
      max_width,
    }
  }

  /// Returns `false` if the current interval should be filtered out.
  fn accept<I: IntervalIterator>(it: &I, max_width: i32) -> Result<bool> {
    Ok(it.end()?.wrapping_sub(it.start()?).wrapping_add(1) <= max_width)
  }
}

impl IntervalsSource for MaxWidth {
  type Iter<LR: LeafReader> = MaxWidthIntervalIterator<LRPosting<LR>>;
  type Matches<LR: LeafReader> = AsMatchesIterator<LRPosting<LR>>;

  fn intervals<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>> {
    self
      .base
      .intervals(field, ctx, self.max_width, MaxWidthIntervalIterator::new)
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
      self.max_width,
      MaxWidthIntervalIterator::new,
    )
  }

  fn min_extent(&self) -> i32 {
    self.base.min_extent()
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    Disjunctions::pull_up_source(self.base.source.as_ref(), |source| {
      IntervalsSourceEnum::MaxWidth(Self::new(source, self.max_width))
    })
  }

  fn visit<QV: QueryVisitor>(&self, field: &str, visitor: &mut QV) -> Result<()> {
    self.base.visit(field, visitor)
  }
}

impl MaxWidth {
  pub(super) fn description(&self) -> Result<String> {
    self.base.description("MAXWIDTH", self.max_width)
  }
}

pub struct MaxWidthIntervalIterator<P> {
  pub(super) base: IntervalFilter<P>,
  max_width: i32,
}

impl<P: PostingsEnum> MaxWidthIntervalIterator<P> {
  fn new(input: IntervalIteratorEnum<P>, max_width: i32) -> Self {
    Self {
      base: IntervalFilter::new(input),
      max_width,
    }
  }

  /// Returns `true` if the wrapped iterator's current interval should be passed on.
  fn accept(&self) -> Result<bool> {
    MaxWidth::accept(self.base.input.as_ref(), self.max_width)
  }
}

impl_interval_filter!(MaxWidthIntervalIterator);

/// An interval source that filters the intervals of another source.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct FilteredIntervalsSource {
  source: Box<IntervalsSourceEnum>,
}

impl FilteredIntervalsSource {
  /// Creates a filter over `source`. The concrete filter supplies its name
  /// and limit when building the description.
  fn new(source: IntervalsSourceEnum) -> Self {
    Self {
      source: Box::new(source),
    }
  }

  fn intervals<LR: LeafReader, I: IntervalIterator>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    limit: i32,
    filter: impl FnOnce(IntervalIteratorEnum<LRPosting<LR>>, i32) -> I,
  ) -> Result<Option<I>> {
    let Some(input) = self.source.intervals(field, ctx)? else {
      return Ok(None);
    };
    Ok(Some(filter(input, limit)))
  }

  fn matches<LR: LeafReader, I>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
    limit: i32,
    filter: impl FnOnce(IntervalIteratorEnum<LRPosting<LR>>, i32) -> I,
  ) -> Result<Option<AsMatchesIterator<LRPosting<LR>>>>
  where
    I: IntervalIterator + Into<IntervalIteratorEnum<LRPosting<LR>>>,
  {
    let Some(input) = self.source.matches(field, ctx, doc)? else {
      return Ok(None);
    };
    let filtered = filter(IntervalMatches::wrap_matches(input, doc).into(), limit);
    IntervalMatches::as_matches(filtered, doc)
  }

  fn min_extent(&self) -> i32 {
    self.source.min_extent()
  }

  fn visit<QV: QueryVisitor>(&self, field: &str, visitor: &mut QV) -> Result<()> {
    self.source.visit(field, visitor)
  }

  fn description(&self, name: &str, limit: i32) -> Result<String> {
    Ok(format!("{name}/{limit}({})", self.source.description()?))
  }
}
