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
use super::{IntervalMatchesIterator, IntervalMatchesIteratorEnum};
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::search::dummy::dummy_matches_iterator::DummyMatchesIterator;
use crate::core::search::matches_iterator::MatchesIterator;
use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::sync::Arc;

#[derive(Clone, Default)]
struct Match {
  start: i32,
  end: i32,
  start_offset: i32,
  end_offset: i32,
  query: Option<Arc<Query>>,
}

pub struct CachingMatchesIterator<P> {
  source: Box<IntervalMatchesIteratorEnum<P>>,
  matches: Vec<Match>,
  count: usize,
}

impl<P: PostingsEnum> CachingMatchesIterator<P> {
  pub(super) fn new(source: IntervalMatchesIteratorEnum<P>) -> Self {
    Self {
      source: Box::new(source),
      matches: vec![Match::default(); 4],
      count: 0,
    }
  }

  pub(super) fn cache(&mut self) -> Result<()> {
    self.count = 0;
    match self.source.sub_matches()? {
      None => {
        self.count = 1;
        let entry = &mut self.matches[0];
        entry.start = self.source.start_position()?;
        entry.end = self.source.end_position()?;
        entry.start_offset = self.source.start_offset()?;
        entry.end_offset = self.source.end_offset()?;
        entry.query = self.source.query_for_cache()?.cloned();
      },
      Some(mut children) => {
        while children.next()? {
          if self.count == self.matches.len() {
            self.matches.push(Match::default());
          }
          let entry = &mut self.matches[self.count];
          entry.start = children.start_position()?;
          entry.end = children.end_position()?;
          entry.start_offset = children.start_offset()?;
          entry.end_offset = children.end_offset()?;
          entry.query = children.query_for_cache()?.cloned();
          self.count += 1;
        }
      },
    }
    Ok(())
  }

  // The parent can hold several borrowed submatches at once during a merge.
  pub(super) fn sub_matches(&self) -> CachedIntervalSubMatches<'_> {
    // Always return a submatches iterator, even for a single cached match,
    // so we report the correct positions. Minimization may already have
    // advanced the top-level match.
    CachedIntervalSubMatches {
      matches: &self.matches[..self.count],
      upto: -1,
    }
  }

  pub(super) fn query_for_cache(&self) -> Option<&Arc<Query>> {
    self.matches[0].query.as_ref()
  }
}

impl<P: PostingsEnum> MatchesIterator for CachingMatchesIterator<P> {
  type SubMatches<'a>
    = CachedIntervalSubMatches<'a>
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    self.source.next()
  }

  fn start_position(&self) -> Result<i32> {
    self.source.start_position()
  }

  fn end_position(&self) -> Result<i32> {
    self.source.end_position()
  }

  fn start_offset(&self) -> Result<i32> {
    Ok(self.matches[0].start_offset)
  }

  fn end_offset(&self) -> Result<i32> {
    self.matches[..self.count]
      .last()
      .map(|m| m.end_offset)
      .ok_or_else(|| LuceneError::array_index_out_of_bounds("No cached match end offset"))
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    Ok(Some(self.sub_matches()))
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    self
      .query_for_cache()
      .ok_or_else(|| LuceneError::unsupported_operation("No query for this interval"))
  }
}

impl<P: PostingsEnum> IntervalMatchesIterator for CachingMatchesIterator<P> {
  fn gaps(&self) -> Result<i32> {
    self.source.gaps()
  }

  fn width(&self) -> Result<i32> {
    self.source.width()
  }
}

/// Iterates over the submatches cached by `CachingMatchesIterator::sub_matches`.
pub struct CachedIntervalSubMatches<'a> {
  matches: &'a [Match],
  upto: i32,
}

impl CachedIntervalSubMatches<'_> {
  fn current(&self) -> Result<&Match> {
    self.matches.get(self.upto as usize).ok_or_else(|| {
      LuceneError::array_index_out_of_bounds(format!("Invalid cached match index {}", self.upto))
    })
  }

  pub(super) fn query_for_cache(&self) -> Result<Option<&Arc<Query>>> {
    Ok(self.current()?.query.as_ref())
  }
}

impl MatchesIterator for CachedIntervalSubMatches<'_> {
  type SubMatches<'a>
    = DummyMatchesIterator
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    self.upto = self.upto.wrapping_add(1);
    Ok((self.upto as usize) < self.matches.len())
  }

  fn start_position(&self) -> Result<i32> {
    Ok(self.current()?.start)
  }

  fn end_position(&self) -> Result<i32> {
    Ok(self.current()?.end)
  }

  fn start_offset(&self) -> Result<i32> {
    Ok(self.current()?.start_offset)
  }

  fn end_offset(&self) -> Result<i32> {
    Ok(self.current()?.end_offset)
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    Ok(None)
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    self
      .query_for_cache()?
      .ok_or_else(|| LuceneError::unsupported_operation("No query for this interval"))
  }
}
