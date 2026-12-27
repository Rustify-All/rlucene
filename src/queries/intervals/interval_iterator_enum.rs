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

define_iterator_enum! {
  /// A concrete interval iterator with static dispatch over the supported source types.
  pub enum IntervalIteratorEnum<P> {
    Term(TermIntervalIterator<P>),
    PayloadFilteredTerm(PayloadFilteredTermIntervalIterator<P>),
    Block(BlockIntervalIterator<P>),
    Ordered(OrderedIntervalIterator<P>),
    Unordered(UnorderedIntervalIterator<P>),
    ContainedBy(ContainedByIntervalIterator<P>),
    Containing(ContainingIntervalIterator<P>),
    Overlapping(OverlappingIntervalIterator<P>),
    NonOverlapping(NonOverlappingIterator<P>),
    NotContaining(NotContainingIterator<P>),
    NotContainedBy(NotContainedByIterator<P>),
    Repeat(DuplicateIntervalIterator<P>),
    Extended(ExtendedIntervalIterator<P>),
    MaxGaps(MaxGapsIntervalIterator<P>),
    MaxWidth(MaxWidthIntervalIterator<P>),
    Offset(OffsetIntervalIterator<P>),
    Or(DisjunctionIntervalIterator<P>),
    Minimum(MinimumShouldMatchIntervalIterator<P>),
    Wrapped(WrappedMatchesIterator<P>),
    #[cfg(test)]
    OneTime(crate::test::queries::intervals::one_time_interval_source::OneTimeIntervalIterator),
  }
}

macro_rules! dispatch_interval_iterator {
  ($value:expr, $it:ident => $call:expr) => {
    match $value {
      Self::Term($it) => $call,
      Self::PayloadFilteredTerm($it) => $call,
      Self::Block($it) => $call,
      Self::Ordered($it) => $call,
      Self::Unordered($it) => $call,
      Self::ContainedBy($it) => $call,
      Self::Containing($it) => $call,
      Self::Overlapping($it) => $call,
      Self::NonOverlapping($it) => $call,
      Self::NotContaining($it) => $call,
      Self::NotContainedBy($it) => $call,
      Self::Repeat($it) => $call,
      Self::Extended($it) => $call,
      Self::MaxGaps($it) => $call,
      Self::MaxWidth($it) => $call,
      Self::Offset($it) => $call,
      Self::Or($it) => $call,
      Self::Minimum($it) => $call,
      Self::Wrapped($it) => $call,
      #[cfg(test)]
      Self::OneTime($it) => $call,
    }
  };
}

impl<P> DocIdSetIteratorExtensions for IntervalIteratorEnum<P> {}
impl<P> BitSetIteratorAccess for IntervalIteratorEnum<P> {}

impl<P: PostingsEnum> DocIdSetIterator for IntervalIteratorEnum<P> {
  fn doc_id(&self) -> i32 {
    dispatch_interval_iterator!(self, it => it.doc_id())
  }

  fn next_doc(&mut self) -> Result<i32> {
    dispatch_interval_iterator!(self, it => it.next_doc())
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    dispatch_interval_iterator!(self, it => it.advance(target))
  }

  fn cost(&self) -> Result<i64> {
    dispatch_interval_iterator!(self, it => it.cost())
  }
}

impl<P: PostingsEnum> IntervalIterator for IntervalIteratorEnum<P> {
  fn start(&self) -> Result<i32> {
    dispatch_interval_iterator!(self, it => it.start())
  }

  fn end(&self) -> Result<i32> {
    dispatch_interval_iterator!(self, it => it.end())
  }

  fn gaps(&self) -> Result<i32> {
    dispatch_interval_iterator!(self, it => it.gaps())
  }

  fn width(&self) -> Result<i32> {
    dispatch_interval_iterator!(self, it => it.width())
  }

  fn next_interval(&mut self) -> Result<i32> {
    dispatch_interval_iterator!(self, it => it.next_interval())
  }

  fn match_cost(&self) -> f32 {
    dispatch_interval_iterator!(self, it => it.match_cost())
  }
}

impl<P: PostingsEnum> std::fmt::Display for IntervalIteratorEnum<P> {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    dispatch_interval_iterator!(self, it => it.fmt(f))
  }
}
