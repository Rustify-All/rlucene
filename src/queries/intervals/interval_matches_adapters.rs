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
use super::{
  IntervalIterator, IntervalIteratorEnum, IntervalMatchesIterator, IntervalMatchesIteratorEnum,
  IntervalSubMatchesIterator, NO_MORE_INTERVALS,
};
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, NO_MORE_DOCS,
};
use crate::core::search::matches_iterator::MatchesIterator;
use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::fmt::{self, Display, Formatter};
use std::sync::Arc;

pub(super) struct IntervalMatches;

impl IntervalMatches {
  pub(super) fn as_matches<P, I>(mut iterator: I, doc: i32) -> Result<Option<AsMatchesIterator<P>>>
  where
    I: IntervalIterator + Into<IntervalIteratorEnum<P>>,
  {
    if iterator.advance(doc)? != doc {
      return Ok(None);
    }
    if iterator.next_interval()? == NO_MORE_INTERVALS {
      return Ok(None);
    }
    Ok(Some(AsMatchesIterator {
      iterator: iterator.into(),
      cached: true,
    }))
  }

  pub(super) fn wrap_matches<P>(
    source: impl Into<IntervalMatchesIteratorEnum<P>>,
    doc: i32,
  ) -> WrappedMatchesIterator<P> {
    WrappedMatchesIterator {
      source: Box::new(source.into()),
      doc,
      state: State::Unpositioned,
    }
  }
}

pub struct AsMatchesIterator<P> {
  iterator: IntervalIteratorEnum<P>,
  cached: bool,
}

impl<P: PostingsEnum> AsMatchesIterator<P> {
  pub(super) fn source(&self) -> Result<&IntervalMatchesIteratorEnum<P>> {
    // The interval iterator owns the wrapper over the source that supplies the match metadata.
    match &self.iterator {
      IntervalIteratorEnum::MaxGaps(it) => it.base.input.wrapped_matches(),
      IntervalIteratorEnum::MaxWidth(it) => it.base.input.wrapped_matches(),
      IntervalIteratorEnum::Offset(it) => it.input.wrapped_matches(),
      IntervalIteratorEnum::Extended(it) => it.input.wrapped_matches(),
      IntervalIteratorEnum::NonOverlapping(it) => it.base.inputs[0].wrapped_matches(),
      IntervalIteratorEnum::NotContaining(it) => it.base.inputs[0].wrapped_matches(),
      IntervalIteratorEnum::NotContainedBy(it) => it.base.inputs[0].wrapped_matches(),
      _ => Err(LuceneError::illegal_state(
        "expected an interval wrapper with a source match",
      )),
    }
  }
}

impl<P: PostingsEnum> MatchesIterator for AsMatchesIterator<P> {
  type SubMatches<'a>
    = IntervalSubMatchesIterator<'a, P>
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    if std::mem::take(&mut self.cached) {
      return Ok(true);
    }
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

impl<P: PostingsEnum> IntervalMatchesIterator for AsMatchesIterator<P> {
  fn gaps(&self) -> Result<i32> {
    self.iterator.gaps()
  }

  fn width(&self) -> Result<i32> {
    self.iterator.width()
  }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
  Unpositioned,
  Iterating,
  NoMoreIntervals,
  Exhausted,
}

pub struct WrappedMatchesIterator<P> {
  source: Box<IntervalMatchesIteratorEnum<P>>,
  doc: i32,
  state: State,
}

impl<P> WrappedMatchesIterator<P> {
  pub(super) fn source(&self) -> &IntervalMatchesIteratorEnum<P> {
    &self.source
  }
}

impl<P: PostingsEnum> WrappedMatchesIterator<P> {
  pub(super) fn cache(&mut self) -> Result<()> {
    let IntervalMatchesIteratorEnum::Caching(source) = self.source.as_mut() else {
      return Err(LuceneError::illegal_state(
        "interval matches caching requires a caching source",
      ));
    };
    source.cache()
  }
}

impl<P: PostingsEnum> IntervalIterator for WrappedMatchesIterator<P> {
  fn start(&self) -> Result<i32> {
    if self.state == State::NoMoreIntervals {
      return Ok(NO_MORE_INTERVALS);
    }
    debug_assert!(self.state == State::Iterating);
    self.source.start_position()
  }

  fn end(&self) -> Result<i32> {
    if self.state == State::NoMoreIntervals {
      return Ok(NO_MORE_INTERVALS);
    }
    debug_assert!(self.state == State::Iterating);
    self.source.end_position()
  }

  fn gaps(&self) -> Result<i32> {
    debug_assert!(self.state == State::Iterating);
    self.source.gaps()
  }

  fn width(&self) -> Result<i32> {
    debug_assert!(self.state == State::Iterating);
    self.source.width()
  }

  fn next_interval(&mut self) -> Result<i32> {
    debug_assert!(self.state == State::Iterating);
    if self.source.next()? {
      return self.source.start_position();
    }
    self.state = State::NoMoreIntervals;
    Ok(NO_MORE_INTERVALS)
  }

  fn match_cost(&self) -> f32 {
    1.0
  }
}

impl<P> DocIdSetIteratorExtensions for WrappedMatchesIterator<P> {}
impl<P> BitSetIteratorAccess for WrappedMatchesIterator<P> {}

impl<P> DocIdSetIterator for WrappedMatchesIterator<P> {
  fn doc_id(&self) -> i32 {
    match self.state {
      State::Unpositioned => -1,
      State::Iterating | State::NoMoreIntervals => self.doc,
      State::Exhausted => NO_MORE_DOCS,
    }
  }

  fn next_doc(&mut self) -> Result<i32> {
    match self.state {
      State::Unpositioned => {
        self.state = State::Iterating;
        return Ok(self.doc);
      },
      State::Iterating | State::NoMoreIntervals => {
        self.state = State::Exhausted;
      },
      State::Exhausted => {},
    }
    Ok(NO_MORE_DOCS)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    if target == self.doc {
      self.state = State::Iterating;
      return Ok(self.doc);
    }
    self.state = State::Exhausted;
    Ok(NO_MORE_DOCS)
  }

  fn cost(&self) -> Result<i64> {
    Ok(1)
  }
}

impl<P: PostingsEnum> Display for WrappedMatchesIterator<P> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    let (start, end) = match self.state {
      State::Unpositioned | State::Exhausted => (-1, -1),
      State::NoMoreIntervals => (NO_MORE_INTERVALS, NO_MORE_INTERVALS),
      State::Iterating => (
        self.start().map_err(|_| fmt::Error)?,
        self.end().map_err(|_| fmt::Error)?,
      ),
    };
    write!(f, "{}:[{}->{}]", self.doc_id(), start, end)
  }
}
