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
use super::disjunction_intervals_source::DisjunctionIntervalsSource;
use super::*;

// Keep the by-value conversions used by rewrites and the borrowed dispatch
// in sync with the concrete source types.
macro_rules! define_intervals_source_enum {
  ($($variant:ident($source:ty),)+) => {
    /// The concrete interval sources used by [IntervalQuery].
    #[derive(Clone, PartialEq, Eq, Hash)]
    pub enum IntervalsSourceEnum {
      $($variant($source),)+
      Offset(Box<Self>, bool),
      #[cfg(test)]
      OneTime(Box<crate::test::queries::intervals::one_time_interval_source::OneTimeIntervalSource>),
    }

    $(
      impl From<$source> for IntervalsSourceEnum {
        fn from(source: $source) -> Self {
          Self::$variant(source)
        }
      }
    )+

    macro_rules! dispatch_intervals_source {
      ($value:expr, $inner:ident => $call:expr) => {
        match $value {
          $(Self::$variant($inner) => $call,)+
          Self::Offset(input, before) => {
            let $inner = OffsetIntervalsSource::new(input, *before);
            $call
          },
          #[cfg(test)]
          Self::OneTime($inner) => $call,
        }
      };
    }
  };
}

define_intervals_source_enum! {
  Term(TermIntervalsSource),
  Payload(PayloadFilteredTermIntervalsSource),
  Phrase(BlockIntervalsSource),
  Or(DisjunctionIntervalsSource),
  MultiTerm(MultiTermIntervalsSource),
  FixedField(Box<FixedFieldIntervalsSource<IntervalsSourceEnum>>),
  Repeating(RepeatingIntervalsSource),
  MaxGaps(MaxGaps),
  MaxWidth(MaxWidth),
  Extend(ExtendedIntervalsSource),
  Ordered(OrderedIntervalsSource),
  Unordered(UnorderedIntervalsSource),
  NonOverlapping(NonOverlappingIntervalsSource),
  Overlapping(OverlappingIntervalsSource),
  NotContaining(NotContainingIntervalsSource),
  Containing(ContainingIntervalsSource),
  NotContainedBy(NotContainedByIntervalsSource),
  ContainedBy(ContainedByIntervalsSource),
  AtLeast(MinimumShouldMatchIntervalsSource),
  NoMatches(NoMatchIntervalsSource),
}

// Some sources already return the enum, while others return a concrete iterator.
fn into_iterator_enum<I: Into<E>, E>(iterator: Option<I>) -> Option<E> {
  iterator.map(Into::into)
}

impl IntervalsSource for IntervalsSourceEnum {
  type Iter<LR: LeafReader> = IntervalIteratorEnum<LRPosting<LR>>;
  type Matches<LR: LeafReader> = IntervalMatchesIteratorEnum<LRPosting<LR>>;

  fn intervals<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>> {
    dispatch_intervals_source!(self, source => source.intervals(field, ctx).map(into_iterator_enum))
  }

  fn matches<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
  ) -> Result<Option<Self::Matches<LR>>> {
    dispatch_intervals_source!(self, source => source.matches(field, ctx, doc).map(into_iterator_enum))
  }

  fn visit<QV: QueryVisitor>(&self, field: &str, visitor: &mut QV) -> Result<()> {
    dispatch_intervals_source!(self, source => source.visit(field, visitor))
  }

  fn min_extent(&self) -> i32 {
    dispatch_intervals_source!(self, source => source.min_extent())
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<Self>> {
    dispatch_intervals_source!(self, source => source.pull_up_disjunctions())
  }
}

impl IntervalsSourceEnum {
  pub(super) fn description(&self) -> Result<String> {
    dispatch_intervals_source!(self, source => source.description())
  }
}

// Concrete factory results use the same display format as their enum variants.
macro_rules! impl_source_fmt {
  ($($source:ty),+ $(,)?) => {
    $(
      impl std::fmt::Display for $source {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
          f.write_str(&self.description().map_err(|_| std::fmt::Error)?)
        }
      }

      impl std::fmt::Debug for $source {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
          std::fmt::Display::fmt(self, f)
        }
      }
    )+
  };
}

impl_source_fmt!(
  IntervalsSourceEnum,
  TermIntervalsSource,
  PayloadFilteredTermIntervalsSource,
  MultiTermIntervalsSource,
  MaxWidth,
  ExtendedIntervalsSource,
  NonOverlappingIntervalsSource,
  OverlappingIntervalsSource,
  NoMatchIntervalsSource,
);
