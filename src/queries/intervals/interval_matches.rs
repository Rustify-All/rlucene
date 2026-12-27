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
#[cfg(test)]
use crate::test::queries::intervals::one_time_interval_source::OneTimeIntervalMatchesIterator;

define_iterator_enum! {
  /// The concrete matches iterators returned by interval sources.
  pub enum IntervalMatchesIteratorEnum<P> {
    Term(TermIntervalMatchesIterator<P>),
    PayloadFilteredTerm(PayloadFilteredTermIntervalMatchesIterator<P>),
    AsMatches(AsMatchesIterator<P>),
    WithoutOffsets(WithoutOffsetsMatchesIterator<P>),
    Conjunction(ConjunctionMatchesIterator<P>),
    Caching(CachingMatchesIterator<P>),
    Duplicate(DuplicateMatchesIterator<P>),
    MultiTerm(MultiTermMatchesIterator<P>),
    Disjunction(DisjunctionIntervalMatchesIterator<P>),
    Minimum(MinimumMatchesIterator<P>),
    #[cfg(test)]
    OneTime(OneTimeIntervalMatchesIterator),
  }
}

impl<P: PostingsEnum> IntervalMatchesIteratorEnum<P> {
  pub(super) fn query_for_cache(&self) -> Result<Option<&Arc<Query>>> {
    match self {
      Self::AsMatches(it) => it.source()?.query_for_cache(),
      Self::WithoutOffsets(it) => it.source().query_for_cache(),
      Self::Disjunction(it) => it.source()?.query_for_cache(),
      Self::Caching(it) => Ok(it.query_for_cache()),
      Self::Minimum(_) => Ok(None),
      #[cfg(test)]
      Self::OneTime(_) => Ok(None),
      _ => self.get_query().map(Some),
    }
  }

  // A parent can borrow several children at once, including the same child
  // twice in a minimum match. Only their returned cursors need to advance.
  pub(super) fn sub_matches(&self) -> Result<Option<IntervalSubMatchesIterator<'_, P>>> {
    match self {
      // Even a leaf multi-term match must have a current term before it can delegate.
      Self::MultiTerm(MultiTermMatchesIterator::Disjunction(it)) if it.current().is_none() => {
        Err(LuceneError::illegal_state("no top available"))
      },
      Self::Term(_) | Self::PayloadFilteredTerm(_) | Self::MultiTerm(_) => Ok(None),
      Self::AsMatches(it) => it.source()?.sub_matches(),
      Self::WithoutOffsets(it) => it.source().sub_matches(),
      Self::Conjunction(it) => it.sub_matches(),
      Self::Caching(it) => Ok(Some(IntervalSubMatchesIterator::Cached(it.sub_matches()))),
      Self::Duplicate(it) => it.sub_matches(),
      Self::Disjunction(it) => it.source()?.sub_matches(),
      Self::Minimum(it) => it.sub_matches(),
      #[cfg(test)]
      Self::OneTime(_) => Ok(None),
    }
  }

  pub(super) fn sub_matches_or_singleton(&self) -> Result<IntervalSubMatchesIterator<'_, P>> {
    Ok(self.sub_matches()?.unwrap_or_else(|| {
      IntervalSubMatchesIterator::Singleton(SingletonMatchesIterator::new(self))
    }))
  }
}

impl<P: PostingsEnum> IntervalIteratorEnum<P> {
  pub(super) fn match_children(&self) -> Result<&[Self]> {
    Ok(match self {
      Self::Block(it) => &it.base.approximation.all_disi,
      Self::Ordered(it) => &it.base.approximation.all_disi,
      Self::Unordered(it) => &it.base.approximation.all_disi,
      Self::ContainedBy(it) => &it.filtering.base.approximation.all_disi,
      Self::Containing(it) => &it.filtering.base.approximation.all_disi,
      Self::Overlapping(it) => &it.filtering.base.approximation.all_disi,
      _ => {
        return Err(LuceneError::illegal_state(
          "conjunction matches require a conjunction interval iterator",
        ));
      },
    })
  }

  pub(super) fn wrapped_matches(&self) -> Result<&IntervalMatchesIteratorEnum<P>> {
    let Self::Wrapped(it) = self else {
      return Err(LuceneError::illegal_state(
        "interval matching uses wrapped matches as children",
      ));
    };
    Ok(it.source())
  }
}

macro_rules! dispatch_interval_match {
  ($value:expr, $it:ident => $call:expr) => {
    match $value {
      Self::Term($it) => $call,
      Self::PayloadFilteredTerm($it) => $call,
      Self::AsMatches($it) => $call,
      Self::WithoutOffsets($it) => $call,
      Self::Conjunction($it) => $call,
      Self::Caching($it) => $call,
      Self::Duplicate($it) => $call,
      Self::MultiTerm($it) => $call,
      Self::Disjunction($it) => $call,
      Self::Minimum($it) => $call,
      #[cfg(test)]
      Self::OneTime($it) => $call,
    }
  };
}

impl<P: PostingsEnum> MatchesIterator for IntervalMatchesIteratorEnum<P> {
  type SubMatches<'a>
    = IntervalSubMatchesIterator<'a, P>
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    dispatch_interval_match!(self, it => it.next())
  }

  fn start_position(&self) -> Result<i32> {
    dispatch_interval_match!(self, it => it.start_position())
  }

  fn end_position(&self) -> Result<i32> {
    dispatch_interval_match!(self, it => it.end_position())
  }

  fn start_offset(&self) -> Result<i32> {
    dispatch_interval_match!(self, it => it.start_offset())
  }

  fn end_offset(&self) -> Result<i32> {
    dispatch_interval_match!(self, it => it.end_offset())
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    self.sub_matches()
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    dispatch_interval_match!(self, it => it.get_query())
  }
}

impl<P: PostingsEnum> IntervalMatchesIterator for IntervalMatchesIteratorEnum<P> {
  fn gaps(&self) -> Result<i32> {
    dispatch_interval_match!(self, it => it.gaps())
  }

  fn width(&self) -> Result<i32> {
    dispatch_interval_match!(self, it => it.width())
  }
}
