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

pub struct ConjunctionMatchesIterator<P> {
  iterator: IntervalIteratorEnum<P>,
  only_first: bool,
  cached: bool,
}

impl<P> ConjunctionMatchesIterator<P> {
  pub(super) fn new(iterator: IntervalIteratorEnum<P>, only_first: bool) -> Self {
    Self {
      iterator,
      only_first,
      cached: true,
    }
  }
}

impl<P: PostingsEnum> MatchesIterator for ConjunctionMatchesIterator<P> {
  type SubMatches<'a>
    = IntervalSubMatchesIterator<'a, P>
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    if self.cached {
      self.cached = false;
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
    let mut start = i32::MAX;
    for sub in self.subs()? {
      let offset = sub?.start_offset()?;
      if offset == -1 {
        return Ok(-1);
      }
      start = start.min(offset);
    }
    Ok(start)
  }

  fn end_offset(&self) -> Result<i32> {
    let mut end = -1;
    for sub in self.subs()? {
      let offset = sub?.end_offset()?;
      if offset == -1 {
        return Ok(-1);
      }
      end = end.max(offset);
    }
    Ok(end)
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    self.sub_matches()
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    Err(LuceneError::unsupported_operation(
      "No query for this compound interval",
    ))
  }
}

impl<P: PostingsEnum> IntervalMatchesIterator for ConjunctionMatchesIterator<P> {
  fn gaps(&self) -> Result<i32> {
    self.iterator.gaps()
  }

  fn width(&self) -> Result<i32> {
    self.iterator.width()
  }
}

impl<P: PostingsEnum> ConjunctionMatchesIterator<P> {
  pub(super) fn sub_matches(&self) -> Result<Option<IntervalSubMatchesIterator<'_, P>>> {
    let subs = self.subs()?;
    let mut sub_matches = Vec::with_capacity(subs.len());
    for sub in subs {
      sub_matches.push(sub?.sub_matches_or_singleton()?);
    }
    IntervalSubMatchesIterator::disjunction(sub_matches)
  }

  fn subs(&self) -> Result<impl ExactSizeIterator<Item = Result<&IntervalMatchesIteratorEnum<P>>>> {
    let children = self.iterator.match_children()?;
    let subs = if self.only_first {
      &children[..1]
    } else {
      children
    };
    Ok(subs.iter().map(IntervalIteratorEnum::wrapped_matches))
  }
}

pub struct SingletonMatchesIterator<'a, P> {
  pub(super) matches: &'a IntervalMatchesIteratorEnum<P>,
  exhausted: bool,
}

impl<'a, P> SingletonMatchesIterator<'a, P> {
  pub(super) fn new(matches: &'a IntervalMatchesIteratorEnum<P>) -> Self {
    Self {
      matches,
      exhausted: false,
    }
  }
}

impl<P: PostingsEnum> MatchesIterator for SingletonMatchesIterator<'_, P> {
  type SubMatches<'a>
    = IntervalSubMatchesIterator<'a, P>
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    if self.exhausted {
      return Ok(false);
    }
    self.exhausted = true;
    Ok(true)
  }

  fn start_position(&self) -> Result<i32> {
    self.matches.start_position()
  }

  fn end_position(&self) -> Result<i32> {
    self.matches.end_position()
  }

  fn start_offset(&self) -> Result<i32> {
    self.matches.start_offset()
  }

  fn end_offset(&self) -> Result<i32> {
    self.matches.end_offset()
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    self.matches.sub_matches()
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    self.matches.get_query()
  }
}
