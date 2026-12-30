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
use crate::core::search::disjunction_matches_iterator::DisjunctionMatchesIterator;

/// Submatches of an interval, read from a cache, a single postings match
/// or a disjunction of other submatch iterators.
pub enum IntervalSubMatchesIterator<'a, P> {
  Cached(CachedIntervalSubMatches<'a>),
  Singleton(SingletonMatchesIterator<'a, P>),
  Disjunction(Box<DisjunctionMatchesIterator<Self>>),
}

impl<'a, P: PostingsEnum> IntervalSubMatchesIterator<'a, P> {
  /// An empty list has no submatches. Keep a lone iterator intact and
  /// allocate a merging iterator only for multiple sources.
  pub(super) fn disjunction(mut matches: Vec<Self>) -> Result<Option<Self>> {
    match matches.len() {
      0 => Ok(None),
      1 => Ok(matches.pop()),
      _ => Ok(Some(Self::Disjunction(Box::new(
        DisjunctionMatchesIterator::new(matches)?,
      )))),
    }
  }

  pub(super) fn query_for_cache(&self) -> Result<Option<&Arc<Query>>> {
    match self {
      Self::Cached(it) => it.query_for_cache(),
      Self::Singleton(it) => it.matches.query_for_cache(),
      // Use the query belonging to the current match in the merged order.
      Self::Disjunction(it) => it
        .current()
        .ok_or_else(|| LuceneError::illegal_state("no top available"))?
        .query_for_cache(),
    }
  }
}

macro_rules! dispatch_sub_matches {
  ($value:expr, $it:ident => $call:expr) => {
    match $value {
      Self::Cached($it) => $call,
      Self::Singleton($it) => $call,
      Self::Disjunction($it) => $call,
    }
  };
}

impl<P: PostingsEnum> MatchesIterator for IntervalSubMatchesIterator<'_, P> {
  type SubMatches<'a>
    = IntervalSubMatchesIterator<'a, P>
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    dispatch_sub_matches!(self, it => it.next())
  }

  fn start_position(&self) -> Result<i32> {
    dispatch_sub_matches!(self, it => it.start_position())
  }

  fn end_position(&self) -> Result<i32> {
    dispatch_sub_matches!(self, it => it.end_position())
  }

  fn start_offset(&self) -> Result<i32> {
    dispatch_sub_matches!(self, it => it.start_offset())
  }

  fn end_offset(&self) -> Result<i32> {
    dispatch_sub_matches!(self, it => it.end_offset())
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    match self {
      // A cached position is a leaf of the submatch tree.
      Self::Cached(_) => Ok(None),
      Self::Singleton(it) => it.get_sub_matches(),
      Self::Disjunction(it) => it.get_sub_matches(),
    }
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    dispatch_sub_matches!(self, it => it.get_query())
  }
}
